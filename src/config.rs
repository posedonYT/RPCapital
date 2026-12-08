//! User settings in `config.json`: hotkeys and appearance.
//! Invalid values fall back to defaults with a warning instead of refusing to start.

use global_hotkey::hotkey::{Code, HotKey};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::str::FromStr;

pub const ACCENTS: [&str; 5] = ["#ff8b38", "#4fb3ff", "#a2d7a8", "#d08cff", "#ffd24a"];
pub const MIN_OPACITY: f32 = 0.65;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Global hotkey for the quick entry panel, e.g. "F5" or "Alt+KeyQ".
    pub hotkey_quick: String,
    pub hotkey_analysis: String,
    /// Distinguishes the original F2/F3 defaults from a later explicit choice.
    #[serde(default)]
    pub hotkey_defaults_version: u8,
    pub opacity: f32,
    pub accent: String,
}

impl Default for Config {
    fn default() -> Self {
        Config { hotkey_quick: "F5".into(), hotkey_analysis: "F6".into(), hotkey_defaults_version: 1, opacity: 0.94, accent: ACCENTS[0].into() }
    }
}

pub fn parse_color(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

impl Config {
    pub fn load(path: &Path) -> (Config, Vec<String>) {
        let mut warnings = Vec::new();
        let config = match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                warnings.push(format!("config.json не прочитан ({e}), используются настройки по умолчанию"));
                Config::default()
            }),
            Err(_) => Config::default(),
        };
        let fixed = config.sanitized(&mut warnings);
        (fixed, warnings)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, serde_json::to_string_pretty(self)?)
    }

    fn sanitized(mut self, warnings: &mut Vec<String>) -> Config {
        let d = Config::default();
        if self.hotkey_defaults_version == 0 && self.hotkey_quick == "F2" && self.hotkey_analysis == "F3" {
            self.hotkey_quick = d.hotkey_quick.clone();
            self.hotkey_analysis = d.hotkey_analysis.clone();
        }
        self.hotkey_defaults_version = 1;
        let valid = |s: &str| HotKey::from_str(s).ok().filter(|key| key.key != Code::Escape);
        let quick = valid(&self.hotkey_quick);
        let analysis = valid(&self.hotkey_analysis);
        if quick.is_none() {
            warnings.push(format!("Неверная клавиша «{}», используется {}", self.hotkey_quick, d.hotkey_quick));
            self.hotkey_quick = d.hotkey_quick.clone();
        }
        if analysis.is_none() {
            warnings.push(format!("Неверная клавиша «{}», используется {}", self.hotkey_analysis, d.hotkey_analysis));
            self.hotkey_analysis = d.hotkey_analysis.clone();
        }
        if self.hotkeys().0 == self.hotkeys().1 {
            warnings.push("Клавиши панелей совпадают, восстановлены F5 и F6".into());
            self.hotkey_quick = d.hotkey_quick;
            self.hotkey_analysis = d.hotkey_analysis;
        }
        if !self.opacity.is_finite() {
            self.opacity = d.opacity;
        }
        self.opacity = self.opacity.clamp(MIN_OPACITY, 1.0);
        if parse_color(&self.accent).is_none() {
            warnings.push(format!("Неверный цвет «{}»", self.accent));
            self.accent = d.accent;
        }
        self
    }

    pub fn validate_hotkeys(&self) -> Result<(), String> {
        let parse = |text: &str| HotKey::from_str(text)
            .map_err(|_| format!("Неверная клавиша «{text}». Пример: F5 или Ctrl+F5."));
        let quick = parse(&self.hotkey_quick)?;
        let analysis = parse(&self.hotkey_analysis)?;
        if quick == analysis {
            return Err("Для мини-панели и аналитики нужны разные клавиши.".into());
        }
        if quick.key == Code::Escape || analysis.key == Code::Escape {
            return Err("Esc используется для скрытия оверлея. Выбери другую клавишу.".into());
        }
        Ok(())
    }

    /// Parsed hotkeys; only call on a sanitized config.
    pub fn hotkeys(&self) -> (HotKey, HotKey) {
        let parse = |s: &str| HotKey::from_str(s).expect("sanitized");
        (parse(&self.hotkey_quick), parse(&self.hotkey_analysis))
    }

    pub fn accent_index(&self) -> usize {
        ACCENTS.iter().position(|a| a.eq_ignore_ascii_case(&self.accent)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempDir;

    fn load(json: &str) -> (Config, Vec<String>) {
        let dir = TempDir::new();
        let path = dir.path().join("config.json");
        std::fs::write(&path, json).unwrap();
        Config::load(&path)
    }

    #[test]
    fn missing_file_gives_defaults_without_warnings() {
        let dir = TempDir::new();
        assert_eq!(Config::load(&dir.path().join("none.json")), (Config::default(), vec![]));
    }

    #[test]
    fn partial_config_keeps_other_defaults() {
        let (c, w) = load(r#"{"hotkey_quick":"Alt+KeyQ"}"#);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c.hotkey_quick, "Alt+KeyQ");
        assert_eq!(c.hotkey_analysis, "F6");
    }

    #[test]
    fn broken_or_invalid_values_fall_back_with_warnings() {
        let (c, w) = load("{not json");
        assert_eq!((c, w.len()), (Config::default(), 1));
        let (c, w) = load(r#"{"hotkey_quick":"Hyper+Banana","opacity":0.1,"accent":"orange"}"#);
        assert_eq!(c.hotkey_quick, "F5");
        assert_eq!(c.opacity, MIN_OPACITY);
        assert_eq!(c.accent, ACCENTS[0]);
        assert_eq!(w.len(), 2);
        let (c, _) = load(r#"{"opacity":7}"#);
        assert_eq!(c.opacity, 1.0);
    }

    #[test]
    fn identical_hotkeys_are_reset() {
        let (c, w) = load(r#"{"hotkey_quick":"F5","hotkey_analysis":"F5"}"#);
        assert_eq!((c.hotkey_quick.as_str(), c.hotkey_analysis.as_str()), ("F5", "F6"));
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = TempDir::new();
        let path = dir.path().join("config.json");
        let c = Config { opacity: 0.8, accent: ACCENTS[2].into(), ..Config::default() };
        c.save(&path).unwrap();
        assert_eq!(Config::load(&path), (c.clone(), vec![]));
        assert_eq!(c.accent_index(), 2);
    }

    #[test]
    fn old_defaults_upgrade_but_explicit_preferences_survive() {
        let (old, warnings) = load(r#"{"hotkey_quick":"F2","hotkey_analysis":"F3"}"#);
        assert!(warnings.is_empty());
        assert_eq!((old.hotkey_quick.as_str(), old.hotkey_analysis.as_str()), ("F5", "F6"));
        let (custom, _) = load(r#"{"hotkey_quick":"F7","hotkey_analysis":"F8"}"#);
        assert_eq!(custom.hotkey_quick, "F7");
        let (explicit, _) = load(r#"{"hotkey_quick":"F2","hotkey_analysis":"F3","hotkey_defaults_version":1}"#);
        assert_eq!((explicit.hotkey_quick.as_str(), explicit.hotkey_analysis.as_str()), ("F2", "F3"));
    }

    #[test]
    fn colors_parse_strictly() {
        assert_eq!(parse_color("#ff8b38"), Some([255, 139, 56]));
        for bad in ["ff8b38", "#ff8b3", "#gg0000", "#ффф"] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
    }
}
