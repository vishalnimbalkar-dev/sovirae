//! Settings, a page in the main window: a list of sections beside the
//! chosen one, and a search over all of them.

mod appearance;
mod chrome;
pub(crate) mod performance;
mod playback;
mod privacy;
mod pronunciation;
mod shortcuts;
pub(crate) mod slider;
mod startup;

use gpui::prelude::*;
use gpui::{div, px, AnyElement, App, Context, Entity, FontWeight, Role, ScrollHandle, SharedString, Subscription, Window};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable as _};

use crate::icons::{icon, I};
use crate::state::State;
use crate::theme::Theme;
use crate::ui;

/// One setting, with the words a search should find it by.
pub struct Item {
    words: String,
    element: AnyElement,
}

impl Item {
    pub fn new(words: impl Into<String>, element: impl IntoElement) -> Self {
        Self { words: words.into().to_lowercase(), element: element.into_any_element() }
    }

    /// A row: found by its label and hint.
    pub fn row(label: &str, hint: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> Self {
        let hint: SharedString = hint.into();
        let words = format!("{label} {hint}");
        let hint = (!hint.is_empty()).then_some(hint);
        Self::new(words, ui::row(label.to_string(), hint, control, cx))
    }

    pub fn also(mut self, words: &str) -> Self {
        self.words.push(' ');
        self.words.push_str(&words.to_lowercase());
        self
    }
}

/// Rows that belong together, with an optional title.
pub struct Group {
    title: Option<&'static str>,
    about: Option<&'static str>,
    items: Vec<Item>,
    /// The item draws its own surface instead of sitting on a shared one.
    bare: bool,
}

impl Group {
    pub fn new(items: Vec<Item>) -> Self {
        Self { title: None, about: None, items, bare: false }
    }
    pub fn titled(title: &'static str, about: Option<&'static str>, items: Vec<Item>) -> Self {
        Self { title: Some(title), about, items, bare: false }
    }
    /// An editor or list that lays itself out.
    pub fn bare(about: Option<&'static str>, item: Item) -> Self {
        Self { title: None, about, items: vec![item], bare: true }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Appearance,
    Playback,
    Performance,
    Pronunciation,
    Shortcuts,
    Chrome,
    Startup,
    Privacy,
}

impl Section {
    const ALL: [(Section, I, &'static str); 8] = [
        (Section::Appearance, I::Appearance, "Appearance"),
        (Section::Playback, I::Speaker, "Playback"),
        (Section::Performance, I::Performance, "Performance"),
        (Section::Pronunciation, I::Words, "Pronunciation"),
        (Section::Shortcuts, I::Keys, "Shortcuts"),
        (Section::Chrome, I::Web, "Chrome"),
        (Section::Startup, I::Redo, "Startup"),
        (Section::Privacy, I::Lock, "Privacy"),
    ];
}

pub struct Settings {
    section: Section,
    search: Entity<InputState>,
    scroll: ScrollHandle,
    playback: playback::Playback,
    appearance: appearance::Appearance,
    pronunciation: Entity<pronunciation::Pronunciation>,
    shortcuts: Entity<shortcuts::Shortcuts>,
    chrome: Entity<chrome::Chrome>,
    _subscriptions: Vec<Subscription>,
}

impl Settings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        let state = State::entity(cx);
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self {
            section: Section::Appearance,
            search,
            scroll: ScrollHandle::new(),
            playback: playback::Playback::new(window, cx),
            appearance: appearance::Appearance::new(window, cx),
            pronunciation: cx.new(|cx| pronunciation::Pronunciation::new(window, cx)),
            shortcuts: cx.new(|cx| shortcuts::Shortcuts::new(window, cx)),
            chrome: cx.new(|cx| chrome::Chrome::new(window, cx)),
            _subscriptions: subscriptions,
        }
    }

    pub fn open(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        self.scroll.set_offset(gpui::Point::default());
        if section == Section::Chrome {
            State::act(cx, |s, cx| s.load_bridge(cx));
        }
        cx.notify();
    }

    fn groups(&self, section: Section, cx: &App) -> Vec<Group> {
        match section {
            Section::Appearance => self.appearance.groups(cx),
            Section::Playback => self.playback.groups(cx),
            Section::Performance => performance::groups(cx),
            Section::Pronunciation => vec![Group::bare(
                Some("Say a word or phrase differently. The text on screen keeps its spelling."),
                Item::new("pronunciation words say spoken written as", self.pronunciation.clone()),
            )],
            Section::Shortcuts => vec![Group::bare(None, Item::new(
                "shortcuts keys keyboard hotkeys global clipboard selection play pause skip speed stop",
                self.shortcuts.clone(),
            ))],
            Section::Chrome => vec![Group::bare(None, Item::new(
                "chrome browser extension connection install allowed page language test",
                self.chrome.clone(),
            ))],
            Section::Startup => startup::groups(cx),
            Section::Privacy => privacy::groups(cx),
        }
    }

    fn show(groups: Vec<Group>, cx: &App) -> Vec<AnyElement> {
        let mut out = Vec::new();
        for g in groups {
            let mut block = div().flex().flex_col().gap_2();
            if let Some(title) = g.title {
                block = block.child(ui::section(title, g.about, cx));
            } else if let Some(about) = g.about {
                block = block.child(div().px_1().text_sm().text_color(Theme::get(cx).ink2).child(about));
            }
            let elements: Vec<_> = g.items.into_iter().map(|i| i.element).collect();
            block = if g.bare { block.children(elements) } else { block.child(ui::group(elements, cx)) };
            out.push(block.into_any_element());
        }
        out
    }

    fn results(&self, query: &str, cx: &App) -> Vec<AnyElement> {
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut out = Vec::new();
        for (section, i, name) in Section::ALL {
            let in_name = words.iter().all(|w| name.to_lowercase().contains(w));
            let groups: Vec<Group> = self
                .groups(section, cx)
                .into_iter()
                .filter_map(|mut g| {
                    g.items.retain(|item| in_name || words.iter().all(|w| item.words.contains(w)));
                    (!g.items.is_empty()).then_some(g)
                })
                .collect();
            if groups.is_empty() {
                continue;
            }
            let t = Theme::get(cx);
            out.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .child(icon(i).text_color(t.accent))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                    .into_any_element(),
            );
            out.extend(Self::show(groups, cx));
        }
        out
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let query = self.search.read(cx).value().trim().to_lowercase();
        let searching = !query.is_empty();
        let narrow = window.viewport_size().width < px(840.);
        let body = if searching {
            let found = self.results(&query, cx);
            if found.is_empty() {
                vec![div()
                    .text_sm()
                    .text_color(t.ink2)
                    .child(format!("No setting matches “{query}”."))
                    .into_any_element()]
            } else {
                found
            }
        } else {
            Self::show(self.groups(self.section, cx), cx)
        };
        let title = Section::ALL.iter().find(|(s, _, _)| *s == self.section).map_or("", |(_, _, n)| n);
        let heading = if searching { "Search results" } else { title };

        let list = div()
            .id("sections")
            .role(Role::TabList)
            .aria_label("Settings sections")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(if narrow { 52. } else { 184. }))
            .gap_0p5()
            .pl_3()
            .pr_2()
            .children(Section::ALL.map(|(section, i, name)| {
                let on = section == self.section && !searching;
                div()
                    .id(name)
                    .role(Role::Tab)
                    .aria_label(name)
                    .aria_selected(on)
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(32.))
                    .px_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .focus_visible(|s| s.border_color(t.accent))
                    .text_sm()
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.fill2).font_weight(FontWeight::MEDIUM))
                    .when(!on, |d| d.hover(|s| s.bg(t.fill)))
                    .child(icon(i).text_color(if on { t.accent } else { t.ink2 }))
                    .when(!narrow, |d| d.child(name))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.search.update(cx, |s, cx| s.set_value("", window, cx));
                        this.open(section, cx);
                    }))
            }));

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(ui::header(
                "Settings",
                "Changes apply immediately and stay on this computer",
                div().w(px(220.)).child(
                    Input::new(&self.search)
                        .small()
                        .prefix(Icon::from(I::Search).small().text_color(t.ink2))
                        .cleanable(true),
                ),
                cx,
            ))
            .children(ui::notice(cx).map(|notice| div().px_5().pt_1().child(notice)))
            .child(
                div().flex_1().min_h_0().flex().pt_2().child(list).child(
                    div()
                        .id("settings-body")
                        .flex_1()
                        .min_w_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .px_5()
                        .pb_8()
                        .child(
                            div()
                                .max_w(px(ui::COLUMN))
                                .flex()
                                .flex_col()
                                .gap_5()
                                .child(div().px_1().text_xl().font_weight(FontWeight::SEMIBOLD).child(heading))
                                .children(body),
                        ),
                ),
            )
    }
}
