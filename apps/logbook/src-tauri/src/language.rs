//! The interface's language, the system's: Italian when the system's first
//! language is Italian, English otherwise. Only the interface (the pages,
//! the call's notifications) follows it; transcripts, reports, speaker
//! labels ("Speaker 2") and errors stay as they are (docs/app.md,
//! "Language").

use std::sync::OnceLock;

/// The languages the interface speaks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Italian,
}

/// The system's language, read once: a change in the system's settings
/// shows at the app's next start, as in other apps.
pub fn system() -> Language {
    static LANGUAGE: OnceLock<Language> = OnceLock::new();
    *LANGUAGE.get_or_init(|| of(sys_locale::get_locale().as_deref().unwrap_or("en")))
}

/// "it", "it-IT", "it_CH" are Italian; anything else is English.
fn of(locale: &str) -> Language {
    let primary = locale.split(['-', '_']).next().unwrap_or("");
    if primary.eq_ignore_ascii_case("it") {
        Language::Italian
    } else {
        Language::English
    }
}

impl Language {
    /// The code the pages take (src/lib/i18n.ts).
    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Italian => "it",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn italian_in_any_region_and_english_otherwise() {
        assert!(of("it-IT") == Language::Italian);
        assert!(of("it_CH") == Language::Italian);
        assert!(of("it") == Language::Italian);
        assert!(of("en-US") == Language::English);
        assert!(of("de-DE") == Language::English);
        assert!(of("") == Language::English);
    }
}
