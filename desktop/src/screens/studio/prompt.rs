//! The prompt that asks ChatGPT or Claude to prepare a script for a voice.

use speakit_app::Feature;

/// Asks for only the markers this voice honours.
pub fn build(features: &[Feature], voice: &str, script: &str) -> String {
    let is_pause = |f: &Feature| f.id.starts_with("pause");
    let markers: Vec<String> = features
        .iter()
        .filter(|f| f.source == "model" || is_pause(f) || f.approximate)
        .map(|f| {
            let about = if f.approximate {
                let how = f.description.strip_prefix("Approximate: ").unwrap_or(&f.description);
                format!("{} (approximate: {})", f.label.to_lowercase(), how.strip_suffix('.').unwrap_or(how))
            } else {
                f.description.clone()
            };
            format!("- {} — {about}", f.example)
        })
        .collect();
    let cues: Vec<String> = features
        .iter()
        .filter(|f| f.source == "app" && !is_pause(f) && !f.approximate)
        .map(|f| format!("- {}: {} ({})", f.label, f.description, f.example))
        .collect();
    let markers = if markers.is_empty() { "- (none)".to_string() } else { markers.join("\n") };
    let script = script.trim();
    [
        format!("You are preparing a script to be read aloud by a text-to-speech voice ({voice}).").as_str(),
        "Rewrite the script below for spoken delivery: keep every fact and the author's meaning, make sentences easy to say aloud, spell out abbreviations and awkward numbers, and split long passages into short paragraphs separated by one blank line.",
        "",
        "You may insert ONLY these markers, written exactly as shown:",
        &markers,
        "",
        "The voice also responds to punctuation:",
        &cues.join("\n"),
        "",
        "Use expression markers sparingly, only where a listener would expect them. Do not add any other bracketed tags, stage directions, sound effects, or emojis. Do not add a title or commentary. Output only the finished script.",
        "",
        "SCRIPT:",
        if script.is_empty() { "(paste your script here)" } else { script },
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feature(id: &str, label: &str, description: &str, example: &str, source: &'static str, approximate: bool) -> Feature {
        Feature { id: id.into(), label: label.into(), description: description.into(), example: example.into(), source, approximate }
    }

    #[test]
    fn the_prompt_lists_only_what_the_voice_can_do() {
        let features = [
            feature("pause", "Short pause", "A beat of silence, about half a second.", "[pause]", "app", false),
            feature("question", "Question", "A question mark lifts the end of the sentence.", "Really?", "app", false),
            feature("laugh", "Laugh", "Approximate: the voice says “Ha ha ha!”.", "[laugh]", "app", true),
            feature("whisper", "Whisper", "Speaks softly.", "[whisper]", "model", false),
        ];
        let p = build(&features, "Heart", "  Hello.\n");
        assert!(p.starts_with("You are preparing a script to be read aloud by a text-to-speech voice (Heart).\nRewrite"));
        assert!(p.contains(
            "exactly as shown:\n- [pause] — A beat of silence, about half a second.\n- [laugh] — laugh (approximate: the voice says “Ha ha ha!”)\n- [whisper] — Speaks softly.\n\nThe voice also responds to punctuation:\n- Question: A question mark lifts the end of the sentence. (Really?)\n\nUse expression"
        ));
        assert!(p.ends_with("\n\nSCRIPT:\nHello."));
    }

    #[test]
    fn an_empty_script_leaves_a_place_for_it() {
        let p = build(&[], "Heart", " ");
        assert!(p.contains("- (none)") && p.ends_with("SCRIPT:\n(paste your script here)"));
    }
}
