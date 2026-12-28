//! Theme presets, custom theme persistence and import/export.
#![allow(clippy::float_cmp)]

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const BACKDROPS: [&str; 4] = ["auto", "mica", "acrylic", "off"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThemeSpec {
    pub id: String,
    pub name: String,
    #[serde(default = "default_dark")]
    pub dark: bool,
    pub background: String,
    #[serde(default = "default_bg2")]
    pub background2: String,
    pub panel: String,
    pub accent: String,
    #[serde(default = "default_accent2")]
    pub accent2: String,
    pub text: String,
    #[serde(default = "default_glass")]
    pub glass: f32,
    #[serde(default = "default_radius")]
    pub radius: f32,
    #[serde(default = "default_animation")]
    pub animation_ms: u32,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default = "default_backdrop")]
    pub backdrop: String,
}

fn default_dark() -> bool {
    true
}
fn default_bg2() -> String {
    "#111827".to_string()
}
fn default_accent2() -> String {
    "#9aa8ff".to_string()
}
fn default_glass() -> f32 {
    0.62
}
fn default_radius() -> f32 {
    18.0
}
fn default_animation() -> u32 {
    200
}
fn default_backdrop() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeFile {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_active")]
    pub active: String,
    #[serde(default)]
    pub custom: Option<ThemeSpec>,
    #[serde(default)]
    pub backdrop_override: Option<String>,
    #[serde(default)]
    pub minimize_to_tray: bool,
}

fn default_version() -> u32 {
    1
}
fn default_active() -> String {
    "midnight".to_string()
}

impl Default for ThemeFile {
    fn default() -> Self {
        Self {
            version: 1,
            active: default_active(),
            custom: None,
            backdrop_override: None,
            minimize_to_tray: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeExport {
    #[serde(default = "default_version")]
    pub version: u32,
    pub theme: ThemeSpec,
}

pub fn presets() -> Vec<ThemeSpec> {
    vec![
        ThemeSpec {
            id: "midnight".into(),
            name: "Midnight Glass".into(),
            dark: true,
            background: "#070b1f".into(),
            background2: "#101a3a".into(),
            panel: "#141d3d".into(),
            accent: "#7c8cff".into(),
            accent2: "#a5b4ff".into(),
            text: "#eef1ff".into(),
            glass: 0.62,
            radius: 18.0,
            animation_ms: 200,
            reduced_motion: false,
            backdrop: "auto".into(),
        },
        ThemeSpec {
            id: "aurora".into(),
            name: "Aurora".into(),
            dark: true,
            background: "#041614".into(),
            background2: "#0a2a26".into(),
            panel: "#0d2b28".into(),
            accent: "#3ddc97".into(),
            accent2: "#6fffd2".into(),
            text: "#e6fff7".into(),
            glass: 0.6,
            radius: 18.0,
            animation_ms: 200,
            reduced_motion: false,
            backdrop: "auto".into(),
        },
        ThemeSpec {
            id: "obsidian".into(),
            name: "Obsidian".into(),
            dark: true,
            background: "#09090b".into(),
            background2: "#141418".into(),
            panel: "#17171b".into(),
            accent: "#d4d4d8".into(),
            accent2: "#f4f4f5".into(),
            text: "#f5f5f5".into(),
            glass: 0.7,
            radius: 16.0,
            animation_ms: 180,
            reduced_motion: false,
            backdrop: "auto".into(),
        },
        ThemeSpec {
            id: "nebula".into(),
            name: "Nebula".into(),
            dark: true,
            background: "#100722".into(),
            background2: "#1e1038".into(),
            panel: "#241546".into(),
            accent: "#b18cff".into(),
            accent2: "#d6c4ff".into(),
            text: "#f1ebff".into(),
            glass: 0.6,
            radius: 20.0,
            animation_ms: 220,
            reduced_motion: false,
            backdrop: "auto".into(),
        },
        ThemeSpec {
            id: "frost".into(),
            name: "Frost".into(),
            dark: false,
            background: "#dfe8f5".into(),
            background2: "#f4f8fd".into(),
            panel: "#ffffff".into(),
            accent: "#3b6cf6".into(),
            accent2: "#7fa2ff".into(),
            text: "#14203a".into(),
            glass: 0.72,
            radius: 18.0,
            animation_ms: 200,
            reduced_motion: false,
            backdrop: "auto".into(),
        },
        ThemeSpec {
            id: "ember".into(),
            name: "Ember".into(),
            dark: true,
            background: "#160b06".into(),
            background2: "#241008".into(),
            panel: "#2a150c".into(),
            accent: "#ff8a3d".into(),
            accent2: "#ffb37a".into(),
            text: "#fff1e6".into(),
            glass: 0.62,
            radius: 18.0,
            animation_ms: 200,
            reduced_motion: false,
            backdrop: "auto".into(),
        },
    ]
}

pub fn preset(id: &str) -> Option<ThemeSpec> {
    presets().into_iter().find(|p| p.id == id)
}

pub fn parse_hex(s: &str) -> Result<(u8, u8, u8), String> {
    let t = s.trim().trim_start_matches('#');
    let expanded = match t.len() {
        3 => t.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => t.to_string(),
        _ => return Err(format!("invalid color '{}' (expected #rrggbb)", s)),
    };
    let r =
        u8::from_str_radix(&expanded[0..2], 16).map_err(|_| format!("invalid color '{}'", s))?;
    let g =
        u8::from_str_radix(&expanded[2..4], 16).map_err(|_| format!("invalid color '{}'", s))?;
    let b =
        u8::from_str_radix(&expanded[4..6], 16).map_err(|_| format!("invalid color '{}'", s))?;
    Ok((r, g, b))
}

pub fn to_hex(rgb: (u8, u8, u8)) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2)
}

/// Linear mix of two RGB colors; `t` = 0 returns `a`, `t` = 1 returns `b`.
pub fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    (f(a.0, b.0), f(a.1, b.1), f(a.2, b.2))
}

pub fn luminance(rgb: (u8, u8, u8)) -> f32 {
    (0.2126 * rgb.0 as f32 + 0.7152 * rgb.1 as f32 + 0.0722 * rgb.2 as f32) / 255.0
}

pub fn validate_spec(spec: &ThemeSpec) -> Result<(), String> {
    for (label, value) in [
        ("background", &spec.background),
        ("background2", &spec.background2),
        ("panel", &spec.panel),
        ("accent", &spec.accent),
        ("accent2", &spec.accent2),
        ("text", &spec.text),
    ] {
        parse_hex(value).map_err(|e| format!("{}: {}", label, e))?;
    }
    if !(0.1..=1.0).contains(&spec.glass) {
        return Err("glass opacity must be between 0.10 and 1.00".into());
    }
    if !(2.0..=36.0).contains(&spec.radius) {
        return Err("corner radius must be between 2 and 36".into());
    }
    if spec.animation_ms > 1000 {
        return Err("animation speed must be between 0 and 1000 ms".into());
    }
    if !BACKDROPS.contains(&spec.backdrop.as_str()) {
        return Err(format!("backdrop must be one of {}", BACKDROPS.join(", ")));
    }
    Ok(())
}

pub fn normalize_spec(spec: &mut ThemeSpec) {
    spec.glass = spec.glass.clamp(0.15, 1.0);
    spec.radius = spec.radius.clamp(4.0, 32.0);
    spec.animation_ms = spec.animation_ms.min(800);
    if !BACKDROPS.contains(&spec.backdrop.as_str()) {
        spec.backdrop = "auto".into();
    }
}

impl ThemeFile {
    pub fn effective(&self) -> ThemeSpec {
        if self.active == "custom" {
            if let Some(c) = &self.custom {
                let mut c = c.clone();
                normalize_spec(&mut c);
                return c;
            }
        }
        preset(&self.active).unwrap_or_else(|| {
            presets()
                .into_iter()
                .next()
                .expect("at least one preset theme")
        })
    }

    pub fn backdrop_choice(&self) -> String {
        if let Some(o) = &self.backdrop_override {
            if BACKDROPS.contains(&o.as_str()) {
                return o.clone();
            }
        }
        self.effective().backdrop
    }

    /// Build a custom theme from the editor fields.
    #[allow(clippy::too_many_arguments)]
    pub fn custom_from_editor(
        background: &str,
        panel: &str,
        accent: &str,
        text: &str,
        glass: f32,
        radius: f32,
        animation_ms: u32,
        reduced_motion: bool,
        backdrop: &str,
    ) -> Result<ThemeSpec, String> {
        let bg = parse_hex(background)?;
        let ac = parse_hex(accent)?;
        let accent2 = mix_rgb(ac, (255, 255, 255), 0.35);
        let bg2 = mix_rgb(bg, ac, 0.18);
        let mut spec = ThemeSpec {
            id: "custom".into(),
            name: "Custom".into(),
            dark: luminance(bg) < 0.5,
            background: to_hex(bg),
            background2: to_hex(bg2),
            panel: to_hex(parse_hex(panel)?),
            accent: to_hex(ac),
            accent2: to_hex(accent2),
            text: to_hex(parse_hex(text)?),
            glass,
            radius,
            animation_ms,
            reduced_motion,
            backdrop: backdrop.to_string(),
        };
        normalize_spec(&mut spec);
        validate_spec(&spec)?;
        Ok(spec)
    }
}

pub fn theme_dir() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base).join("FOOTPRINT")
}

pub fn theme_path() -> PathBuf {
    theme_dir().join("theme.toml")
}

pub fn default_export_path() -> PathBuf {
    theme_dir().join("themes").join("footprint-theme.toml")
}

pub fn load() -> ThemeFile {
    match std::fs::read_to_string(theme_path()) {
        Ok(text) => toml::from_str(&text).unwrap_or_default(),
        Err(_) => ThemeFile::default(),
    }
}

pub fn save(file: &ThemeFile) -> Result<(), String> {
    let path = theme_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = toml::to_string_pretty(file).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())
}

pub fn export_theme(file: &ThemeFile, path: Option<&str>) -> Result<PathBuf, String> {
    let target = match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => default_export_path(),
    };
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let export = ThemeExport {
        version: 1,
        theme: file.effective(),
    };
    let text = toml::to_string_pretty(&export).map_err(|e| e.to_string())?;
    std::fs::write(&target, text).map_err(|e| e.to_string())?;
    Ok(target)
}

/// Import a theme from a TOML file. Accepts a ThemeExport wrapper or a bare ThemeSpec.
pub fn import_theme(file: &mut ThemeFile, path: Option<&str>) -> Result<ThemeSpec, String> {
    let source = match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => default_export_path(),
    };
    let text = std::fs::read_to_string(&source)
        .map_err(|e| format!("cannot read {}: {}", source.display(), e))?;
    let mut spec = match toml::from_str::<ThemeExport>(&text) {
        Ok(exp) => exp.theme,
        Err(_) => {
            toml::from_str::<ThemeSpec>(&text).map_err(|e| format!("invalid theme file: {}", e))?
        }
    };
    normalize_spec(&mut spec);
    validate_spec(&spec)?;
    spec.id = "custom".into();
    if spec.name.trim().is_empty() || spec.name == "Custom" {
        spec.name = "Custom".into();
    }
    file.custom = Some(spec.clone());
    file.active = "custom".into();
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_presets_are_valid() {
        let list = presets();
        assert_eq!(list.len(), 6);
        for p in &list {
            validate_spec(p).unwrap_or_else(|e| panic!("{}: {}", p.name, e));
        }
    }

    #[test]
    fn theme_file_roundtrip() {
        let f = ThemeFile {
            active: "aurora".into(),
            minimize_to_tray: true,
            ..ThemeFile::default()
        };
        let text = toml::to_string_pretty(&f).unwrap();
        let back: ThemeFile = toml::from_str(&text).unwrap();
        assert_eq!(back.active, "aurora");
        assert!(back.minimize_to_tray);
        assert_eq!(back.effective().name, "Aurora");
    }

    #[test]
    fn hex_parsing() {
        assert_eq!(parse_hex("#7c8cff").unwrap(), (124, 140, 255));
        assert_eq!(parse_hex("abc").unwrap(), (170, 187, 204));
        assert!(parse_hex("#12").is_err());
        assert!(parse_hex("zzzzzz").is_err());
    }

    #[test]
    fn custom_editor_builds_spec() {
        let spec = ThemeFile::custom_from_editor(
            "#05060a", "#101018", "#44aaff", "#eeeeee", 0.5, 14.0, 160, true, "mica",
        )
        .unwrap();
        assert!(spec.dark);
        assert!(spec.reduced_motion);
        assert_eq!(spec.backdrop, "mica");
        validate_spec(&spec).unwrap();
    }

    #[test]
    fn export_import_roundtrip() {
        let path = std::env::temp_dir().join(format!("fp_theme_{}.toml", std::process::id()));
        let f = ThemeFile {
            active: "nebula".into(),
            ..ThemeFile::default()
        };
        let p = export_theme(&f, Some(path.to_str().unwrap())).unwrap();
        let mut g = ThemeFile::default();
        let spec = import_theme(&mut g, Some(p.to_str().unwrap())).unwrap();
        assert_eq!(spec.accent, f.effective().accent);
        assert_eq!(g.active, "custom");
        assert!(g.custom.is_some());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn invalid_glass_rejected() {
        let mut spec = preset("midnight").unwrap();
        spec.glass = 1.5;
        assert!(validate_spec(&spec).is_err());
    }
}
