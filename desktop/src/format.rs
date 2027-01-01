//! Numbers, names, and times as people read them.

/// Longest text read in one go, in UTF-16 units (spec §4.1).
pub const MAX_TEXT_UTF16: usize = 200_000;

pub fn time(ms: u64) -> String {
    let total = (ms + 500) / 1000;
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn word_count(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

/// Approximate listening time, spec §10.4: words / (180 × rate) minutes.
pub fn listening_time(words: usize, rate: f32) -> String {
    let minutes = words as f32 / (180.0 * if rate > 0.0 { rate } else { 1.0 });
    if minutes < 1.0 {
        "under a minute".into()
    } else if minutes < 60.0 {
        format!("about {} min", minutes.round())
    } else {
        format!("about {} h {} min", (minutes / 60.0).floor(), (minutes % 60.0).round())
    }
}

pub fn rate(rate: f32) -> String {
    format!("{rate:.1}×")
}

pub fn percent(v: f32) -> String {
    format!("{}%", (v * 100.0).round())
}

pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", count(n), if n == 1 { one } else { many })
}

pub fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / 1e6).round())
}

pub fn speed(bytes_per_second: f64) -> String {
    if bytes_per_second >= 1e6 {
        format!("{:.1} MB/s", bytes_per_second / 1e6)
    } else {
        format!("{} KB/s", (bytes_per_second / 1e3).round().max(1.0))
    }
}

pub fn time_left(seconds: u64) -> String {
    if seconds < 60 {
        format!("about {} s left", (seconds.div_ceil(5) * 5).max(5))
    } else if seconds < 3600 {
        format!("about {} min left", (seconds + 30) / 60)
    } else {
        format!("about {} h {} min left", seconds / 3600, seconds % 3600 / 60)
    }
}

/// A voice's own name, without macOS's "(English (US))".
pub fn voice_name(name: &str) -> &str {
    name.strip_suffix(" (English (US))").or_else(|| name.strip_suffix(" (English (UK))")).unwrap_or(name)
}

/// A language tag in English: "en-GB" is "English (UK)". Unknown tags are
/// grouped as "Other".
pub fn language(tag: &str) -> String {
    let mut parts = tag.split(['-', '_']);
    let name = match parts.next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "af" => "Afrikaans", "sq" => "Albanian", "am" => "Amharic", "ar" => "Arabic", "hy" => "Armenian",
        "as" => "Assamese", "az" => "Azerbaijani", "ba" => "Bashkir", "eu" => "Basque", "be" => "Belarusian",
        "bn" => "Bangla", "bs" => "Bosnian", "bg" => "Bulgarian", "my" => "Burmese", "yue" => "Cantonese",
        "ca" => "Catalan", "zh" | "cmn" => "Chinese", "hr" => "Croatian", "cs" => "Czech", "da" => "Danish",
        "nl" => "Dutch", "en" => "English", "eo" => "Esperanto", "et" => "Estonian", "fil" | "tl" => "Filipino",
        "fi" => "Finnish", "fr" => "French", "gl" => "Galician", "ka" => "Georgian", "de" => "German",
        "el" => "Greek", "gu" => "Gujarati", "haw" => "Hawaiian", "he" | "iw" => "Hebrew", "hi" => "Hindi",
        "hu" => "Hungarian", "is" => "Icelandic", "id" => "Indonesian", "ga" => "Irish", "it" => "Italian",
        "ja" => "Japanese", "kn" => "Kannada", "kk" => "Kazakh", "km" => "Khmer", "ko" => "Korean",
        "ku" => "Kurdish", "ky" => "Kyrgyz", "la" => "Latin", "lv" => "Latvian", "lt" => "Lithuanian",
        "lb" => "Luxembourgish", "mk" => "Macedonian", "ms" => "Malay", "ml" => "Malayalam", "mt" => "Maltese",
        "mi" => "Māori", "mr" => "Marathi", "mn" => "Mongolian", "ne" => "Nepali", "nb" | "no" | "nn" => "Norwegian",
        "or" => "Odia", "om" => "Oromo", "ps" => "Pashto", "fa" => "Persian", "pl" => "Polish", "pt" => "Portuguese",
        "pa" => "Punjabi", "qu" => "Quechua", "ro" => "Romanian", "ru" => "Russian", "gd" => "Scottish Gaelic",
        "sr" => "Serbian", "sd" => "Sindhi", "si" => "Sinhala", "sk" => "Slovak", "sl" => "Slovenian",
        "es" => "Spanish", "sw" => "Swahili", "sv" => "Swedish", "ta" => "Tamil", "tt" => "Tatar", "te" => "Telugu",
        "th" => "Thai", "tr" => "Turkish", "tk" => "Turkmen", "uk" => "Ukrainian", "ur" => "Urdu", "ug" => "Uyghur",
        "uz" => "Uzbek", "vi" => "Vietnamese", "cy" => "Welsh",
        _ => return "Other".into(),
    };
    let region = parts.find(|p| p.len() == 2 || p.len() == 3).map(str::to_ascii_uppercase);
    let region = match region.as_deref() {
        Some("US") => "US", Some("GB") => "UK", Some("AU") => "Australia", Some("CA") => "Canada",
        Some("IN") => "India", Some("IE") => "Ireland", Some("ZA") => "South Africa", Some("ES") => "Spain",
        Some("MX") => "Mexico", Some("419") => "Latin America", Some("FR") => "France", Some("BE") => "Belgium",
        Some("CH") => "Switzerland", Some("BR") => "Brazil", Some("PT") => "Portugal", Some("CN") => "China",
        Some("TW") => "Taiwan", Some("HK") => "Hong Kong",
        _ => return name.into(),
    };
    format!("{name} ({region})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_amounts() {
        assert_eq!(time(0), "0:00");
        assert_eq!(time(61_400), "1:01");
        assert_eq!(time(3_725_000), "1:02:05");
        assert_eq!(count(1234567), "1,234,567");
        assert_eq!(plural(1, "word", "words"), "1 word");
        assert_eq!(speed(12_400_000.0), "12.4 MB/s");
        assert_eq!(time_left(3), "about 5 s left");
        assert_eq!(listening_time(119, 1.2), "under a minute");
        assert_eq!(listening_time(1800, 1.0), "about 10 min");
        assert_eq!(word_count("Hello, — world 42"), 3);
    }

    #[test]
    fn languages() {
        assert_eq!(language("en-US"), "English (US)");
        assert_eq!(language("en-gb"), "English (UK)");
        assert_eq!(language("pt-BR"), "Portuguese (Brazil)");
        assert_eq!(language("zh-Hans-CN"), "Chinese (China)");
        assert_eq!(language("de"), "German");
        assert_eq!(language("xx-unknown"), "Other");
        assert_eq!(voice_name("Eddy (English (UK))"), "Eddy");
    }
}
