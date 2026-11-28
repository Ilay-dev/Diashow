use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionType {
    None,
    Crossfade,
    FadeBlack,
    SlideLeft,
    SlideRight,
    Zoom,
}

impl TransitionType {
    pub const ALL: [TransitionType; 6] = [
        TransitionType::None,
        TransitionType::Crossfade,
        TransitionType::FadeBlack,
        TransitionType::SlideLeft,
        TransitionType::SlideRight,
        TransitionType::Zoom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TransitionType::None => "Kein",
            TransitionType::Crossfade => "Überblenden",
            TransitionType::FadeBlack => "Schwarzblende",
            TransitionType::SlideLeft => "Schieben ←",
            TransitionType::SlideRight => "Schieben →",
            TransitionType::Zoom => "Sanfter Zoom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FitMode {
    Contain,
    Cover,
}

impl FitMode {
    pub fn label(self) -> &'static str {
        match self {
            FitMode::Contain => "Einpassen",
            FitMode::Cover => "Ausfüllen",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub folders: Vec<PathBuf>,
    pub recursive: bool,
    pub interval_secs: f32,
    pub transition: TransitionType,
    pub transition_secs: f32,
    pub shuffle: bool,
    pub loop_playlist: bool,
    pub play_live_photos: bool,
    pub fit_mode: FitMode,
    pub show_hud: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            folders: Vec::new(),
            recursive: true,
            interval_secs: 5.0,
            transition: TransitionType::Crossfade,
            transition_secs: 0.8,
            shuffle: false,
            loop_playlist: true,
            play_live_photos: true,
            fit_mode: FitMode::Contain,
            show_hud: true,
        }
    }
}

impl AppConfig {
    fn config_path() -> Option<PathBuf> {
        ProjectDirs::from("de", "diashow", "Diashow").map(|d| d.config_dir().join("config.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        match fs::read_to_string(&path) {
            Ok(data) => serde_json::from_str(&data).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}
