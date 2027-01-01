use gpui::App;
use serde_json::json;
use speakit_app::{Processor, ResourceProfile, Settings};

use super::{Group, Item};
use crate::state::State;
use crate::ui;

pub const PROFILES: [(ResourceProfile, &str); 3] =
    [(ResourceProfile::Eco, "Eco"), (ResourceProfile::Balanced, "Balanced"), (ResourceProfile::Performance, "Performance")];

/// What a profile does, in its own numbers.
pub fn about(profile: ResourceProfile) -> String {
    format!(
        "Prepares {} seconds ahead with up to {} MB of audio. A downloaded voice leaves memory after {} idle minutes.",
        profile.lookahead_ms() / 1000,
        profile.pcm_budget_bytes() >> 20,
        profile.model_idle_secs() / 60,
    )
}

/// Why the GPU switch is as it is on this computer.
pub fn gpu_hint(s: &State) -> String {
    let settings: &Settings = &s.settings;
    match &s.processor {
        None => "Checking this computer…".into(),
        Some(p) if !p.gpu_available => {
            if cfg!(target_os = "linux") {
                "Not available on Linux yet. Voices run on the CPU.".into()
            } else {
                "Not available on this computer. Voices run on the CPU.".into()
            }
        }
        Some(p) if settings.processor == Processor::Gpu && p.fallback.is_some() => {
            format!("The GPU could not run downloaded voices, so they use the CPU. {}", p.fallback.as_deref().unwrap_or(""))
        }
        Some(_) if cfg!(windows) => "Downloaded voices read faster on an NVIDIA GPU and leave the CPU free.".into(),
        Some(_) => "Downloaded voices read faster and leave the CPU free.".into(),
    }
}

pub fn groups(cx: &App) -> Vec<Group> {
    let s = State::get(cx);
    let profile = s.settings.resource_profile;
    let gpu = s.processor.as_ref().is_some_and(|p| p.gpu_available);
    vec![Group::new(vec![
        Item::row("Resource use", about(profile), ui::segmented(
            "profile", "Resource use", &PROFILES, profile,
            |v, _, cx| State::act(cx, |s, cx| s.set(json!({ "resourceProfile": v }), cx)),
            cx,
        ), cx).also("performance eco balanced battery memory"),
        Item::row("Use the GPU", gpu_hint(s), ui::switch(
            "gpu", "Use the GPU", s.settings.processor == Processor::Gpu, gpu,
            |on, _, cx| State::act(cx, |s, cx| s.set(json!({ "processor": if on { "gpu" } else { "cpu" } }), cx)),
        ), cx).also("graphics card nvidia cuda processor cpu"),
        Item::row("Right now", s.runs_on(), ui::badge(
            s.settings.voice.as_deref().map_or("System voice".into(), |_| s.voice_name()), ui::Tone::Accent, cx,
        ), cx),
    ])]
}
