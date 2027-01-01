//! Which voices to show, and which one to start with.

use speakit_app::VoiceInfo;

use crate::format;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gender {
    Female,
    Male,
    /// Not stated by the voice's maker; shown as its own group, never dropped.
    Other,
}

impl Gender {
    pub const ALL: [Gender; 3] = [Gender::Female, Gender::Male, Gender::Other];

    pub fn of(voice: &VoiceInfo) -> Self {
        match voice.gender.as_deref() {
            Some("female") => Gender::Female,
            Some("male") => Gender::Male,
            _ => Gender::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Gender::Female => "Female",
            Gender::Male => "Male",
            Gender::Other => "Other",
        }
    }
}

/// `None` and an empty query let every voice through.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub language: Option<String>,
    pub gender: Option<Gender>,
    pub query: String,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.language.is_none() && self.gender.is_none() && self.query.trim().is_empty()
    }

    fn language_matches(&self, voice: &VoiceInfo) -> bool {
        self.language.as_ref().is_none_or(|l| format::language(&voice.language) == *l)
    }

    pub fn matches(&self, voice: &VoiceInfo) -> bool {
        self.language_matches(voice)
            && self.gender.is_none_or(|g| Gender::of(voice) == g)
            && found(voice, &self.query)
    }

    /// How many voices each gender would leave, given the other filters.
    pub fn gender_counts(&self, pool: &[VoiceInfo]) -> [(Gender, usize); 3] {
        let rest = Filter { gender: None, ..self.clone() };
        Gender::ALL.map(|g| (g, pool.iter().filter(|v| rest.matches(v) && Gender::of(v) == g).count()))
    }
}

/// Every word of the query appears in the voice's name or language.
pub fn found(voice: &VoiceInfo, query: &str) -> bool {
    let text = format!("{} {}", voice.name, format::language(&voice.language)).to_lowercase();
    query.to_lowercase().split_whitespace().all(|word| text.contains(word))
}

/// The languages of these voices with their counts, by name, "Other" last.
pub fn languages(pool: &[VoiceInfo]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for voice in pool {
        let name = format::language(&voice.language);
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, count)) => *count += 1,
            None => out.push((name, 1)),
        }
    }
    out.sort_by(|(a, _), (b, _)| (a == "Other").cmp(&(b == "Other")).then_with(|| a.cmp(b)));
    out
}

/// Puts voices of one language next to each other. The engine's order, which
/// starts with the recommended ones, decides everything else.
pub fn by_language(voices: impl IntoIterator<Item = VoiceInfo>) -> Vec<VoiceInfo> {
    let mut groups: Vec<(String, Vec<VoiceInfo>)> = Vec::new();
    for voice in voices {
        let name = format::language(&voice.language);
        match groups.iter_mut().find(|(n, _)| *n == name) {
            Some((_, group)) => group.push(voice),
            None => groups.push((name, vec![voice])),
        }
    }
    groups.into_iter().flat_map(|(_, group)| group).collect()
}

/// The voice to begin with in `pool`, keeping the language and gender when
/// the pool has them.
pub fn pick<'a>(pool: &'a [VoiceInfo], language: Option<&str>, gender: Option<Gender>) -> Option<&'a VoiceInfo> {
    let keep = |from: Vec<&'a VoiceInfo>, test: &dyn Fn(&VoiceInfo) -> bool| {
        let kept: Vec<_> = from.iter().copied().filter(|v| test(v)).collect();
        if kept.is_empty() { from } else { kept }
    };
    let mut from: Vec<_> = pool.iter().collect();
    if let Some(language) = language {
        from = keep(from, &|v| format::language(&v.language) == language);
    }
    if let Some(gender) = gender {
        from = keep(from, &|v| Gender::of(v) == gender);
    }
    from.iter().copied().find(|v| v.recommended).or(from.first().copied())
}

#[cfg(test)]
pub fn voice(id: &str, name: &str, language: &str, gender: Option<&str>, model: &str) -> VoiceInfo {
    VoiceInfo {
        id: id.into(),
        name: name.into(),
        language: language.into(),
        gender: gender.map(Into::into),
        model: model.into(),
        engine: model.into(),
        recommended: false,
        approximate_pronunciation: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool() -> Vec<VoiceInfo> {
        vec![
            voice("k:heart", "Heart", "en-US", Some("female"), "k"),
            voice("k:dora", "Dora", "es-ES", Some("female"), "k"),
            voice("k:adam", "Adam", "en-US", Some("male"), "k"),
            voice("k:emma", "Emma", "en-GB", Some("female"), "k"),
            voice("k:owl", "Old Owl", "xx", None, "k"),
        ]
    }

    fn ids(voices: &[VoiceInfo]) -> Vec<&str> {
        voices.iter().map(|v| v.id.as_str()).collect()
    }

    #[test]
    fn filters_combine_and_count() {
        let pool = pool();
        let mut f = Filter { language: Some("English (US)".into()), ..Default::default() };
        assert_eq!(pool.iter().filter(|v| f.matches(v)).count(), 2);
        assert_eq!(f.gender_counts(&pool), [(Gender::Female, 1), (Gender::Male, 1), (Gender::Other, 0)]);
        f.gender = Some(Gender::Male);
        assert_eq!(pool.iter().filter(|v| f.matches(v)).map(|v| v.id.as_str()).collect::<Vec<_>>(), ["k:adam"]);
        assert!(!f.is_empty() && Filter::default().is_empty());
    }

    #[test]
    fn voices_without_a_gender_stay_visible() {
        let pool = pool();
        assert!(Filter::default().matches(&pool[4]));
        assert!(Filter { gender: Some(Gender::Other), ..Default::default() }.matches(&pool[4]));
        let total: usize = Filter::default().gender_counts(&pool).iter().map(|(_, n)| n).sum();
        assert_eq!(total, pool.len());
    }

    #[test]
    fn search_looks_at_names_and_languages() {
        let pool = pool();
        assert!(found(&pool[4], "owl old"));
        assert!(found(&pool[1], "SPAN"));
        assert!(found(&pool[0], "heart us"));
        assert!(!found(&pool[0], "heart uk"));
    }

    #[test]
    fn languages_are_sorted_and_grouped() {
        let pool = pool();
        let names: Vec<_> = languages(&pool).into_iter().map(|(n, c)| format!("{n} {c}")).collect();
        assert_eq!(names, ["English (UK) 1", "English (US) 2", "Spanish (Spain) 1", "Other 1"]);
        assert_eq!(ids(&by_language(pool)), ["k:heart", "k:adam", "k:dora", "k:emma", "k:owl"]);
    }

    #[test]
    fn the_first_voice_keeps_language_and_gender_when_it_can() {
        let mut pool = pool();
        assert_eq!(pick(&pool, Some("English (US)"), Some(Gender::Male)).unwrap().id, "k:adam");
        assert_eq!(pick(&pool, Some("Spanish (Spain)"), Some(Gender::Male)).unwrap().id, "k:dora");
        assert_eq!(pick(&pool, Some("Klingon"), None).unwrap().id, "k:heart");
        pool[2].recommended = true;
        assert_eq!(pick(&pool, None, None).unwrap().id, "k:adam");
        assert!(pick(&[], None, None).is_none());
    }
}
