//! The main window: sidebar, the current screen, and the player bar.

use gpui::prelude::*;
use gpui::{
    actions, div, px, AnyElement, App, Context, Entity, FocusHandle, FontWeight, KeyBinding, MouseButton, Role,
    SharedString, Subscription, Window, WindowControlArea,
};
use gpui_kit::component::Sizable as _;

use crate::app;
use crate::icons::{icon, I};
use crate::measure::Measure;
use crate::player::bar::PlayerBar;
use crate::screens::listen::Listen;
use crate::screens::read::Read;
use crate::screens::settings::Settings;
use crate::screens::studio::Studio;
use crate::screens::voices::Voices;
use crate::state::{Screen, State};
use crate::theme::Theme;
use crate::ui;

actions!(sovirae, [GoRead, GoVoices, GoStudio, GoSettings, NewProject, PlayPause, SkipBack, SkipForward, CloseWindow, ToggleListening, Quit]);

const SIDEBAR: f32 = 216.0;
/// Below this width the sidebar shows icons only.
const NARROW: f32 = 900.0;

pub fn bind_keys(cx: &mut App) {
    // `secondary` is Command on the Mac and Control elsewhere.
    let keys: [(&str, Box<dyn gpui::Action>); 9] = [
        ("secondary-1", Box::new(GoRead)),
        ("secondary-2", Box::new(GoVoices)),
        ("secondary-3", Box::new(GoStudio)),
        ("secondary-,", Box::new(GoSettings)),
        ("secondary-n", Box::new(NewProject)),
        ("secondary-p", Box::new(PlayPause)),
        ("secondary-shift-f", Box::new(ToggleListening)),
        ("secondary-w", Box::new(CloseWindow)),
        ("secondary-q", Box::new(Quit)),
    ];
    let bindings: Vec<_> =
        keys.into_iter().filter_map(|(key, action)| KeyBinding::load(key, action, None, false, None, cx).ok()).collect();
    cx.bind_keys(bindings);
    cx.on_action(|_: &Quit, cx| cx.quit());
}

pub struct MainWindow {
    state: Entity<State>,
    read: Entity<Read>,
    voices: Entity<Voices>,
    studio: Entity<Studio>,
    settings: Entity<Settings>,
    bar: Entity<PlayerBar>,
    listen: Entity<Listen>,
    focus: FocusHandle,
    shown: Screen,
    measure: Option<Measure>,
    _subscriptions: Vec<Subscription>,
}

impl MainWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = State::entity(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        window.on_window_should_close(cx, |_, cx| {
            app::main_closed(cx);
            true
        });
        let subscriptions = vec![
            cx.observe_in(&state, window, |this, state, window, cx| {
                if state.read(cx).screen != this.shown {
                    this.shown = state.read(cx).screen.clone();
                    // What had the focus left with its screen; without this
                    // the window's shortcuts would stop working.
                    this.focus.focus(window, cx);
                }
                cx.notify();
            }),
            cx.observe_window_activation(window, |_, window, cx| app::set_main_focused(window.is_window_active(), cx)),
            cx.observe_window_appearance(window, |_, _, cx| {
                cx.defer(|cx| {
                    let s = State::get(cx);
                    let (theme, voice) = (s.settings.theme.clone(), s.settings.voice.clone());
                    crate::theme::apply(&theme, voice.as_deref(), cx);
                });
            }),
        ];
        Self {
            read: cx.new(|cx| Read::new(window, cx)),
            voices: cx.new(|cx| Voices::new(window, cx)),
            studio: cx.new(|cx| Studio::new(window, cx)),
            settings: cx.new(|cx| Settings::new(window, cx)),
            bar: cx.new(|cx| PlayerBar::new(window, cx)),
            shown: state.read(cx).screen.clone(),
            listen: cx.new(|cx| Listen::new(window, cx)),
            state,
            focus,
            measure: Measure::from_env(),
            _subscriptions: subscriptions,
        }
    }

    fn go(screen: Screen, cx: &mut App) {
        State::act(cx, |s, cx| {
            s.screen = screen;
            cx.notify();
        });
    }

    fn new_project(cx: &mut App) {
        State::act(cx, |s, cx| {
            let name = "Untitled project";
            s.work(cx, move |core| core.studio_create(name), |s, made, cx| match made {
                Ok(project) => {
                    s.screen = Screen::Studio(Some(project.id.clone()));
                    s.open.insert(project.id.clone(), project);
                    s.load_projects(cx);
                }
                Err(e) => s.complain(e),
            });
        });
    }

    fn nav(&self, i: I, label: SharedString, target: Screen, narrow: bool, cx: &App) -> AnyElement {
        let t = Theme::get(cx);
        let on = self.state.read(cx).screen == target;
        div()
            .id(SharedString::from(format!("nav-{target:?}")))
            .role(Role::Tab)
            .aria_label(label.clone())
            .aria_selected(on)
            .tab_index(0)
            .flex()
            .items_center()
            .gap_2p5()
            .h(px(34.))
            .px_2p5()
            .when(narrow, |d| d.justify_center().px_0())
            .rounded(px(9.))
            .text_sm()
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(t.accent))
            .cursor_pointer()
            .when(on, |d| d.bg(t.fill2).font_weight(FontWeight::MEDIUM))
            .when(!on, |d| d.hover(|s| s.bg(t.fill)))
            .child(icon(i).size(px(18.)).text_color(t.accent))
            .when(!narrow, |d| d.child(div().flex_1().min_w_0().truncate().child(label.clone())))
            .when(narrow, |d| d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(w, cx)))
            .on_click(move |_, _, cx| Self::go(target.clone(), cx))
            .into_any_element()
    }

    fn sidebar(&self, narrow: bool, window: &Window, cx: &App) -> AnyElement {
        let t = Theme::get(cx);
        let s = self.state.read(cx);
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        let width = if narrow { 64.0 } else { SIDEBAR };
        div()
            .id("sidebar")
            .role(Role::TabList)
            .aria_label("Sections")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .bg(t.sidebar)
            .rounded_tl(radii.top_left)
            .rounded_bl(radii.bottom_left)
            .border_r_1()
            .border_color(t.line)
            .child(
                // Room for the Mac's window buttons; drags the window everywhere.
                div()
                    .h(px(ui::HEADER))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_4()
                    .when(narrow, |d| d.justify_center().px_0())
                    .gap_2()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .when(!cfg!(target_os = "macos"), |d| {
                        d.child(icon(I::Mark).size(px(20.)).text_color(t.accent)).when(!narrow, |d| {
                            d.child(div().font_weight(FontWeight::SEMIBOLD).text_sm().child("Sovirae"))
                        })
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .px_2()
                    .child(self.nav(I::Read, "Read".into(), Screen::Read, narrow, cx))
                    .child(self.nav(I::Voice, "Voices".into(), Screen::Voices, narrow, cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mt_4()
                    .pl_4()
                    .pr_2()
                    .when(narrow, |d| d.justify_center().px_0())
                    .when(!narrow, |d| {
                        d.child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(t.ink2).child("Studio"))
                    })
                    .child(ui::icon_button("new-project", I::Plus, "New Studio project").small().on_click(|_, _, cx| Self::new_project(cx))),
            )
            .child(
                div()
                    .id("projects")
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .children(s.projects.iter().map(|p| {
                        self.nav(I::Doc, p.name.clone().into(), Screen::Studio(Some(p.id.clone())), narrow, cx)
                    }))
                    .when(s.projects.is_empty() && !narrow, |d| {
                        d.child(div().px_2().text_xs().text_color(t.ink2).child("Turn a script into an audio file."))
                    }),
            )
            .child(
                div().px_2().py_2().border_t_1().border_color(t.line).child(self.nav(
                    I::Settings,
                    "Settings".into(),
                    Screen::Settings,
                    narrow,
                    cx,
                )),
            )
            .into_any_element()
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        if let Some(line) = self.measure.as_mut().and_then(Measure::frame) {
            println!("main window: {line}");
            cx.quit();
        }
        let narrow = window.viewport_size().width < px(NARROW);
        let screen: AnyElement = match &self.state.read(cx).screen {
            Screen::Read => self.read.clone().into_any_element(),
            Screen::Voices => self.voices.clone().into_any_element(),
            Screen::Studio(_) => self.studio.clone().into_any_element(),
            Screen::Settings => self.settings.clone().into_any_element(),
        };
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        div()
            .size_full()
            .relative()
            .flex()
            .track_focus(&self.focus)
            .font_family(t.font.clone())
            .text_color(t.ink)
            .on_action(|_: &GoRead, _, cx| Self::go(Screen::Read, cx))
            .on_action(|_: &GoVoices, _, cx| Self::go(Screen::Voices, cx))
            .on_action(|_: &GoStudio, _, cx| {
                let first = State::get(cx).projects.first().map(|p| p.id.clone());
                Self::go(Screen::Studio(first), cx);
            })
            .on_action(|_: &GoSettings, _, cx| Self::go(Screen::Settings, cx))
            .on_action(|_: &NewProject, _, cx| Self::new_project(cx))
            .on_action(|_: &PlayPause, _, cx| State::act(cx, |s, cx| if s.active() { s.toggle(cx) }))
            .on_action(|_: &ToggleListening, _, cx| State::act(cx, |s, cx| s.listen(!s.listening, cx)))
            .on_action(|_: &CloseWindow, window, cx| {
                app::main_closed(cx);
                window.remove_window();
            })
            .child(self.sidebar(narrow, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(t.content)
                    .rounded_tr(radii.top_right)
                    .rounded_br(radii.bottom_right)
                    .child(div().flex_1().min_h_0().child(screen))
                    .child(self.bar.clone()),
            )
            .child(self.listen.clone())
    }
}
