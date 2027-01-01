//! Studio: one project's script, with every paragraph's recording under it.
//!
//! Each paragraph has its own editor, so its recording can sit with it. Only
//! the paragraphs on screen have one; the text itself lives in `Paragraph`.
//! Changes are saved to the current iteration shortly after typing stops and
//! before anything that depends on them, so there is nothing to confirm.

mod inspector;
mod prompt;
mod script;
mod wave;

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    div, list, px, AnyElement, App, ClipboardItem, Context, Entity, Focusable as _, FontWeight, ListAlignment, ListState, MouseButton, Role,
    SharedString, Subscription, Task, Window,
};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::component::input::{
    Backspace, Delete, Enter, Input, InputEvent, InputState, MoveDown, MoveLeft, MoveRight, MoveUp, Redo, Textarea,
    TextareaState, Undo,
};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable as _, Sizable as _, TitleBar, WindowExt as _};
use speakit_app::studio::split_paragraphs;
use speakit_app::{Feature, Generated, Project};

use self::inspector::VoiceSelect;
use self::script::{broken_up, joined, step, takes, Caret, History, Replaced, Step, Take, Why, MAX_CHARS};
use crate::format;
use crate::icons::{icon, I};
use crate::state::{Screen, State};
use crate::studio_audio::{self, Place, Playback};
use crate::theme::Theme;
use crate::ui::{self, Tone};
use crate::voice::Look;

const INSPECTOR: f32 = 288.0;
/// Below this window width the inspector lies over the script.
const NARROW: f32 = 1000.0;
/// How long typing must pause before the script is saved.
const SAVE_AFTER: Duration = Duration::from_millis(500);
/// How soon a failed save is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(5);
const NOT_SAVED: &str = "The script could not be saved: ";
/// Rows a paragraph can grow to; longer ones scroll inside.
const MAX_ROWS: usize = 2000;

struct Paragraph {
    text: String,
    editor: Option<Editor>,
}

struct Editor {
    input: Entity<TextareaState>,
    /// Last known height of its text, to measure the list again when it changes.
    height: f64,
    _subscriptions: [Subscription; 2],
}

impl Paragraph {
    fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), editor: None }
    }
}

enum Wave {
    Loading,
    Ready(Rc<[f32]>),
    Unreadable,
}

struct Playing {
    sound: Arc<Playback>,
    /// Several in a row, started from the header.
    all: bool,
    paused: bool,
    recording: usize,
    ms: f32,
}

/// What the paragraphs on screen are drawn from, worked out once per frame.
#[derive(Default)]
struct Drawn {
    takes: Vec<Take>,
    generated: Option<Generated>,
    iteration: u32,
    voice: Option<String>,
}

pub struct Studio {
    /// The project and iteration in the editors.
    key: Option<(String, u32)>,
    /// The script as last saved.
    saved: String,
    /// The project's name as last saved.
    named: String,
    /// Another screen is showing and everything here is saved.
    away: bool,
    /// An iteration was just chosen; older reports of the project are stale.
    expected: Option<u32>,
    paragraphs: Vec<Paragraph>,
    history: History<Paragraph>,
    /// The next change of text comes from undo (true) or redo, not from typing.
    replaying: Option<bool>,
    /// Typing taken back since the last split or join was. It is repeated
    /// first, and only then the split.
    typing_undone: usize,
    list: ListState,
    drawn: Rc<Drawn>,
    /// The paragraph edited last; markers go there.
    current: usize,
    name: Entity<InputState>,
    voice: VoiceSelect,
    features: Vec<Feature>,
    features_for: Option<Option<String>>,
    inspector: bool,
    /// Asked to record; the project does not say so yet.
    starting: bool,
    problem: Option<String>,
    waves: HashMap<String, Wave>,
    playing: Option<Playing>,
    /// Counts starts, so a slow start that was replaced is dropped.
    play_request: usize,
    reading: bool,
    save: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl Studio {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = State::entity(cx);
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Project name"));
        let voice = VoiceSelect::new(window, cx);
        let subscriptions = vec![
            cx.observe_in(&state, window, |this, _, window, cx| this.sync(window, cx)),
            cx.subscribe(&name, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.save_name(cx);
                    cx.notify();
                }
            }),
            cx.on_release(|this, cx| {
                this.stop(cx);
                this.flush(cx);
            }),
            cx.on_app_quit(|this, cx| {
                this.flush(cx);
                async {}
            }),
        ];
        let list = ListState::new(0, ListAlignment::Top, px(400.));
        let mut this = Self {
            key: None,
            saved: String::new(),
            named: String::new(),
            away: false,
            expected: None,
            paragraphs: Vec::new(),
            history: History::default(),
            replaying: None,
            typing_undone: 0,
            list,
            drawn: Rc::default(),
            current: 0,
            name,
            voice,
            features: Vec::new(),
            features_for: None,
            inspector: window.viewport_size().width >= px(NARROW),
            starting: false,
            problem: None,
            waves: HashMap::new(),
            playing: None,
            play_request: 0,
            reading: false,
            save: Task::ready(()),
            _subscriptions: subscriptions,
        };
        this.sync(window, cx);
        this
    }

    // ---- The project ----

    fn id(&self) -> Option<String> {
        self.key.as_ref().map(|(id, _)| id.clone())
    }

    fn project<'a>(&self, cx: &'a App) -> Option<&'a Project> {
        State::get(cx).open.get(&self.key.as_ref()?.0)
    }

    fn recording(&self, cx: &App) -> bool {
        self.starting || self.project(cx).and_then(|p| p.generated.as_ref()).is_some_and(|g| g.running)
    }

    /// Follows the shared state: the chosen screen, project, and iteration.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = State::get(cx);
        let reading = s.playing();
        let started = reading && !self.reading;
        self.reading = reading;
        if let Some(p) = &self.playing {
            p.sound.set_volume(s.settings.volume);
        }
        let wanted = match &s.screen {
            Screen::Studio(id) => id.clone(),
            _ if self.away => return,
            _ => {
                // Another screen: nothing here may be lost or keep sounding.
                self.stop(cx);
                self.away = self.flush(cx) || !self.come_back(window, cx);
                return;
            }
        };
        self.away = false;
        if started {
            self.pause(cx);
        }
        if wanted != self.id() {
            self.stop(cx);
            if !self.flush(cx) && self.come_back(window, cx) {
                return;
            }
            self.expected = None;
            match wanted {
                Some(id) => self.open(&id, window, cx),
                None => self.close(cx),
            }
        } else if let Some(p) = self.project(cx).cloned() {
            if self.expected.is_none_or(|v| v == p.current) {
                self.expected = None;
                if self.key.as_ref().is_some_and(|(_, v)| *v != p.current) {
                    self.load(&p, window, cx);
                }
            }
            self.show(&p, window, cx);
        }
        cx.notify();
    }

    /// Changes could not be saved: stays with them, and the banner says why.
    /// False when there is no project to return to.
    fn come_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.id() else { return false };
        self.save_after(RETRY_AFTER, cx);
        State::act(cx, |s, cx| {
            s.screen = Screen::Studio(Some(id));
            cx.notify();
        });
        // After the window has taken the focus for the change of screen.
        cx.defer_in(window, |this, window, cx| {
            let (i, byte) = this.caret(cx);
            this.focus(i, byte, window, cx);
        });
        cx.notify();
        true
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.key = None;
        self.saved.clear();
        self.paragraphs.clear();
        self.history = History::default();
        self.list.reset(0);
        self.problem = None;
        cx.notify();
    }

    fn open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.starting = false;
        let core = State::get(cx).core.clone();
        let project = core.studio_get(id).and_then(|p| match (&p.voice, State::get(cx).voice()) {
            // A new project starts with the reading voice; it can be changed.
            (None, Some(v)) => core.studio_set_voice(id, &v.id.clone()),
            _ => Ok(p),
        });
        match project {
            Ok(p) => {
                let new = p.versions.iter().all(|v| v.text.is_empty());
                State::act(cx, |s, _| {
                    s.open.insert(p.id.clone(), p.clone());
                });
                self.load(&p, window, cx);
                // Even while it has the focus: it still holds the last project's name.
                self.set_name(&p.name, window, cx);
                self.show(&p, window, cx);
                if new {
                    self.focus(0, 0, window, cx);
                }
            }
            Err(e) => {
                self.close(cx);
                State::act(cx, |s, cx| {
                    s.screen = Screen::Studio(None);
                    s.open.remove(id);
                    s.load_projects(cx);
                    cx.notify();
                });
                self.problem = Some(e);
            }
        }
    }

    /// Puts an iteration's script into the editors.
    fn load(&mut self, p: &Project, window: &mut Window, cx: &mut Context<Self>) {
        let text = p.versions.iter().find(|v| v.id == p.current).map(|v| v.text.as_str()).unwrap_or_default();
        self.key = Some((p.id.clone(), p.current));
        self.paragraphs = split_paragraphs(text).into_iter().map(Paragraph::new).collect();
        if self.paragraphs.is_empty() {
            self.paragraphs.push(Paragraph::new(""));
        }
        self.history = History::default();
        self.saved = self.text();
        self.current = self.paragraphs.len() - 1;
        self.list.reset(self.paragraphs.len());
        self.save = Task::ready(());
        window.refresh();
        cx.notify();
    }

    /// The parts of the project outside the script.
    fn show(&mut self, p: &Project, window: &mut Window, cx: &mut Context<Self>) {
        if p.generated.as_ref().is_some_and(|g| g.running) {
            self.starting = false;
        }
        let typing = self.name.read(cx).focus_handle(cx).is_focused(window);
        if !typing && self.name.read(cx).value() != p.name.as_str() {
            self.set_name(&p.name, window, cx);
        }
        let locked = p.generated.as_ref().is_some_and(|g| g.running);
        self.voice.sync(p.voice.as_deref(), locked, cx);
        if self.features_for.as_ref() != Some(&p.voice) {
            self.features_for = Some(p.voice.clone());
            let voice = p.voice.clone();
            self.work(cx, move |core| core.studio_features(voice.as_deref()), |this, features, _| this.features = features);
        }
    }

    /// Work that may block; the result comes back to this view.
    fn work<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(speakit_app::App) -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let core = State::get(cx).core.clone();
        let task = cx.background_spawn(async move { work(core) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            // Fails only when the window closed meanwhile.
            let _ = this.update(cx, |this, cx| {
                done(this, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs a short change to the project; its new state arrives as an event.
    fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&speakit_app::App, &str) -> Result<Project, String>) -> Option<Project> {
        let id = self.id()?;
        let result = f(&State::get(cx).core.clone(), &id);
        cx.notify();
        match result {
            Ok(p) => {
                self.problem = None;
                Some(p)
            }
            Err(e) => {
                self.problem = Some(e);
                None
            }
        }
    }

    fn set_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.named = name.to_string();
        self.name.update(cx, |n, cx| n.set_value(name.to_string(), window, cx));
    }

    /// Saves the project's name if it changed; false when that failed.
    fn save_name(&mut self, cx: &mut App) -> bool {
        let Some((id, _)) = &self.key else { return true };
        let name = self.name.read(cx).value().split_whitespace().collect::<Vec<_>>().join(" ");
        if name == self.named {
            return true;
        }
        match State::get(cx).core.clone().studio_rename(id, &name) {
            Ok(p) => {
                self.named = p.name;
                true
            }
            Err(e) => {
                log::error!("studio: the name could not be saved: {e}");
                self.problem = Some(format!("The project's name could not be saved. {e}"));
                false
            }
        }
    }

    fn new_project(cx: &mut App) {
        State::act(cx, |s, cx| {
            s.work(cx, |core| core.studio_create("Untitled project"), |s, made, cx| match made {
                Ok(p) => {
                    s.screen = Screen::Studio(Some(p.id.clone()));
                    s.load_projects(cx);
                }
                Err(e) => s.complain(e),
            });
        });
    }

    fn ask_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project(cx) else { return };
        let title = format!("Delete “{}”?", p.name);
        confirm(title, "Its script, iterations, and recordings are deleted from this computer. This cannot be undone.", "Delete project",
            cx.listener(|this, _: &(), _, cx| this.delete(cx)), window, cx);
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        self.stop(cx);
        self.save = Task::ready(());
        if let Err(e) = State::get(cx).core.clone().studio_delete(&id) {
            self.problem = Some(e);
            cx.notify();
            return;
        }
        // Gone from disk, so there is nothing left to save.
        self.close(cx);
        State::act(cx, |s, cx| {
            s.open.remove(&id);
            s.projects.retain(|p| p.id != id);
            s.screen = Screen::Studio(s.projects.first().map(|p| p.id.clone()));
            cx.notify();
        });
    }

    // ---- Iterations ----

    fn switch(&mut self, project: Option<Project>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = project {
            self.expected = Some(p.current);
            self.load(&p, window, cx);
        }
    }

    fn choose_iteration(&mut self, version: u32, window: &mut Window, cx: &mut Context<Self>) {
        if self.key.as_ref().is_some_and(|(_, v)| *v == version) || self.recording(cx) {
            return;
        }
        self.stop(cx);
        if self.flush(cx) {
            let p = self.change(cx, |core, id| core.studio_select_version(id, version));
            self.switch(p, window, cx);
        }
    }

    /// Copies the script, or `text`, into a new iteration.
    fn new_iteration(&mut self, text: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.stop(cx);
        if self.flush(cx) {
            let text = text.unwrap_or_else(|| self.text());
            let p = self.change(cx, |core, id| core.studio_save_script(id, text, true));
            self.switch(p, window, cx);
        }
    }

    fn paste_iteration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| !t.trim().is_empty()) {
            Some(text) => self.new_iteration(Some(text), window, cx),
            None => self.problem = Some("There is no text to paste. Copy the improved script first.".into()),
        }
        cx.notify();
    }

    fn ask_delete_iteration(&mut self, version: u32, number: usize, window: &mut Window, cx: &mut Context<Self>) {
        confirm(format!("Delete iteration {number}?"), "Its script is deleted from this computer. This cannot be undone.", "Delete iteration",
            cx.listener(move |this, _: &(), window, cx| {
                this.stop(cx);
                if this.flush(cx) {
                    let p = this.change(cx, |core, id| core.studio_delete_version(id, version));
                    this.switch(p, window, cx);
                }
            }), window, cx);
    }

    // ---- The script ----

    fn text(&self) -> String {
        joined(self.paragraphs.iter().map(|p| p.text.as_str()))
    }

    /// Saves everything that changed; false when something failed.
    fn flush(&mut self, cx: &mut App) -> bool {
        self.save = Task::ready(());
        let name = self.save_name(cx);
        let Some((id, _)) = &self.key else { return true };
        let text = self.text();
        if text == self.saved {
            return name;
        }
        match State::get(cx).core.clone().studio_save_script(id, text.clone(), false) {
            Ok(_) => {
                self.saved = text;
                if self.problem.as_ref().is_some_and(|p| p.starts_with(NOT_SAVED)) {
                    self.problem = None;
                }
                name
            }
            Err(e) => {
                log::error!("studio: the script could not be saved: {e}");
                self.problem = Some(format!("{NOT_SAVED}{}. You can copy it from the project menu.", e.trim_end_matches('.')));
                false
            }
        }
    }

    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.save_after(SAVE_AFTER, cx);
        cx.notify();
    }

    fn save_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.save = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if !this.flush(cx) {
                    this.save_after(RETRY_AFTER, cx);
                }
                cx.notify();
            });
        });
    }

    /// The paragraph's editor, made when it first comes on screen.
    fn editor(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        if let Some(e) = &self.paragraphs[i].editor {
            return e.input.clone();
        }
        let text = self.paragraphs[i].text.clone();
        let hint = if self.paragraphs.len() == 1 { "Write or paste your script here" } else { "New paragraph" };
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(1, MAX_ROWS).submit_on_enter(true).placeholder(hint).default_value(text)
        });
        let subscriptions = [
            cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.edited(input, window, cx),
                InputEvent::Focus => {
                    if let Some(i) = this.position(input) {
                        this.current = i;
                    }
                }
                _ => {}
            }),
            cx.observe(&input, |this, input, cx| {
                let height = input.read(cx).content_height_f64();
                let Some(i) = this.position(&input) else { return };
                if let Some(e) = this.paragraphs[i].editor.as_mut().filter(|e| e.height != height) {
                    e.height = height;
                    this.list.remeasure_items(i..i + 1);
                    cx.notify();
                }
            }),
        ];
        self.paragraphs[i].editor = Some(Editor { input: input.clone(), height: 0.0, _subscriptions: subscriptions });
        input
    }

    fn position(&self, input: &Entity<TextareaState>) -> Option<usize> {
        self.paragraphs.iter().position(|p| p.editor.as_ref().is_some_and(|e| e.input == *input))
    }

    fn edited(&mut self, input: &Entity<TextareaState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.position(input) else { return };
        let (text, caret) = {
            let input = input.read(cx);
            (input.value().to_string(), input.cursor())
        };
        let replaying = std::mem::take(&mut self.replaying);
        if text == self.paragraphs[i].text {
            return;
        }
        match replaying {
            Some(true) => self.typing_undone += 1,
            Some(false) => self.typing_undone = self.typing_undone.saturating_sub(1),
            None => self.history.typed(),
        }
        let others: usize = self.paragraphs.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, p)| p.text.chars().count() + 2).sum();
        let longer = text.len() > self.paragraphs[i].text.len();
        if longer && others + text.chars().count() > MAX_CHARS {
            self.problem = Some(format!("A script can have up to {} characters. The last change was undone.", format::count(MAX_CHARS)));
            let old = self.paragraphs[i].text.clone();
            input.update(cx, |s, cx| s.set_value(old, window, cx));
            cx.notify();
            return;
        }
        if text.contains(['\n', '\r']) {
            // Dropped or dictated text can bring line breaks without a key press.
            let from = text.find(['\n', '\r']).unwrap_or(0);
            let to = caret.max(from + 1).min(text.len());
            let (parts, at) = broken_up(&text[..from], &text[from..to], &text[to..]);
            // Its editor holds the text with the breaks; the paragraph does not.
            self.paragraphs[i].editor = None;
            self.replace(i..i + 1, parts, at, window, cx);
            return;
        }
        self.paragraphs[i].text = text;
        self.save_soon(cx);
    }

    /// Replaces paragraphs and puts the caret at (paragraph, byte) in them.
    fn replace(&mut self, old: std::ops::Range<usize>, new: Vec<String>, at: (usize, usize), window: &mut Window, cx: &mut Context<Self>) {
        let start = old.start;
        self.list.splice(old.clone(), new.len());
        let new = new.into_iter().map(Paragraph::new).collect();
        let before = self.caret(cx);
        self.history.replace(&mut self.paragraphs, old, new, before);
        self.focus(start + at.0, at.1, window, cx);
        self.save_soon(cx);
    }

    fn caret(&self, cx: &App) -> Caret {
        let editor = self.paragraphs.get(self.current).and_then(|p| p.editor.as_ref());
        (self.current, editor.map_or(0, |e| e.input.read(cx).cursor()))
    }

    /// Takes back, or repeats, the last split, join, or paste. Reached only
    /// when the paragraph's own editor has nothing left to undo or redo.
    fn step_back(&mut self, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.replaying = None;
        self.typing_undone = 0;
        if self.recording(cx) {
            return;
        }
        let caret = self.caret(cx);
        let done = match undo {
            true => self.history.undo(&mut self.paragraphs, caret),
            false => self.history.redo(&mut self.paragraphs, caret),
        };
        let Some(Replaced { old, count, caret: (i, byte) }) = done else { return };
        self.list.splice(old, count);
        let i = i.min(self.paragraphs.len() - 1);
        let text = &self.paragraphs[i].text;
        let byte = (0..=byte.min(text.len())).rev().find(|b| text.is_char_boundary(*b)).unwrap_or(0);
        self.focus(i, byte, window, cx);
        self.save_soon(cx);
    }

    /// A click under the last paragraph goes to its end, as in any editor.
    fn below(&mut self, event: &gpui::MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(last) = self.paragraphs.len().checked_sub(1) else { return };
        if self.list.bounds_for_item(last).is_some_and(|b| event.position.y > b.bottom()) {
            window.prevent_default();
            let end = self.paragraphs[last].text.len();
            self.focus(last, end, window, cx);
        }
    }

    fn focus(&mut self, i: usize, caret: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i >= self.paragraphs.len() {
            return;
        }
        self.current = i;
        let input = self.editor(i, window, cx);
        input.update(cx, |s, cx| {
            s.set_selected_range(caret..caret, cx);
            s.focus(window, cx);
        });
        self.list.scroll_to_reveal_item(i);
        cx.notify();
    }

    /// Puts text with possible line breaks in place of the selection.
    fn insert(&mut self, i: usize, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.editor(i, window, cx);
        if !text.contains(['\n', '\r']) {
            input.update(cx, |s, cx| s.replace(text.to_string(), window, cx));
            return;
        }
        let range = input.read(cx).selected_range();
        let old = self.paragraphs[i].text.clone();
        let total: usize = self.paragraphs.iter().map(|p| p.text.chars().count() + 2).sum();
        if total + text.chars().count() > MAX_CHARS {
            self.problem = Some(format!("A script can have up to {} characters. Nothing was pasted.", format::count(MAX_CHARS)));
            cx.notify();
            return;
        }
        let (parts, at) = broken_up(&old[..range.start], text, &old[range.end..]);
        self.replace(i..i + 1, parts, at, window, cx);
    }

    fn join(&mut self, first: usize, window: &mut Window, cx: &mut Context<Self>) {
        let caret = self.paragraphs[first].text.len();
        let text = format!("{}{}", self.paragraphs[first].text, self.paragraphs[first + 1].text);
        self.replace(first..first + 2, vec![text], (0, caret), window, cx);
    }

    /// Adds a marker where the caret was last, with spaces around it.
    fn insert_marker(&mut self, marker: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording(cx) || self.paragraphs.is_empty() {
            return;
        }
        let i = self.current.min(self.paragraphs.len() - 1);
        let input = self.editor(i, window, cx);
        let range = input.read(cx).selected_range();
        let text = &self.paragraphs[i].text;
        let before = text[..range.start].chars().next_back().is_some_and(|c| !c.is_whitespace());
        let after = text[range.end..].chars().next().is_none_or(|c| !c.is_whitespace());
        let marker = format!("{}{marker}{}", if before { " " } else { "" }, if after { " " } else { "" });
        input.update(cx, |s, cx| {
            s.replace(marker, window, cx);
            s.focus(window, cx);
        });
        self.list.scroll_to_reveal_item(i);
    }

    // ---- Recording ----

    fn record(&mut self, scope: &'static str, cx: &mut Context<Self>) {
        self.stop(cx);
        let Some(id) = self.id().filter(|_| self.flush(cx)) else { return };
        self.starting = true;
        self.problem = None;
        self.work(cx, move |core| core.studio_generate(&id, scope), |this, result, _| {
            // On success the project itself says that it is recording.
            this.starting = false;
            if let Err(e) = result {
                this.problem = Some(e);
            }
        });
        cx.notify();
    }

    fn stop_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.id() {
            State::get(cx).core.studio_cancel(&id);
        }
    }

    fn export(&mut self, scope: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let window = window.window_handle();
        self.work(cx, move |core| core.studio_export(&id, scope), move |this, result, cx| match result {
            Ok(None) => {}
            Err(e) => this.problem = Some(e),
            Ok(Some(path)) => {
                let _ = window.update(cx, |_, window, cx| saved_to(path, window, cx));
            }
        });
    }

    // ---- Playing ----

    fn play(&mut self, recordings: Vec<usize>, all: bool, cx: &mut Context<Self>) {
        self.stop(cx);
        let (Some(id), Some(&first)) = (self.id(), recordings.first()) else { return };
        let s = State::get(cx);
        let volume = s.settings.volume;
        if s.active() && s.snapshot.status != speakit_app::PlaybackStatus::Paused {
            // One voice at a time.
            State::act(cx, |s, cx| s.control("pause", None, cx));
        }
        let request = self.play_request;
        let core = State::get(cx).core.clone();
        let (opened, sound) = futures::channel::oneshot::channel();
        // Its own thread: it opens the device and prepares the recordings.
        std::thread::spawn(move || {
            let sound = match Playback::open(volume) {
                Ok(sound) => sound,
                Err(e) => {
                    let _ = opened.send(Err(e));
                    return;
                }
            };
            if opened.send(Ok(sound.clone())).is_err() {
                return;
            }
            sound.feed(&recordings, |i| core.studio_audio(&id, i));
        });
        cx.spawn(async move |this, cx| {
            let sound = match sound.await {
                Ok(Ok(sound)) => sound,
                Ok(Err(e)) => {
                    log::error!("studio: audio output: {e}");
                    let _ = this.update(cx, |this, cx| {
                        this.problem = Some("The sound output could not be opened. Check the audio device.".into());
                        cx.notify();
                    });
                    return;
                }
                Err(_) => return,
            };
            let kept = this.update(cx, |this, cx| {
                if this.play_request != request {
                    return false;
                }
                this.playing = Some(Playing { sound: sound.clone(), all, paused: false, recording: first, ms: 0.0 });
                cx.notify();
                true
            });
            if !matches!(kept, Ok(true)) {
                sound.stop();
                return;
            }
            // Follows the sound until it ends or another one replaces it.
            loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                let place = sound.place();
                let go_on = this.update(cx, |this, cx| {
                    let Some(p) = this.playing.as_mut().filter(|p| Arc::ptr_eq(&p.sound, &sound)) else { return false };
                    match place {
                        Place::At { .. } | Place::Starting if p.paused => return true,
                        Place::At { recording, ms } => (p.recording, p.ms) = (recording, ms),
                        Place::Starting => return true,
                        Place::Lost => {
                            this.problem = Some("The audio device was disconnected.".into());
                            this.stop(cx);
                        }
                        Place::Unreadable(i) => {
                            this.problem = Some(format!("The recording of paragraph {} could not be read. Record it again to replace it.", i + 1));
                            this.stop(cx);
                        }
                        Place::Finished => this.stop(cx),
                    }
                    cx.notify();
                    this.playing.is_some()
                });
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn pause(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.playing {
            p.paused = true;
            p.sound.set_paused(true);
            cx.notify();
        }
    }

    fn stop(&mut self, cx: &mut App) {
        self.play_request += 1;
        if let Some(p) = self.playing.take() {
            p.sound.stop();
            // Closing the device waits for its threads.
            cx.background_spawn(async move { drop(p.sound) }).detach();
        }
    }

    /// Plays, pauses, or resumes one paragraph's recording.
    fn toggle(&mut self, recording: usize, cx: &mut Context<Self>) {
        match &mut self.playing {
            Some(p) if p.recording == recording => self.toggle_paused(cx),
            _ => self.play(vec![recording], false, cx),
        }
    }

    fn toggle_paused(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.playing else { return };
        p.paused = !p.paused;
        p.sound.set_paused(p.paused);
        if !p.paused && State::get(cx).playing() {
            State::act(cx, |s, cx| s.control("pause", None, cx));
        }
        cx.notify();
    }

    /// The recording's waveform, read from its file the first time.
    fn wave(&mut self, g: &Generated, i: usize, cx: &mut Context<Self>) -> Option<Rc<[f32]>> {
        let (id, q) = (self.id()?, g.paragraphs.get(i)?);
        let key = format!("{id}/{}/{}/{}", q.file.as_ref()?, g.voice, q.duration_ms);
        match self.waves.get(&key) {
            Some(Wave::Ready(peaks)) => return Some(peaks.clone()),
            Some(_) => return None,
            None => {}
        }
        self.waves.insert(key.clone(), Wave::Loading);
        self.work(cx, move |core| core.studio_audio(&id, i).and_then(|wav| studio_audio::peaks(&wav)), move |this, peaks, _| {
            let wave = match peaks {
                Ok(p) => Wave::Ready(p.into()),
                Err(e) => {
                    log::warn!("studio: waveform: {e}");
                    Wave::Unreadable
                }
            };
            this.waves.insert(key, wave);
        });
        None
    }

    // ---- Drawing ----

    fn header(&self, project: &Project, takes: &[Take], window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let written = self.paragraphs.iter().filter(|p| !p.text.trim().is_empty()).count();
        let words: usize = self.paragraphs.iter().map(|p| format::word_count(&p.text)).sum();
        let ready = takes.iter().filter(|t| matches!(t, Take::Ready(_))).count();
        let about = if written == 0 {
            "Nothing written yet".to_string()
        } else {
            format!("{ready} of {written} recorded, {}, {}", format::plural(words, "word", "words"), format::listening_time(words, 1.0))
        };
        let playable: Vec<usize> = takes.iter().filter_map(Take::recorded).collect();
        let all_ready = project.generated.as_ref().is_some_and(|g| g.paragraphs.iter().all(|q| q.status == speakit_app::ParagraphStatus::Ready));
        let first_ready = project.generated.as_ref().is_some_and(|g| {
            g.paragraphs.iter().take(g.preview_count).all(|q| q.status == speakit_app::ParagraphStatus::Ready)
        });
        let any = project.generated.as_ref().is_some_and(|g| g.paragraphs.iter().any(|q| q.status == speakit_app::ParagraphStatus::Ready));
        let recording = self.recording(cx);
        let tight = window.viewport_size().width < px(860.);
        let sounding = self.playing.as_ref().is_some_and(|p| p.all && !p.paused);
        let (view, menu_view) = (cx.entity().downgrade(), cx.entity().downgrade());
        TitleBar::new().h(px(ui::HEADER)).pl_3().bg(t.content).child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap_3()
                .pr_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .max_w(px(420.))
                        .child(
                            Input::new(&self.name)
                                .small()
                                .appearance(false)
                                .font_weight(FontWeight::SEMIBOLD)
                                .aria_label("Project name"),
                        )
                        .child(div().px_2().text_xs().text_color(t.ink2).truncate().child(about)),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .child({
                            let label = if sounding { "Pause" } else { "Play all" };
                            let b = if tight { ui::icon_button("play-all", if sounding { I::Pause } else { I::Play }, label) } else {
                                Button::new("play-all").ghost().icon(if sounding { I::Pause } else { I::Play }).label(label)
                            };
                            b.disabled(playable.is_empty()).on_click(cx.listener(move |this, _, _, cx| {
                                if this.playing.as_ref().is_some_and(|p| p.all) {
                                    this.toggle_paused(cx);
                                } else {
                                    this.play(playable.clone(), true, cx);
                                }
                            }))
                        })
                        .child({
                            let b = if tight { ui::icon_button("export", I::Share, "Export") } else {
                                Button::new("export").ghost().icon(I::Share).label("Export")
                            };
                            b.disabled(!any).dropdown_menu(move |menu, _, _| {
                                let item = |label: &'static str, scope: &'static str| {
                                    let view = view.clone();
                                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| this.export(scope, window, cx));
                                    })
                                };
                                menu.item(item("First part as WAV", "preview").disabled(!first_ready)).item(
                                    item(if all_ready { "Whole recording as WAV" } else { "Recorded paragraphs as WAV" }, "all").disabled(recording),
                                )
                            })
                        })
                        .child(
                            ui::icon_button("project-menu", I::More, "Project menu").dropdown_menu(move |menu, _, _| {
                                let item = |label: &'static str, f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                                    let view = menu_view.clone();
                                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| f(this, window, cx));
                                    })
                                };
                                menu.item(item("Copy script", |this, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(this.text()))))
                                    .separator()
                                    .item(item("Delete project…", Self::ask_delete).danger().disabled(recording))
                            }),
                        )
                        .child(
                            ui::icon_button("inspector", I::Inspector, if self.inspector { "Hide details" } else { "Show details" })
                                .aria_expanded(self.inspector)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.inspector = !this.inspector;
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    fn paragraph(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if i >= self.paragraphs.len() {
            return div().into_any_element();
        }
        let t = Theme::get(cx);
        let drawn = self.drawn.clone();
        let (iteration, voice, g) = (drawn.iteration, &drawn.voice, &drawn.generated);
        let take = drawn.takes.get(i).cloned().unwrap_or(Take::None);
        let locked = self.recording(cx);
        let input = self.editor(i, window, cx);
        let empty = self.paragraphs[i].text.trim().is_empty();
        let look = Look::of(voice.as_deref());
        let accent = look.accent(t.dark);
        let faded = gpui::Rgba { a: 0.3, ..accent };

        let recorded = take.recorded();
        let sounding = self.playing.as_ref().filter(|p| Some(p.recording) == recorded);
        let active = sounding.is_some();
        let running = sounding.is_some_and(|p| !p.paused);
        let ms = sounding.map(|p| p.ms);
        let detail = recorded.and_then(|k| g.as_ref()?.paragraphs.get(k).cloned());
        let peaks = recorded.and_then(|k| self.wave(g.as_ref()?, k, cx));
        let longest = g.as_ref().map_or(1, |g| g.paragraphs.iter().map(|q| q.duration_ms).max().unwrap_or(1)).max(1);
        let old = matches!(take, Take::Old(..));

        let status: Option<(SharedString, gpui::Rgba)> = match &take {
            _ if empty => None,
            Take::None => Some(("Not recorded".into(), t.ink2)),
            Take::Waiting => Some(("Waiting".into(), t.ink2)),
            Take::Recording => Some(("Recording…".into(), accent)),
            Take::Failed(why) => Some((format!("Not recorded. {why}").into(), t.bad)),
            Take::Ready(_) => None,
            Take::Old(_, why) => Some((
                match why {
                    Why::Edited => "Changed since recording",
                    Why::Voice => "Recorded with another voice",
                    Why::Iteration => "From another iteration",
                }
                .into(),
                t.warn,
            )),
        };
        let mut notes = Vec::new();
        if let Some(q) = &detail {
            notes.push(match ms {
                Some(ms) => format!("{} / {}", format::time(ms as u64), format::time(q.duration_ms)),
                None => format::time(q.duration_ms),
            });
            if q.skipped_markers > 0 {
                notes.push(format!("{} left out, this voice does not know {}", format::plural(q.skipped_markers, "marker", "markers"),
                    if q.skipped_markers == 1 { "it" } else { "them" }));
            }
        }
        let strip = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_x_3()
            .min_h(px(26.))
            // In line with the text above it.
            .pl(px(14.))
            .text_xs()
            .when_some(peaks, |d, peaks| {
                let share = detail.as_ref().map_or(1.0, |q| q.duration_ms as f32 / longest as f32);
                let played = ms.zip(detail.as_ref()).map(|(ms, q)| ms / q.duration_ms.max(1) as f32);
                let on = if old { faded } else { accent };
                d.child(div().h(px(24.)).w(px((420.0 * share).max(56.0))).flex_shrink_1().child(wave::waveform(peaks, played, on, faded)))
            })
            .when(matches!(take, Take::None | Take::Waiting | Take::Recording) && !empty, |d| {
                let colour = if take == Take::Recording { accent } else { t.fill2 };
                d.child(div().h(px(24.)).w(px(120.)).child(wave::dots(colour)))
            })
            .children(notes.into_iter().map(|n| div().text_color(t.ink2).child(n)))
            .when_some(status, |d, (text, colour)| d.child(div().text_color(colour).child(text)));

        let play = {
            let label = format!("{} paragraph {}", if running { "Pause" } else { "Play" }, i + 1);
            ui::icon_button(("play", i), if running { I::Pause } else { I::Play }, label)
                .rounded(px(16.))
                .disabled(recorded.is_none())
                .when(recorded.is_some(), |b| b.text_color(accent))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(k) = recorded {
                        this.toggle(k, cx);
                    }
                }))
        };

        let split_here = input.clone();
        let join_back = input.clone();
        let join_next = input.clone();
        let view = cx.entity().downgrade();
        let first_part_ends = g.as_ref().is_some_and(|g| {
            !g.accepted && g.version == iteration && g.preview_count < g.paragraphs.len() && recorded == Some(g.preview_count - 1)
        });
        div()
            .w_full()
            .px_4()
            .child(
                div()
                    .id(("paragraph", i))
                    .role(Role::Group)
                    .aria_label(format!("Paragraph {}", i + 1))
                    .max_w(px(ui::COLUMN))
                    .mx_auto()
                    .mb_1()
                    .flex()
                    .gap_1()
                    .p_2()
                    .rounded(px(14.))
                    .when(active, |d| d.bg(gpui::Rgba { a: 0.09, ..accent }))
                    .child(div().flex_none().pt(px(2.)).child(play))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .capture_action(cx.listener(move |this, action: &Enter, window, cx| {
                                if !action.secondary {
                                    cx.stop_propagation();
                                    // An empty paragraph is already a new one.
                                    if !this.recording(cx) && !split_here.read(cx).value().is_empty() {
                                        if let Some(i) = this.position(&split_here) {
                                            this.insert(i, "\n", window, cx);
                                        }
                                    }
                                }
                            }))
                            // Reaches here only from the very start of the text.
                            .on_action(cx.listener(move |this, _: &Backspace, window, cx| {
                                if let Some(i) = this.position(&join_back).filter(|i| *i > 0 && !this.recording(cx)) {
                                    this.join(i - 1, window, cx);
                                }
                            }))
                            .capture_action(cx.listener(move |this, _: &Delete, window, cx| {
                                let Some(i) = this.position(&join_next).filter(|_| !this.recording(cx)) else { return };
                                let end = this.paragraphs[i].text.len();
                                if i + 1 < this.paragraphs.len() && join_next.read(cx).selected_range() == (end..end) {
                                    cx.stop_propagation();
                                    this.join(i, window, cx);
                                }
                            }))
                            .capture_action(cx.listener(|this, _: &Undo, _, _| this.replaying = Some(true)))
                            .capture_action(cx.listener(|this, _: &Redo, window, cx| {
                                this.replaying = Some(false);
                                if this.typing_undone == 0 && this.history.can_redo() {
                                    cx.stop_propagation();
                                    this.step_back(false, window, cx);
                                }
                            }))
                            // These two reach here only from an editor with nothing to replay.
                            .on_action(cx.listener(|this, _: &Undo, window, cx| this.step_back(true, window, cx)))
                            .on_action(cx.listener(|this, _: &Redo, window, cx| this.step_back(false, window, cx)))
                            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| this.leave(true, window, cx)))
                            .capture_action(cx.listener(|this, _: &MoveLeft, window, cx| this.leave(true, window, cx)))
                            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| this.leave(false, window, cx)))
                            .capture_action(cx.listener(|this, _: &MoveRight, window, cx| this.leave(false, window, cx)))
                            .child(
                                Textarea::new(&input)
                                    .appearance(false)
                                    .bordered(false)
                                    .readonly(locked)
                                    .aria_label(format!("Paragraph {}", i + 1))
                                    .on_paste(move |item, window, cx| {
                                        let Some(text) = item.text().filter(|t| t.contains(['\n', '\r'])) else { return false };
                                        view.update(cx, |this, cx| {
                                            let i = this.current;
                                            if !this.recording(cx) && i < this.paragraphs.len() {
                                                this.insert(i, &text, window, cx);
                                            }
                                        })
                                        .is_ok()
                                    })
                                    .px_1()
                                    .py_0p5()
                                    .text_size(px(17.))
                                    .line_height(px(27.)),
                            )
                            .child(strip),
                    ),
            )
            .when(first_part_ends, |d| {
                d.child(
                    div()
                        .max_w(px(ui::COLUMN))
                        .mx_auto()
                        .flex()
                        .items_center()
                        .gap_3()
                        .py_2()
                        .text_xs()
                        .text_color(t.ink2)
                        .child("First part ends here")
                        .child(div().flex_1().h(px(1.)).bg(t.line)),
                )
            })
            .into_any_element()
    }

    /// Arrow keys carry on into the next paragraph at either end of the text.
    fn leave(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let i = self.current;
        let Some(input) = self.paragraphs.get(i).and_then(|p| p.editor.as_ref()).map(|e| e.input.clone()) else { return };
        let end = self.paragraphs[i].text.len();
        let edge = if back { 0 } else { end };
        if input.read(cx).selected_range() != (edge..edge) {
            return;
        }
        if back && i > 0 {
            cx.stop_propagation();
            let caret = self.paragraphs[i - 1].text.len();
            self.focus(i - 1, caret, window, cx);
        } else if !back && i + 1 < self.paragraphs.len() {
            cx.stop_propagation();
            self.focus(i + 1, 0, window, cx);
        }
    }

    /// The bar under the script: what to do next, and what is going on.
    fn next(&self, project: &Project, texts: &[String], cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = Theme::get(cx);
        let next = if self.starting {
            Step::Busy(None)
        } else {
            let installed = |id: &&str| {
                let voices = &State::get(cx).voices;
                voices.is_empty() || voices.iter().any(|v| v.id == **id)
            };
            step(texts, project.generated.as_ref(), project.current, project.voice.as_deref().filter(installed))
        };
        let mut buttons: Vec<(&'static str, &'static str)> = Vec::new();
        let text: SharedString = match &next {
            Step::Write => return None,
            Step::ChooseVoice => "Choose a voice for this project to record it.".into(),
            Step::First(why) => {
                buttons = vec![("Record first part", "preview"), ("Record everything", "all")];
                match why {
                    None => "Hear the opening first. If the voice suits it, record the rest.",
                    Some(Why::Voice) => "The recording was made with another voice. Hear the opening in this one first.",
                    Some(_) => "The recording is from another iteration. Hear the opening of this one first.",
                }
                .into()
            }
            Step::FirstAgain => {
                buttons = vec![("Record first part", "preview"), ("Record everything", "all")];
                "The first part changed or is not complete. Record it again to hear it.".into()
            }
            Step::Accept => {
                buttons = vec![("Record the rest", "rest"), ("Redo first part", "preview")];
                "The first part is ready. Listen, then carry on when it sounds right.".into()
            }
            Step::Changed(0) => {
                buttons = vec![("Update recording", "rest")];
                "Paragraphs were moved or removed after recording.".into()
            }
            Step::Changed(n) => {
                buttons = vec![(if *n == 1 { "Record it" } else { "Record them" }, "rest"), ("Record everything again", "all")];
                format!("{} recording.", if *n == 1 { "1 paragraph needs".into() } else { format!("{} paragraphs need", format::count(*n)) }).into()
            }
            Step::Missing(n) => {
                buttons = vec![("Record what is missing", "rest"), ("Record everything again", "all")];
                format!("{} not recorded yet.", if *n == 1 { "1 paragraph is".into() } else { format!("{} paragraphs are", format::count(*n)) }).into()
            }
            Step::Done => {
                buttons = vec![("Record everything again", "all")];
                "Everything is recorded.".into()
            }
            Step::Busy(None) => "Starting to record…".into(),
            Step::Busy(Some((i, n))) => format!("Recording paragraph {i} of {n}").into(),
        };
        let busy = matches!(next, Step::Busy(_));
        let done = next == Step::Done;
        let stopped = project.generated.as_ref().and_then(|g| g.error.as_deref()) == Some("Generation stopped.");
        // The recorder's own words, said the way this screen says them.
        let trouble = project.generated.as_ref().and_then(|g| g.error.as_deref()).filter(|_| matches!(next, Step::Missing(_) | Step::FirstAgain)).map(
            |e| match e {
                "Generation stopped." => "Recording was stopped.".to_string(),
                e if e.starts_with("Some paragraphs could not") => "Something went wrong. Try again, or choose another voice.".to_string(),
                e => e.to_string(),
            },
        );
        Some(
            div()
                .flex_none()
                .px_4()
                .py_2p5()
                .border_t_1()
                .border_color(t.line)
                .child(
                    div()
                        .max_w(px(ui::COLUMN))
                        .mx_auto()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("next")
                                .role(Role::Status)
                                .aria_label(text.clone())
                                .flex_1()
                                .min_w(px(170.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .when(done, |d| d.child(icon(I::Check).text_color(t.ok)))
                                .child(
                                    div()
                                        .min_w_0()
                                        .child(div().child(text))
                                        .when_some(trouble, |d, e| d.child(div().text_xs().text_color(if stopped { t.ink2 } else { t.bad }).child(e))),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .gap_2()
                                .when(busy, |d| {
                                    let stop = ui::button("stop-recording", "Stop").small().disabled(self.starting);
                                    d.child(stop.on_click(cx.listener(|this, _, _, cx| this.stop_recording(cx))))
                                })
                                .children(buttons.into_iter().enumerate().map(|(i, (label, scope))| {
                                    let b = if i == 0 && !done { ui::primary(scope, label) } else { ui::button(scope, label) };
                                    b.small().on_click(cx.listener(move |this, _, _, cx| this.record(scope, cx)))
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    fn welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let projects = State::get(cx).projects.clone();
        let new = || ui::primary("first-project", "New project").icon(I::Plus).on_click(|_, _, cx| Self::new_project(cx));
        let body = if projects.is_empty() {
            ui::empty(
                "Turn a script into a recording",
                "Write or paste a script, hear the first part in the voice you choose, then record the rest and save it as an audio file.",
                new(),
                cx,
            )
            .into_any_element()
        } else {
            let rows = projects.iter().map(|p| {
                let id = p.id.clone();
                let about = match (p.running, p.total) {
                    (true, _) => "Recording".to_string(),
                    (_, 0) => "Nothing recorded yet".to_string(),
                    (_, n) => format!("{} of {} recorded", p.ready, format::plural(n, "paragraph", "paragraphs")),
                };
                ui::row(p.name.clone(), Some(about.into()), ui::button(SharedString::from(format!("open-{id}")), "Open").small()
                    .accessibility_label(format!("Open {}", p.name))
                    .on_click(move |_, _, cx| {
                        let id = id.clone();
                        State::act(cx, |s, cx| {
                            s.screen = Screen::Studio(Some(id));
                            cx.notify();
                        });
                    }), cx).into_any_element()
            });
            div()
                .id("projects-list")
                .size_full()
                .overflow_y_scroll()
                .p_5()
                .child(div().max_w(px(ui::COLUMN)).mx_auto().flex().flex_col().gap_4().child(ui::group(rows, cx)).child(div().flex().child(new())))
                .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(t.ink)
            .child(ui::header("Studio", "Scripts recorded as audio files", div(), cx))
            .children(self.banner(cx))
            .children(ui::notice(cx).map(|notice| div().px_5().pt_1().child(notice)))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    fn banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let problem = self.problem.clone()?;
        let close = ui::icon_button("dismiss", I::Close, "Dismiss").small().on_click(cx.listener(|this, _, _, cx| {
            this.problem = None;
            cx.notify();
        }));
        Some(div().flex_none().px_4().pb_2().child(ui::banner(problem, Tone::Bad, close, cx)).into_any_element())
    }
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(project) = self.project(cx).cloned() else { return self.welcome(cx) };
        let t = Theme::get(cx);
        let texts: Vec<String> = self.paragraphs.iter().map(|p| p.text.clone()).collect();
        let takes = takes(&texts, project.generated.as_ref(), project.current, project.voice.as_deref());
        let header = self.header(&project, &takes, window, cx).into_any_element();
        let next = self.next(&project, &texts, cx);
        self.drawn = Rc::new(Drawn {
            takes,
            generated: project.generated.clone(),
            iteration: project.current,
            voice: project.voice.clone(),
        });
        let narrow = window.viewport_size().width < px(NARROW);
        let inspector = self.inspector.then(|| self.inspector(&project, narrow, window, cx));
        let items = list(self.list.clone(), cx.processor(|this, i, window, cx| this.paragraph(i, window, cx))).size_full();
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(t.ink)
            .child(header)
            .children(self.banner(cx))
            .children(ui::notice(cx).map(|notice| div().px_5().pt_1().child(notice)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id("script")
                                    .flex_1()
                                    .min_h_0()
                                    .pt_1()
                                    .cursor_text()
                                    .on_mouse_down(MouseButton::Left, cx.listener(Self::below))
                                    .child(items),
                            )
                            .children(next),
                    )
                    .children(inspector),
            )
            .into_any_element()
    }
}

/// Asks before something is deleted for good.
fn confirm(
    title: String,
    message: &'static str,
    accept: &'static str,
    yes: impl Fn(&(), &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let yes = Rc::new(yes);
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let yes = yes.clone();
        dialog
            .title(title.clone())
            .description(message)
            .button_props(DialogButtonProps::default().ok_text(accept).ok_variant(ButtonVariant::Danger).cancel_text("Keep").show_cancel(true))
            .on_ok(move |_, window, cx| {
                yes(&(), window, cx);
                true
            })
    });
}

fn saved_to(path: String, window: &mut Window, cx: &mut App) {
    let path = PathBuf::from(path);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = path.parent().map(PathBuf::from).unwrap_or_default();
    let note = Notification::success(format!("Saved in {}", folder.display())).title(name).action(move |_, _, cx| {
        let folder = folder.clone();
        ui::button("show-in-folder", "Show in folder").small().on_click(cx.listener(move |note: &mut Notification, _, window, cx| {
            if let Err(e) = speakit_app::platform::open_folder(&folder) {
                log::error!("studio: open folder: {e}");
            }
            note.dismiss(window, cx);
        }))
    });
    window.push_notification(note, cx);
}
