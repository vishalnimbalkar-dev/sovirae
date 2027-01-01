//! A slider tied to one saved number.

use gpui::prelude::*;
use gpui::{div, px, App, Context, Entity, SharedString, Subscription, Window};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};

use crate::state::State;
use crate::theme::Theme;

pub struct Saved {
    slider: Entity<SliderState>,
    label: &'static str,
    show: fn(f32) -> String,
    read: fn(&State) -> f32,
    _subscriptions: [Subscription; 2],
}

impl Saved {
    /// `write` is called while dragging, so the change is heard or seen at once.
    #[allow(clippy::too_many_arguments)]
    pub fn new<T: 'static>(
        label: &'static str,
        (min, max, step): (f32, f32, f32),
        read: fn(&State) -> f32,
        write: fn(&mut State, f32, &mut Context<State>),
        show: fn(f32) -> String,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Self {
        let now = read(State::get(cx));
        let slider = cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(now));
        let state = State::entity(cx);
        let changed = cx.subscribe(&slider, move |_, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(SliderValue::Single(v)) = event {
                let v = *v;
                State::act(cx, |s, cx| write(s, v, cx));
            }
        });
        // Follows changes made elsewhere: a shortcut, the player, the tray.
        let follow = slider.clone();
        let saved = cx.observe_in(&state, window, move |_, state, window, cx| {
            let v = read(state.read(cx));
            follow.update(cx, |s, cx| {
                if (s.value().start() - v).abs() > step / 2.0 {
                    s.set_value(v, window, cx);
                }
            });
        });
        Self { slider, label, show, read, _subscriptions: [changed, saved] }
    }

    pub fn element(&self, width: f32, cx: &App) -> gpui::Div {
        let t = Theme::get(cx);
        let value: SharedString = (self.show)((self.read)(State::get(cx))).into();
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().w(px(width)).child(Slider::new(&self.slider).accessibility_label(self.label)))
            .child(div().min_w(px(40.)).text_right().text_sm().text_color(t.ink2).child(value))
    }
}
