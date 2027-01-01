//! Voices: the chosen one, the models they come from, and all of a model's
//! voices. Switching models only browses; choosing a voice makes it current.

mod filter;
mod model;
mod motion;
pub mod pick;

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{
    div, list, px, AnyElement, App, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, ListAlignment, ListOffset, ListState,
    Role, SharedString, Subscription, Window,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _};
use serde_json::json;
use speakit_app::VoiceInfo;

use self::filter::{Filter, Gender};
use self::motion::Motion;
use crate::format;
use crate::icons::{icon, I};
use crate::shape::voice_shape;
use crate::state::State;
use crate::theme::Theme;
use crate::ui;

const HERO: &str = "hero";
/// List items before the first row of voices: the chosen voice, the controls.
const LEAD: usize = 2;
const CARD: f32 = 128.0;
const PADDING: f32 = 20.0;

pub struct Voices {
    /// The model whose voices are shown; `None` follows the chosen voice.
    browse: Option<String>,
    filter: Filter,
    search: Entity<InputState>,
    /// The current model's voices that pass the filter.
    shown: Vec<VoiceInfo>,
    columns: usize,
    list: ListState,
    /// The voice arrow keys start from; the only one Tab stops at.
    cursor: usize,
    focus: FocusHandle,
    motion: Motion,
    /// The voice whose preview was started here, and the session before it.
    previewing: Option<(String, u64)>,
    /// Problems with a model that the app logic did not report itself.
    problems: HashMap<String, String>,
    /// The chosen version of a model with several, by model.
    versions: HashMap<String, String>,
    _subscriptions: Vec<Subscription>,
}

impl Voices {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search voices"));
        let subscriptions = vec![
            cx.observe(&State::entity(cx), |this, _, cx| this.refresh(cx)),
            cx.subscribe(&search, |this, search, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.filter.query = search.read(cx).value().to_string();
                    this.cursor = 0;
                    this.refresh(cx);
                }
            }),
        ];
        let mut this = Self {
            browse: None,
            filter: Filter::default(),
            search,
            shown: Vec::new(),
            columns: 1,
            list: ListState::new(LEAD, ListAlignment::Top, px(400.)),
            cursor: 0,
            focus: cx.focus_handle(),
            motion: Motion::default(),
            previewing: None,
            problems: HashMap::new(),
            versions: HashMap::new(),
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    /// The id of the model being looked at.
    fn model(&self, cx: &App) -> String {
        self.browse
            .clone()
            .or_else(|| State::get(cx).voice().map(|v| v.model.clone()))
            .unwrap_or_else(|| "system".into())
    }

    fn pool(&self, cx: &App) -> Vec<VoiceInfo> {
        let model = self.model(cx);
        State::get(cx).voices.iter().filter(|v| v.model == model).cloned().collect()
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let pool = self.pool(cx);
        // A language the model lacks falls back to all languages.
        if self.filter.language.as_ref().is_some_and(|l| !filter::languages(&pool).iter().any(|(n, _)| n == l)) {
            self.filter.language = None;
        }
        self.shown = filter::by_language(pool.into_iter().filter(|v| self.filter.matches(v)));
        let chosen = State::get(cx).voice().map(|v| v.id.clone());
        if !self.focus_moved(chosen.as_deref()) {
            self.cursor = self.shown.iter().position(|v| Some(&v.id) == chosen.as_ref()).unwrap_or(0);
        }
        self.follow_preview(cx);
        cx.notify();
    }

    /// Moves the shape of the voice being previewed, until the preview ends.
    fn follow_preview(&mut self, cx: &mut Context<Self>) {
        let s = State::get(cx);
        let Some((id, before)) = self.previewing.clone() else { return };
        // It starts a moment after it is asked for, as a new session, unless
        // something went wrong.
        let started = s.snapshot.session_id != before;
        let over = started && !preview_active(s) || s.notice.is_some();
        if over {
            self.previewing = None;
        }
        let strength = if over { 0.0 } else { 0.3 + 0.7 * s.level() };
        self.motion.set(&id, strength);
        if s.voice().is_some_and(|v| v.id == id) {
            self.motion.set(HERO, strength);
        }
    }

    fn is_previewing(&self, id: &str) -> bool {
        self.previewing.as_ref().is_some_and(|(p, _)| p == id)
    }

    /// True while the arrow keys are away from the chosen voice.
    fn focus_moved(&self, chosen: Option<&str>) -> bool {
        self.cursor > 0 && self.shown.get(self.cursor).is_some_and(|v| Some(v.id.as_str()) != chosen)
    }

    fn set_filter(&mut self, change: impl FnOnce(&mut Filter), cx: &mut Context<Self>) {
        change(&mut self.filter);
        self.cursor = 0;
        self.refresh(cx);
    }

    fn show_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.set_filter(|f| *f = Filter::default(), cx);
    }

    fn browse(&mut self, model: String, window: &mut Window, cx: &mut Context<Self>) {
        self.browse = Some(model);
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.set_filter(
            |f| {
                f.gender = None;
                f.query.clear();
            },
            cx,
        );
    }

    fn choose(&mut self, id: &str, cx: &mut Context<Self>) {
        // From here on the page follows the chosen voice again.
        self.browse = None;
        let id = id.to_string();
        State::act(cx, |s, cx| s.set(json!({ "voice": id }), cx));
    }

    /// Starts using a model with the voice closest to the current one.
    fn use_model(&mut self, model: &str, cx: &mut Context<Self>) {
        let s = State::get(cx);
        let pool: Vec<VoiceInfo> = s.voices.iter().filter(|v| v.model == model).cloned().collect();
        let language = self.filter.language.clone().or_else(|| s.voice().map(|v| format::language(&v.language)));
        if let Some(v) = filter::pick(&pool, language.as_deref(), self.filter.gender) {
            self.choose(&v.id, cx);
        }
    }

    fn preview(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some((old, _)) = self.previewing.take() {
            self.motion.set(&old, 0.0);
            self.motion.set(HERO, 0.0);
            if old == id {
                State::act(cx, |s, cx| s.control("stop", None, cx));
                cx.notify();
                return;
            }
        }
        self.previewing = Some((id.clone(), State::get(cx).snapshot.session_id));
        State::act(cx, |s, cx| {
            s.notice = None;
            s.core.preview_voice(id);
            cx.notify();
        });
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() || self.shown.is_empty() {
            return;
        }
        let (at, last) = (self.cursor, self.shown.len() - 1);
        let to = match event.keystroke.key.as_str() {
            "left" => at.saturating_sub(1),
            "right" => (at + 1).min(last),
            "up" if at >= self.columns => at - self.columns,
            "down" if at + self.columns <= last => at + self.columns,
            "down" if at / self.columns < last / self.columns => last,
            "home" => 0,
            "end" => last,
            _ => return,
        };
        cx.stop_propagation();
        self.cursor = to;
        let row = LEAD + to / self.columns;
        if to == 0 {
            // Also brings back the chosen voice and the filters.
            self.list.scroll_to(ListOffset::default());
        } else if self.list.bounds_for_item(row).is_some() {
            self.list.scroll_to_reveal_item(row);
        } else {
            // Not laid out yet, so its place is only a guess: put it on top.
            self.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.) });
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    // ---- The chosen voice ----

    fn hero(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let s = State::get(cx);
        let (time, level) = self.motion.of(HERO);
        let Some(v) = s.voice().cloned() else {
            return div().p_5().text_color(t.ink2).child("Looking for voices…").into_any_element();
        };
        let gender = match Gender::of(&v) {
            Gender::Other => String::new(),
            g => format!(", {}", g.label().to_lowercase()),
        };
        let about = format!("{}{gender}, from {}", format::language(&v.language), s.model_name(&v.model));
        let runs = s.runs_on();
        let speaking = self.is_previewing(&v.id);
        let id = v.id.clone();
        let say = if speaking { "Stop" } else { "Preview" };
        div()
            .flex()
            .items_center()
            .gap_6()
            .px(px(PADDING))
            .pt_1()
            .pb_4()
            .child(
                div()
                    .id("hero-shape")
                    .size(px(176.))
                    .flex_none()
                    .on_hover(cx.listener(|this, over: &bool, _, cx| {
                        if this.previewing.is_none() {
                            this.motion.hover(HERO, *over);
                            cx.notify();
                        }
                    }))
                    .child(voice_shape(State::get(cx).look(&v.id), t.dark, time, level)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(34.))
                            .line_height(px(40.))
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(format::voice_name(&v.name).to_string()),
                    )
                    .child(div().text_sm().text_color(t.ink2).child(about))
                    .child(div().text_sm().text_color(t.ink2).child(runs))
                    .when(v.approximate_pronunciation, |d| {
                        d.child(div().text_sm().text_color(t.warn).child("Pronunciation is approximate in this language."))
                    })
                    .child(
                        div().mt_3().flex().child(
                            Button::new("preview")
                                .primary()
                                .label(say)
                                .icon(if speaking { I::Close } else { I::Play })
                                .accessibility_label(format!("{say} {}", format::voice_name(&v.name)))
                                .on_click(cx.listener(move |this, _, _, cx| this.preview(id.clone(), cx))),
                        ),
                    ),
            )
            .into_any_element()
    }

    // ---- Models and filters ----

    fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let pool = self.pool(cx);
        let current = self.model(cx);
        let models = State::get(cx).models.clone();
        let count = models.len();
        let tabs = div()
            .id("models")
            .role(Role::TabList)
            .aria_label("Voice models")
            .flex()
            .flex_none()
            .p(px(2.))
            .gap(px(2.))
            .rounded(px(9.))
            .bg(t.fill)
            .children(models.iter().enumerate().map(|(i, m)| {
                let on = m.id == current;
                let id = m.id.clone();
                div()
                    .id(SharedString::from(format!("model-{}", m.id)))
                    .role(Role::Tab)
                    .aria_label(m.name.clone())
                    .aria_selected(on)
                    .aria_position_in_set(i + 1)
                    .aria_size_of_set(count)
                    .tab_index(0)
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .focus_visible(|s| s.border_color(t.accent))
                    .px_3()
                    .py_1()
                    .rounded(px(7.))
                    .text_sm()
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.raise).shadow_xs().font_weight(FontWeight::MEDIUM))
                    .when(!on, |d| d.hover(|s| s.bg(t.fill)))
                    .child(model::short_name(&m.name))
                    .on_click(cx.listener(move |this, _, window, cx| this.browse(id.clone(), window, cx)))
            }));
        let card = models.iter().find(|m| m.id == current).map(|m| self.model_card(m, cx));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .px(px(PADDING))
            .pb_2()
            .child(div().flex().child(tabs))
            .children(card)
            .when(!pool.is_empty(), |d| d.child(self.filters(&pool, cx)))
            .into_any_element()
    }

    fn filters(&self, pool: &[VoiceInfo], cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let languages = filter::languages(pool);
        let genders: Vec<_> = self.filter.gender_counts(pool).into_iter().filter(|(_, n)| *n > 0).collect();
        let view = cx.entity();

        let language_label =
            self.filter.language.clone().unwrap_or_else(|| "All languages".into());
        let chosen = self.filter.language.clone();
        let total = pool.len();
        let language = Button::new("language")
            .outline()
            .small()
            .label(language_label.clone())
            .dropdown_caret(true)
            .accessibility_label(format!("Language: {language_label}"))
            .dropdown_menu({
                let view = view.clone();
                move |menu, _, _| {
                    let item = |label: String, value: Option<String>| {
                        let view = view.clone();
                        PopupMenuItem::new(label).checked(value == chosen).on_click(move |_, _, cx| {
                            let value = value.clone();
                            view.update(cx, |this, cx| this.set_filter(|f| f.language = value, cx));
                        })
                    };
                    let menu = menu.scrollable(true).max_h(px(360.));
                    languages.iter().fold(menu.item(item(format!("All languages ({total})"), None)), |menu, (name, n)| {
                        menu.item(item(format!("{name} ({n})"), Some(name.clone())))
                    })
                }
            });

        let gender_label = self.filter.gender.map_or("Any gender", Gender::label);
        let chosen = self.filter.gender;
        let any: usize = genders.iter().map(|(_, n)| n).sum();
        let gender = Button::new("gender")
            .outline()
            .small()
            .label(gender_label)
            .dropdown_caret(true)
            .accessibility_label(format!("Gender: {gender_label}"))
            .dropdown_menu(move |menu, _, _| {
                let item = |label: String, value: Option<Gender>| {
                    let view = view.clone();
                    PopupMenuItem::new(label)
                        .checked(value == chosen)
                        .on_click(move |_, _, cx| view.update(cx, |this, cx| this.set_filter(|f| f.gender = value, cx)))
                };
                genders
                    .iter()
                    .fold(menu.item(item(format!("Any ({any})"), None)), |menu, (g, n)| {
                        menu.item(item(format!("{} ({n})", g.label()), Some(*g)))
                    })
            });

        let shown = if self.filter.is_empty() {
            format::plural(pool.len(), "voice", "voices")
        } else {
            format!("{} of {} voices", format::count(self.shown.len()), format::count(pool.len()))
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div().w(px(200.)).child(
                    Input::new(&self.search)
                        .small()
                        .prefix(Icon::from(I::Search).small().text_color(t.ink2))
                        .cleanable(true)
                        .aria_label("Search voices"),
                ),
            )
            .child(language)
            .child(gender)
            .child(div().flex_1())
            .child(div().id("count").role(Role::Status).text_xs().text_color(t.ink2).child(shown))
            .when(!self.filter.is_empty(), |d| {
                d.child(
                    ui::button("show-all", "Show all")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| this.show_all(window, cx))),
                )
            })
            .into_any_element()
    }

    // ---- The voices ----

    fn card(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let v = &self.shown[index];
        let chosen = State::get(cx).voice().is_some_and(|c| c.id == v.id);
        let speaking = self.is_previewing(&v.id);
        let name = SharedString::from(format::voice_name(&v.name).to_string());
        let language = format::language(&v.language);
        let (time, level) = self.motion.of(&v.id);
        let note = if v.approximate_pronunciation { "Approximate pronunciation" } else { "" };
        let (id, hovered, sample) = (v.id.clone(), v.id.clone(), v.id.clone());
        let group = SharedString::from(format!("card-{}", v.id));
        div()
            .id(SharedString::from(v.id.clone()))
            .group(group.clone())
            .role(Role::RadioButton)
            .aria_label(format!("{name}, {language}{}{note}", if note.is_empty() { "" } else { ", " }))
            .aria_toggled(chosen.into())
            .aria_position_in_set(index + 1)
            .aria_size_of_set(self.shown.len())
            .when(index == self.cursor, |d| d.track_focus(&self.focus).tab_index(0))
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(CARD - 8.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px_1()
            .rounded(px(14.))
            .border_2()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(t.accent))
            .cursor_pointer()
            .when(chosen, |d| d.bg(t.tint(0.14)))
            .when(!chosen, |d| d.hover(|s| s.bg(t.fill)))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if !this.is_previewing(&hovered) {
                    this.motion.hover(&hovered, *over);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cursor = index;
                this.choose(&id, cx);
            }))
            .child(div().size(px(66.)).child(voice_shape(State::get(cx).look(&v.id), t.dark, time, level)))
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_sm()
                    .font_weight(if chosen { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .line_height(px(18.))
                    .line_clamp(2)
                    .child(name.clone()),
            )
            .child(div().w_full().text_center().text_xs().text_color(t.ink2).truncate().child(if note.is_empty() {
                language
            } else {
                "Approximate".into()
            }))
            .when(chosen, |d| {
                d.child(div().absolute().top(px(8.)).left(px(8.)).child(icon(I::Check).text_color(t.accent)))
            })
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(4.))
                    .when(!speaking, |d| d.invisible().group_hover(group, |s| s.visible()))
                    .child(
                        ui::icon_button(
                            SharedString::from(format!("preview-{sample}")),
                            if speaking { I::Close } else { I::Play },
                            format!("{} {name}", if speaking { "Stop" } else { "Preview" }),
                        )
                        .small()
                        // The arrow keys and the big Preview button cover this.
                        .tab_stop(false)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.preview(sample.clone(), cx);
                        })),
                    ),
            )
            .into_any_element()
    }

    fn row(&self, row: usize, cx: &mut Context<Self>) -> AnyElement {
        let start = row * self.columns;
        div()
            .h(px(CARD))
            .flex()
            .gap_2()
            .px(px(PADDING - 6.))
            .children((start..start + self.columns).map(|i| {
                if i < self.shown.len() {
                    self.card(i, cx)
                } else {
                    // As wide as a card, so the last row lines up.
                    div().flex_1().min_w_0().px_1().border_2().border_color(gpui::transparent_black()).into_any_element()
                }
            }))
            .into_any_element()
    }

    fn item(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let item = match index {
            0 => self.hero(cx),
            1 => self.controls(cx),
            _ if self.shown.is_empty() => self.nothing(cx),
            _ => self.row(index - LEAD, cx),
        };
        div().w_full().child(item).into_any_element()
    }

    /// In place of the voices when there are none to show.
    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        if self.pool(cx).is_empty() {
            return div().into_any_element();
        }
        div()
            .py_8()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .text_sm()
            .text_color(t.ink2)
            .child("No voice matches these filters.")
            .child(ui::button("clear-filters", "Show all").small().on_click(cx.listener(|this, _, window, cx| {
                this.show_all(window, cx);
            })))
            .into_any_element()
    }
}

/// A sample is playing, as opposed to a reading.
fn preview_active(s: &State) -> bool {
    s.active() && s.snapshot.source.as_ref().and_then(|s| s.display_name.as_deref()) == Some("Voice preview")
}

impl Render for Voices {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.motion.step(window, cx);
        // Cards share a row's width, so this only has to be about right.
        let page = f32::from(window.viewport_size().width);
        let width = page - if page < 900.0 { 64.0 } else { 216.0 } - 60.0;
        self.columns = ((width / 142.0) as usize).max(2);
        let rows = self.shown.len().div_ceil(self.columns).max(1);
        let old = self.list.item_count();
        if old != LEAD + rows {
            self.list.splice(LEAD..old, rows);
        }
        let s = State::get(cx);
        let about = match s.voices.len() {
            0 => "Every voice runs on this computer".into(),
            n => format!("{}, all on this computer", format::plural(n, "voice", "voices")),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(ui::header("Voices", about, div(), cx))
            .children(ui::notice(cx).map(|notice| div().px(px(PADDING)).pb_2().child(notice)))
            .child(
                div()
                    .id("voices-body")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .on_key_down(cx.listener(|this, event, window, cx| {
                        if this.focus.is_focused(window) {
                            this.key(event, window, cx);
                        }
                    }))
                    .child(list(self.list.clone(), cx.processor(|this, i, _, cx| this.item(i, cx))).size_full())
                    .vertical_scrollbar(&self.list),
            )
    }
}
