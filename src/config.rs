use crate::i18n::Language;
use crate::types::{CookieBrowser, OutputFormat};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AppTheme {
    #[default]
    Dark,
    Light,
}

impl AppTheme {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_ui_scale() -> f32 {
    1.0
}

pub fn clamp_ui_scale(scale: f32) -> f32 {
    if !scale.is_finite() {
        1.0
    } else {
        scale.clamp(0.80, 1.50)
    }
}

fn default_save_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn default_parallel_workers() -> usize {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    cores.saturating_sub(1).clamp(1, 32)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub save_dir: PathBuf,
    pub output_format: OutputFormat,
    pub cookie_browser: CookieBrowser,
    pub parallel_workers: usize,
    pub language: Option<Language>,
    pub theme: AppTheme,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    #[serde(default = "default_true")]
    pub yt_dlp_auto_update: bool,
    pub active_yt_dlp_version: Option<String>,
    pub pinned_yt_dlp_version: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            save_dir: default_save_dir(),
            output_format: OutputFormat::Mp4,
            cookie_browser: CookieBrowser::None,
            parallel_workers: default_parallel_workers(),
            language: None,
            theme: AppTheme::Dark,
            ui_scale: default_ui_scale(),
            yt_dlp_auto_update: true,
            active_yt_dlp_version: None,
            pinned_yt_dlp_version: None,
        }
    }
}

impl AppConfig {
    pub fn config_file_path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("youtube_downloader_rs").join("config.json"))
    }

    pub fn app_data_dir() -> Option<PathBuf> {
        dirs::data_local_dir().map(|dir| dir.join("youtube_downloader_rs"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_file_path() else {
            return Self::default();
        };
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut cfg: Self = serde_json::from_str(&raw).unwrap_or_default();
        cfg.parallel_workers = cfg.parallel_workers.clamp(1, 32);
        cfg.ui_scale = clamp_ui_scale(cfg.ui_scale);
        if cfg.save_dir.as_os_str().is_empty() || !cfg.save_dir.is_dir() {
            cfg.save_dir = cfg.resolved_save_dir();
        }
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = Self::config_file_path() else {
            return Err("Could not determine config directory".to_string());
        };
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    /// Returns the explicit language preference if set, or falls back to the OS UI language.
    pub fn effective_language(&self) -> Language {
        self.language
            .unwrap_or_else(crate::i18n::detect_system_language)
    }

    /// Returns `save_dir` if it exists as a directory, otherwise falls back to Downloads / Home / `.`.
    pub fn resolved_save_dir(&self) -> PathBuf {
        if !self.save_dir.as_os_str().is_empty() && self.save_dir.is_dir() {
            return self.save_dir.clone();
        }
        let fallback = default_save_dir();
        if fallback.is_dir() {
            return fallback;
        }
        dirs::home_dir()
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// Updates `save_dir` and persists the configuration.
    pub fn set_save_dir(&mut self, dir: PathBuf) -> Result<(), String> {
        self.save_dir = dir;
        self.save()
    }

    /// Updates `ui_scale` (clamped to `0.80..=1.50`) and persists the configuration.
    pub fn set_ui_scale(&mut self, scale: f32) -> Result<(), String> {
        let Some(path) = Self::config_file_path() else {
            return Err("Could not determine config directory".to_string());
        };
        self.set_ui_scale_to(scale, &path)
    }

    /// Updates `ui_scale` (clamped to `0.80..=1.50`) and persists to a specific file path.
    pub fn set_ui_scale_to(&mut self, scale: f32, path: &Path) -> Result<(), String> {
        self.ui_scale = clamp_ui_scale(scale);
        self.save_to(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_test_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("yt_dl_rs_cfg_test_{name}_{nanos}"));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn defaults_match_expected_values() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.output_format, OutputFormat::Mp4);
        assert_eq!(cfg.cookie_browser, CookieBrowser::None);
        assert!((1..=32).contains(&cfg.parallel_workers));
        assert_eq!(cfg.language, None);
        assert_eq!(cfg.theme, AppTheme::Dark);
        assert!((cfg.ui_scale - 1.0).abs() < f32::EPSILON);
        assert!(cfg.yt_dlp_auto_update);
        assert_eq!(cfg.active_yt_dlp_version, None);
        assert_eq!(cfg.pinned_yt_dlp_version, None);
    }

    #[test]
    fn partial_legacy_json_deserializes_with_defaults() {
        let legacy_json = r#"{
            "save_dir": ".",
            "output_format": "Mp3",
            "cookie_browser": "Chrome",
            "parallel_workers": 4
        }"#;

        let cfg: AppConfig = serde_json::from_str(legacy_json).expect("deserialize legacy config");
        assert_eq!(cfg.save_dir, PathBuf::from("."));
        assert_eq!(cfg.output_format, OutputFormat::Mp3);
        assert_eq!(cfg.cookie_browser, CookieBrowser::Chrome);
        assert_eq!(cfg.parallel_workers, 4);
        assert_eq!(cfg.language, None);
        assert_eq!(cfg.theme, AppTheme::Dark);
        assert!(cfg.yt_dlp_auto_update);
        assert_eq!(cfg.active_yt_dlp_version, None);
        assert_eq!(cfg.pinned_yt_dlp_version, None);
    }

    #[test]
    fn empty_json_object_deserializes_to_default() {
        let cfg: AppConfig = serde_json::from_str("{}").expect("deserialize empty object");
        assert_eq!(cfg.theme, AppTheme::Dark);
        assert!(cfg.yt_dlp_auto_update);
        assert!((1..=32).contains(&cfg.parallel_workers));
    }

    #[test]
    fn persistence_roundtrip_via_temp_file() {
        let dir = temp_test_dir("roundtrip");
        let save_target = dir.join("downloads");
        std::fs::create_dir_all(&save_target).expect("create save target");
        let cfg_path = dir.join("nested").join("config.json");

        let original = AppConfig {
            save_dir: save_target.clone(),
            output_format: OutputFormat::Mkv,
            cookie_browser: CookieBrowser::Firefox,
            parallel_workers: 6,
            language: Some(Language::En),
            theme: AppTheme::Light,
            ui_scale: 1.25,
            yt_dlp_auto_update: false,
            active_yt_dlp_version: Some("2026.08.19".to_string()),
            pinned_yt_dlp_version: Some("2026.08.19".to_string()),
        };

        original.save_to(&cfg_path).expect("save config");
        let loaded = AppConfig::load_from(&cfg_path);
        assert_eq!(loaded, original);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_save_dir_falls_back_cleanly() {
        let dir = temp_test_dir("fallback");
        let nonexistent = dir.join("does_not_exist");
        let cfg_path = dir.join("config.json");

        let cfg = AppConfig {
            save_dir: nonexistent.clone(),
            ..AppConfig::default()
        };
        assert_ne!(cfg.resolved_save_dir(), nonexistent);
        assert!(cfg.resolved_save_dir().is_dir());

        cfg.save_to(&cfg_path).expect("save config");
        let loaded = AppConfig::load_from(&cfg_path);
        assert_ne!(loaded.save_dir, nonexistent);
        assert!(loaded.save_dir.is_dir());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn effective_language_uses_override_or_system() {
        let mut cfg = AppConfig {
            language: Some(Language::En),
            ..AppConfig::default()
        };
        assert_eq!(cfg.effective_language(), Language::En);

        cfg.language = Some(Language::Ko);
        assert_eq!(cfg.effective_language(), Language::Ko);

        cfg.language = None;
        assert_eq!(cfg.effective_language(), crate::i18n::detect_system_language());
    }

    #[test]
    fn ui_scale_clamping_and_persistence() {
        let dir = temp_test_dir("ui_scale");
        let cfg_path = dir.join("config.json");

        // Out-of-range values in JSON are clamped on load_from
        std::fs::write(&cfg_path, r#"{"ui_scale": 0.25}"#).expect("write low scale");
        let low = AppConfig::load_from(&cfg_path);
        assert!((low.ui_scale - 0.80).abs() < f32::EPSILON);

        std::fs::write(&cfg_path, r#"{"ui_scale": 2.75}"#).expect("write high scale");
        let high = AppConfig::load_from(&cfg_path);
        assert!((high.ui_scale - 1.50).abs() < f32::EPSILON);

        // Missing ui_scale in JSON defaults to 1.0
        std::fs::write(&cfg_path, r#"{"parallel_workers": 4}"#).expect("write missing scale");
        let missing = AppConfig::load_from(&cfg_path);
        assert!((missing.ui_scale - 1.0).abs() < f32::EPSILON);

        // set_ui_scale_to clamps and persists
        let mut cfg = AppConfig::default();
        cfg.set_ui_scale_to(1.35, &cfg_path).expect("save 1.35");
        assert!((cfg.ui_scale - 1.35).abs() < f32::EPSILON);
        let reloaded = AppConfig::load_from(&cfg_path);
        assert!((reloaded.ui_scale - 1.35).abs() < f32::EPSILON);

        cfg.set_ui_scale_to(f32::NAN, &cfg_path).expect("save NaN fallback");
        assert!((cfg.ui_scale - 1.0).abs() < f32::EPSILON);

        cfg.set_ui_scale_to(9.0, &cfg_path).expect("save clamped max");
        assert!((cfg.ui_scale - 1.50).abs() < f32::EPSILON);
        let reloaded_max = AppConfig::load_from(&cfg_path);
        assert!((reloaded_max.ui_scale - 1.50).abs() < f32::EPSILON);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
