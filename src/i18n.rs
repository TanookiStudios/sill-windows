//! The words Sill shows, in the person's language: Windows' own display language, unless they
//! picked one in Sill's settings. Each text is looked up by its English wording; a text with no
//! translation shows in English, so nothing is ever blank.

use std::collections::HashMap;
use std::sync::OnceLock;

/// The languages Sill speaks: (code, name in that language).
pub const LANGUAGES: &[(&str, &str)] = &[("en", "English"), ("es", "Español"), ("de", "Deutsch")];

static TABLES: OnceLock<HashMap<&'static str, HashMap<&'static str, &'static str>>> = OnceLock::new();

fn tables() -> &'static HashMap<&'static str, HashMap<&'static str, &'static str>> {
    TABLES.get_or_init(|| {
        let mut t = HashMap::new();
        for (code, text) in [("es", include_str!("../i18n/es.txt")), ("de", include_str!("../i18n/de.txt"))] {
            t.insert(code, parse(text));
        }
        t
    })
}

/// "English = Translation" lines; blank lines and lines starting with # are skipped.
pub fn parse(text: &'static str) -> HashMap<&'static str, &'static str> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once(" = ").map(|(a, b)| (a.trim(), b.trim())))
        .collect()
}

/// Windows' display language, as a two-letter code.
fn windows_language() -> String {
    #[cfg(windows)]
    unsafe {
        let mut buf = [0u16; 85];
        let n = windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf);
        if n > 1 {
            return String::from_utf16_lossy(&buf[..n as usize - 1]).split('-').next().unwrap_or("en").to_lowercase();
        }
    }
    std::env::var("LANG").ok().and_then(|l| l.get(..2).map(str::to_lowercase)).unwrap_or_else(|| "en".into())
}

/// The language in use: the person's pick, else Windows', else English.
pub fn language() -> String {
    let pick = crate::prefs::get().language;
    let code = if pick == "auto" || pick.is_empty() { windows_language() } else { pick };
    if LANGUAGES.iter().any(|(c, _)| *c == code) { code } else { "en".into() }
}

/// `english` in the language in use.
pub fn t(english: &str) -> String {
    tables().get(language().as_str()).and_then(|m| m.get(english)).map(|s| s.to_string()).unwrap_or_else(|| english.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_read_and_fall_back() {
        let m = parse("# comment\nUpdate now = Actualizar ahora\n\nbroken line\n");
        assert_eq!(m.get("Update now"), Some(&"Actualizar ahora"));
        assert_eq!(m.len(), 1);
        assert!(tables().contains_key("es") && tables().contains_key("de"));
    }

    #[test]
    fn translations_keep_their_blanks() {
        let blanks = |s: &str| {
            let mut v: Vec<String> = s.split('{').skip(1).filter_map(|p| p.split_once('}').map(|(a, _)| a.to_string())).collect();
            v.sort();
            v
        };
        for (lang, table) in tables() {
            assert!(table.len() > 100, "{lang}: {} texts", table.len());
            for (en, tr) in table {
                assert_eq!(blanks(en), blanks(tr), "{lang}: {en:?} became {tr:?}");
            }
        }
    }
}
