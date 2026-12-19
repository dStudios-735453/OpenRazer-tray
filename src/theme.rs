//! Follow the desktop's color scheme, with an optional Light/Dark override.
//!
//! In System mode KDE's active scheme (for example "Breeze Dark" or any custom
//! scheme) is read inline from `kdeglobals`, so matching the rest of the
//! desktop needs no Qt or theme framework. The file is re-read whenever Plasma
//! rewrites it, so switching the scheme while the panel is open updates it
//! live. When no KDE scheme can be read the panel falls back to egui's own
//! dark or light visuals, selected from the desktop's preference.
//!
//! The Light and Dark choices ignore the desktop scheme and use egui's built-in
//! light or dark palette. The selected choice is stored in the app's config
//! directory, so it survives restarts.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{
    self, Color32, FontFamily, FontId, Stroke, TextStyle, Theme as EguiTheme, Visuals,
};

/// Colors taken from the desktop color scheme.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    /// Window/panel background.
    pub window: Color32,
    /// Slightly contrasting background for cards and text fields.
    pub view: Color32,
    /// Alternating rows and other low-contrast fills.
    pub alternate: Color32,
    /// Button background.
    pub button: Color32,
    /// Normal text.
    pub text: Color32,
    /// Secondary text.
    pub text_weak: Color32,
    /// Selected item background.
    pub selection: Color32,
    /// Text on selected items.
    pub selection_text: Color32,
    /// Accent used for focus rings and hover states.
    pub accent: Color32,
    /// Hyperlinks.
    pub link: Color32,
    /// Positive/successful state.
    pub positive: Color32,
    /// Warning/neutral state.
    pub neutral: Color32,
    /// Error/negative state.
    pub negative: Color32,
    /// Active/charging state.
    pub active: Color32,
}

/// Used only when the desktop offers no success color at all.
const DEFAULT_POSITIVE: Color32 = Color32::from_rgb(0x5c, 0xb8, 0x5c);
/// Same for the warning and error colors; they are mid-tone so they stay legible
/// on both light and dark window backgrounds.
const DEFAULT_NEUTRAL: Color32 = Color32::from_rgb(0xd9, 0xa4, 0x4e);
const DEFAULT_NEGATIVE: Color32 = Color32::from_rgb(0xd9, 0x53, 0x4f);

impl Palette {
    /// Build a palette from egui's own dark or light visuals.
    ///
    /// This is the fallback for desktops that do not expose a KDE color
    /// scheme; every color except the success green already comes from egui.
    pub fn from_visuals(visuals: &Visuals) -> Self {
        let widgets = &visuals.widgets;
        let text = visuals
            .override_text_color
            .unwrap_or(widgets.noninteractive.fg_stroke.color);
        Self {
            window: visuals.panel_fill,
            view: visuals.extreme_bg_color,
            alternate: visuals.faint_bg_color,
            button: widgets.inactive.bg_fill,
            text,
            text_weak: visuals.weak_text_color.unwrap_or(text),
            selection: visuals.selection.bg_fill,
            selection_text: visuals.selection.stroke.color,
            accent: visuals.hyperlink_color,
            link: visuals.hyperlink_color,
            positive: DEFAULT_POSITIVE,
            neutral: visuals.warn_fg_color,
            negative: visuals.error_fg_color,
            active: visuals.hyperlink_color,
        }
    }

    pub fn is_dark(&self) -> bool {
        luminance(self.window) < 140.0
    }

    /// Color for a battery level, in the spirit of Breeze's positive/neutral/
    /// negative foreground colors.
    pub fn battery_color(&self, percent: Option<u8>, charging: bool) -> Color32 {
        match (percent, charging) {
            (Some(_), true) => self.active,
            (None, _) => self.text_weak,
            (Some(0..=20), _) => self.negative,
            (Some(21..=50), _) => self.neutral,
            (Some(_), _) => self.positive,
        }
    }

    /// egui visuals derived from the scheme.
    pub fn visuals(&self, dark: bool) -> Visuals {
        let mut visuals = if dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };

        visuals.dark_mode = dark;
        visuals.override_text_color = Some(self.text);
        visuals.weak_text_color = Some(self.text_weak);
        visuals.panel_fill = self.window;
        visuals.window_fill = self.window;
        visuals.extreme_bg_color = self.view;
        visuals.faint_bg_color = self.alternate;
        visuals.window_stroke = Stroke::new(1.0, self.button);
        visuals.window_corner_radius = 10.into();
        visuals.menu_corner_radius = 10.into();
        visuals.hyperlink_color = self.link;
        visuals.warn_fg_color = self.neutral;
        visuals.error_fg_color = self.negative;
        visuals.selection.bg_fill = self.selection;
        visuals.selection.stroke = Stroke::new(1.0, self.selection_text);

        visuals.widgets.noninteractive.bg_fill = self.view;
        visuals.widgets.noninteractive.weak_bg_fill = self.window;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.button);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.text);
        visuals.widgets.noninteractive.corner_radius = 8.into();

        visuals.widgets.inactive.bg_fill = self.button;
        visuals.widgets.inactive.weak_bg_fill = self.button;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, self.button);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, self.text);
        visuals.widgets.inactive.corner_radius = 8.into();

        visuals.widgets.hovered.bg_fill = self.accent;
        visuals.widgets.hovered.weak_bg_fill = self.accent;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, self.accent);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, self.selection_text);
        visuals.widgets.hovered.corner_radius = 8.into();

        visuals.widgets.active.bg_fill = self.selection;
        visuals.widgets.active.weak_bg_fill = self.selection;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, self.accent);
        visuals.widgets.active.fg_stroke = Stroke::new(1.5, self.selection_text);
        visuals.widgets.active.corner_radius = 8.into();

        visuals.widgets.open = visuals.widgets.hovered;

        visuals
    }
}

static CURRENT: OnceLock<RwLock<Palette>> = OnceLock::new();

fn current() -> &'static RwLock<Palette> {
    CURRENT.get_or_init(|| RwLock::new(Palette::from_visuals(&Visuals::dark())))
}

/// The palette currently in use.
///
/// Used by the tray icon, which is redrawn from another thread and cannot
/// borrow the UI's theme state.
pub fn palette() -> Palette {
    current()
        .read()
        .map(|palette| palette.clone())
        .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
}

fn store(palette: &Palette) {
    if let Ok(mut slot) = current().write() {
        *slot = palette.clone();
    }
}

/// User-selectable appearance preference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    /// Follow the desktop color scheme and system dark/light preference.
    #[default]
    System,
    /// Always use the light palette.
    Light,
    /// Always use the dark palette.
    Dark,
}

impl ThemeMode {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

const SETTINGS_DIR: &str = "openrazer-tray";
const SETTINGS_FILE: &str = "settings.ini";

/// Watches `kdeglobals` (in System mode) and re-applies the theme when Plasma
/// rewrites it.
pub struct Theme {
    path: Option<PathBuf>,
    modified: Option<SystemTime>,
    last_check: Instant,
    palette: Palette,
    mode: ThemeMode,
    /// True when no KDE scheme was found in System mode and the system
    /// dark/light flag drives the visuals instead.
    follow_system: bool,
}

impl Theme {
    /// Read the persisted preference and current scheme, then apply them to
    /// `ctx`.
    pub fn install(ctx: &egui::Context) -> Self {
        let mode = settings_path()
            .as_deref()
            .and_then(load_theme_mode)
            .unwrap_or_default();
        let mut theme = Self {
            path: kdeglobals_path(),
            modified: None,
            last_check: Instant::now(),
            palette: palette(),
            mode,
            follow_system: false,
        };
        theme.reload(ctx);
        theme
    }

    /// Re-read the scheme if the file changed. Returns `true` when it did.
    ///
    /// Call this from the frame loop; the metadata check is cheap and only
    /// runs every couple of seconds. Explicit Light/Dark choices ignore desktop
    /// changes until switched back to System.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        if self.last_check.elapsed() < Duration::from_secs(2) {
            return false;
        }
        self.last_check = Instant::now();
        if self.mode != ThemeMode::System {
            return false;
        }

        let file_changed = self.path.as_deref().and_then(stamp) != self.modified;
        let system_changed = self.follow_system && follows_dark_mode(ctx) != self.palette.is_dark();
        if !file_changed && !system_changed {
            return false;
        }
        self.reload(ctx);
        true
    }

    fn reload(&mut self, ctx: &egui::Context) {
        self.modified = self.path.as_deref().and_then(stamp);

        let kde_text = if self.mode == ThemeMode::System {
            self.path
                .as_deref()
                .and_then(|path| std::fs::read_to_string(path).ok())
        } else {
            None
        };
        let (palette, follow_system) =
            palette_for(self.mode, kde_text.as_deref(), follows_dark_mode(ctx));
        self.follow_system = follow_system;

        let dark = palette.is_dark();
        apply(ctx, &palette, dark);
        store(&palette);
        self.palette = palette;
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    pub fn mode(&self) -> ThemeMode {
        self.mode
    }

    /// Apply a new choice immediately and persist it. The new appearance is
    /// kept even when saving fails, so the returned error only describes the
    /// preference file.
    pub fn set_mode(&mut self, mode: ThemeMode, ctx: &egui::Context) -> Result<(), String> {
        self.mode = mode;
        self.reload(ctx);
        let path = settings_path().ok_or_else(|| {
            "cannot determine the config directory: XDG_CONFIG_HOME/HOME is not absolute"
                .to_string()
        })?;
        save_theme_mode(&path, mode)
    }
}

fn palette_for(mode: ThemeMode, kde_text: Option<&str>, system_dark: bool) -> (Palette, bool) {
    match mode {
        ThemeMode::System => match kde_text.and_then(palette_from_ini) {
            Some(palette) => (palette, false),
            None => (built_in_palette(system_dark), true),
        },
        ThemeMode::Light => (built_in_palette(false), false),
        ThemeMode::Dark => (built_in_palette(true), false),
    }
}

fn built_in_palette(dark: bool) -> Palette {
    Palette::from_visuals(&if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    })
}

fn settings_path() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let home = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    resolve_config_home(xdg.as_deref(), home.as_deref())
        .map(|dir| dir.join(SETTINGS_DIR).join(SETTINGS_FILE))
}

fn resolve_config_home(xdg_config_home: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = xdg_config_home.filter(|path| path.is_absolute()) {
        return Some(path.to_path_buf());
    }
    home.filter(|path| path.is_absolute())
        .map(|path| path.join(".config"))
}

fn parse_theme_setting(text: &str) -> Option<ThemeMode> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "theme" {
                return ThemeMode::parse(value);
            }
        }
    }
    None
}

fn load_theme_mode(path: &Path) -> Option<ThemeMode> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| parse_theme_setting(&text))
}

fn save_theme_mode(path: &Path, mode: ThemeMode) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    }
    let content = format!("theme={}\n", mode.as_str());
    std::fs::write(path, content).map_err(|err| format!("could not save {}: {err}", path.display()))
}

fn follows_dark_mode(ctx: &egui::Context) -> bool {
    match ctx.system_theme() {
        Some(theme) => theme == EguiTheme::Dark,
        None => ctx.theme() != EguiTheme::Light,
    }
}

fn stamp(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
}

/// Apply a palette and a larger, more readable type scale to the whole UI.
pub fn apply(ctx: &egui::Context, palette: &Palette, dark: bool) {
    let theme = if dark {
        EguiTheme::Dark
    } else {
        EguiTheme::Light
    };
    ctx.set_theme(theme);
    ctx.all_styles_mut(|style| {
        style.visuals = palette.visuals(dark);
        apply_type_scale(style);
        style.spacing.item_spacing = egui::vec2(9.0, 8.0);
        style.spacing.button_padding = egui::vec2(13.0, 7.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.slider_width = 220.0;
        // Checkboxes and radio buttons scale with the larger text.
        style.spacing.icon_width = 22.0;
        style.spacing.icon_width_inner = 13.0;
        style.spacing.icon_spacing = 8.0;
        style.spacing.indent = 30.0;
    });
}

/// A type scale that stays readable at 100 % scaling on a 4K panel.
fn apply_type_scale(style: &mut egui::Style) {
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(24.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(20.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(20.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(16.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(16.0, FontFamily::Monospace),
    );
}

fn kdeglobals_path() -> Option<PathBuf> {
    // Strict snaps set HOME to the snap's private data directory and expose the
    // real home only as SNAP_REAL_HOME; the personal-files plug grants access to
    // the host ~/.config/kdeglobals, not the snap's private copy.
    kdeglobals_candidates(nonempty_env)
        .into_iter()
        .find(|path| path.is_file())
}

fn kdeglobals_candidates(env: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(home) = env("SNAP_REAL_HOME") {
        candidates.push(PathBuf::from(home).join(".config/kdeglobals"));
    }
    if let Some(dir) = env("XDG_CONFIG_HOME") {
        candidates.push(PathBuf::from(dir).join("kdeglobals"));
    }
    if let Some(home) = env("HOME") {
        candidates.push(PathBuf::from(home).join(".config/kdeglobals"));
    }
    candidates
}

fn nonempty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

#[cfg(test)]
fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn luminance(color: Color32) -> f32 {
    let [r, g, b, _] = color.to_array();
    0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)
}

fn contrasting_text(background: Color32) -> Color32 {
    if luminance(background) < 140.0 {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

#[derive(Default)]
struct Ini {
    sections: HashMap<String, HashMap<String, String>>,
}

impl Ini {
    fn parse(text: &str) -> Self {
        let mut ini = Self::default();
        let mut section = String::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = name.trim().to_string();
                ini.sections.entry(section.clone()).or_default();
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                ini.sections
                    .entry(section.clone())
                    .or_default()
                    .insert(key.trim().to_string(), value.trim().to_string());
            }
        }
        ini
    }

    fn value(&self, section: &str, key: &str) -> Option<&str> {
        self.sections
            .get(section)?
            .get(key)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }

    fn color(&self, section: &str, key: &str) -> Option<Color32> {
        parse_color(self.value(section, key)?)
    }

    fn color_any(&self, sections: &[&str], key: &str) -> Option<Color32> {
        sections.iter().find_map(|section| self.color(section, key))
    }
}

/// KDE stores colors as `r,g,b` (optionally `r,g,b,a`) with decimal channels.
fn parse_color(value: &str) -> Option<Color32> {
    let channels: Vec<u8> = value
        .split(',')
        .map(|part| part.trim().parse::<u8>())
        .collect::<Result<_, _>>()
        .ok()?;
    match channels.as_slice() {
        [r, g, b] => Some(Color32::from_rgb(*r, *g, *b)),
        [r, g, b, a] => Some(Color32::from_rgba_unmultiplied(*r, *g, *b, *a)),
        _ => None,
    }
}

const COLOR_SECTIONS: &[&str] = &[
    "Colors:Window",
    "Colors:View",
    "Colors:Button",
    "Colors:Tooltip",
];

fn palette_from_ini(text: &str) -> Option<Palette> {
    let ini = Ini::parse(text);
    let window = ini.color("Colors:Window", "BackgroundNormal")?;
    let text = ini.color("Colors:Window", "ForegroundNormal")?;

    let view = ini
        .color("Colors:View", "BackgroundNormal")
        .unwrap_or(window);
    let alternate = ini
        .color("Colors:Window", "BackgroundAlternate")
        .or_else(|| ini.color("Colors:View", "BackgroundAlternate"))
        .unwrap_or_else(|| view.gamma_multiply(0.9));
    let button = ini
        .color("Colors:Button", "BackgroundNormal")
        .unwrap_or_else(|| window.gamma_multiply(1.3));
    let text_weak = ini
        .color_any(COLOR_SECTIONS, "ForegroundInactive")
        .unwrap_or_else(|| text.gamma_multiply(0.8));
    let decoration = ini.color_any(COLOR_SECTIONS, "DecorationFocus");
    let selection = ini
        .color("Colors:Selection", "BackgroundNormal")
        .or(decoration)?;
    let selection_text = ini
        .color("Colors:Selection", "ForegroundNormal")
        .unwrap_or_else(|| contrasting_text(selection));
    let accent = decoration.unwrap_or(selection);
    let link = ini
        .color_any(COLOR_SECTIONS, "ForegroundLink")
        .unwrap_or(accent);
    let positive = ini
        .color_any(COLOR_SECTIONS, "ForegroundPositive")
        .unwrap_or(DEFAULT_POSITIVE);
    let neutral = ini
        .color_any(COLOR_SECTIONS, "ForegroundNeutral")
        .unwrap_or(DEFAULT_NEUTRAL);
    let negative = ini
        .color_any(COLOR_SECTIONS, "ForegroundNegative")
        .unwrap_or(DEFAULT_NEGATIVE);
    let active = ini
        .color_any(COLOR_SECTIONS, "ForegroundActive")
        .unwrap_or(link);

    Some(Palette {
        window,
        view,
        alternate,
        button,
        text,
        text_weak,
        selection,
        selection_text,
        accent,
        link,
        positive,
        neutral,
        negative,
        active,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KDE_SCHEME: &str = "\
[ColorEffects:Disabled]
Color=49,50,68

[Colors:Button]
BackgroundNormal=69,71,90
ForegroundPositive=166,227,161

[Colors:Selection]
BackgroundNormal=143,96,203
ForegroundNormal=255,255,255

[Colors:View]
BackgroundNormal=34,34,51
BackgroundAlternate=37,37,54
ForegroundActive=116,199,236
ForegroundLink=137,180,250
ForegroundNegative=243,139,168
ForegroundNeutral=249,226,175
ForegroundPositive=166,227,161

[Colors:Window]
BackgroundNormal=30,30,46
BackgroundAlternate=24,24,37
DecorationFocus=150,101,213
ForegroundInactive=186,194,222
ForegroundNormal=205,214,244
ForegroundLink=137,180,250
ForegroundActive=116,199,236
ForegroundNegative=243,139,168
ForegroundNeutral=249,226,175
ForegroundPositive=166,227,161
";

    const LIGHT_SCHEME: &str = "\
[Colors:Window]
BackgroundNormal=239,240,241
ForegroundNormal=35,38,39

[Colors:Selection]
BackgroundNormal=61,174,233
";

    #[test]
    fn system_mode_follows_the_kde_scheme_or_the_system_preference() {
        let (kde, follow) = palette_for(ThemeMode::System, Some(KDE_SCHEME), false);
        assert_eq!(kde.window, rgb(30, 30, 46));
        assert!(kde.is_dark());
        assert!(!follow);

        let (fallback, follow) = palette_for(ThemeMode::System, None, true);
        assert!(fallback.is_dark());
        assert!(follow);

        let (fallback, follow) = palette_for(ThemeMode::System, Some("not a scheme"), false);
        assert!(!fallback.is_dark());
        assert!(follow);
    }

    #[test]
    fn explicit_theme_modes_override_the_desktop_scheme() {
        let (dark, follow) = palette_for(ThemeMode::Dark, Some(LIGHT_SCHEME), false);
        assert!(dark.is_dark());
        assert!(!follow);

        let (light, follow) = palette_for(ThemeMode::Light, Some(KDE_SCHEME), true);
        assert!(!light.is_dark());
        assert!(!follow);
    }

    #[test]
    fn parses_theme_setting_entries() {
        assert_eq!(parse_theme_setting("theme=dark\n"), Some(ThemeMode::Dark));
        assert_eq!(
            parse_theme_setting("# comment\n theme = Light \n"),
            Some(ThemeMode::Light)
        );
        assert_eq!(
            parse_theme_setting("theme=system\n"),
            Some(ThemeMode::System)
        );
        assert_eq!(parse_theme_setting("theme=neon\n"), None);
        assert_eq!(parse_theme_setting("other=dark\n"), None);
    }

    #[test]
    fn saves_and_loads_the_theme_preference() {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "openrazer-tray-theme-{}-{unique}",
            std::process::id()
        ));
        let path = dir.join(SETTINGS_DIR).join(SETTINGS_FILE);

        assert_eq!(load_theme_mode(&path), None);
        save_theme_mode(&path, ThemeMode::Dark).unwrap();
        assert_eq!(load_theme_mode(&path), Some(ThemeMode::Dark));
        save_theme_mode(&path, ThemeMode::System).unwrap();
        assert_eq!(load_theme_mode(&path), Some(ThemeMode::System));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn resolves_config_home_from_xdg_or_home() {
        assert_eq!(
            resolve_config_home(
                Some(Path::new("/custom/config")),
                Some(Path::new("/home/user"))
            ),
            Some(PathBuf::from("/custom/config"))
        );
        assert_eq!(
            resolve_config_home(Some(Path::new("relative")), Some(Path::new("/home/user"))),
            Some(PathBuf::from("/home/user/.config"))
        );
        assert_eq!(
            resolve_config_home(
                Some(Path::new("relative")),
                Some(Path::new("also-relative"))
            ),
            None
        );
    }

    #[test]
    fn reads_an_arbitrary_kde_scheme() {
        let palette = palette_from_ini(KDE_SCHEME).expect("scheme should parse");
        assert_eq!(palette.window, rgb(30, 30, 46));
        assert_eq!(palette.view, rgb(34, 34, 51));
        assert_eq!(palette.button, rgb(69, 71, 90));
        assert_eq!(palette.text, rgb(205, 214, 244));
        assert_eq!(palette.text_weak, rgb(186, 194, 222));
        assert_eq!(palette.selection, rgb(143, 96, 203));
        assert_eq!(palette.accent, rgb(150, 101, 213));
        assert_eq!(palette.positive, rgb(166, 227, 161));
        assert_eq!(palette.negative, rgb(243, 139, 168));
        assert!(palette.is_dark());
    }

    #[test]
    fn missing_scheme_yields_none_so_egui_visuals_are_used() {
        assert!(palette_from_ini("").is_none());
        assert!(palette_from_ini("[General]\nColorScheme=x").is_none());
        assert!(palette_from_ini("[Colors:Window]\nBackgroundNormal=30,30,46").is_none());
    }

    #[test]
    fn fallback_palette_comes_from_egui_visuals() {
        let dark = Palette::from_visuals(&Visuals::dark());
        let light = Palette::from_visuals(&Visuals::light());
        assert!(dark.is_dark());
        assert!(!light.is_dark());
        assert_eq!(dark.window, Visuals::dark().panel_fill);
        assert_eq!(light.window, Visuals::light().panel_fill);
    }

    #[test]
    fn malformed_colors_do_not_break_the_palette() {
        let text = KDE_SCHEME.replace("DecorationFocus=150,101,213", "DecorationFocus=oops");
        let palette = palette_from_ini(&text).expect("other colors still parse");
        // Falls back to the selection color when the accent is broken.
        assert_eq!(palette.accent, rgb(143, 96, 203));
    }

    #[test]
    fn battery_colors_follow_the_scheme() {
        let palette = palette_from_ini(KDE_SCHEME).expect("scheme should parse");
        assert_eq!(palette.battery_color(Some(50), true), palette.active);
        assert_eq!(palette.battery_color(Some(10), false), palette.negative);
        assert_eq!(palette.battery_color(Some(40), false), palette.neutral);
        assert_eq!(palette.battery_color(Some(90), false), palette.positive);
        assert_eq!(palette.battery_color(None, false), palette.text_weak);
    }

    #[test]
    fn light_schemes_are_recognised() {
        let palette = palette_from_ini(
            "[Colors:Window]\nBackgroundNormal=239,240,241\nForegroundNormal=35,38,39\n\
             [Colors:Selection]\nBackgroundNormal=61,174,233\n",
        )
        .expect("light scheme should parse");
        assert!(!palette.is_dark());
        assert_eq!(palette.text, rgb(35, 38, 39));
        // Derived colors stay usable even though the scheme is minimal.
        assert!(luminance(palette.button) > luminance(palette.window));
        assert_ne!(palette.selection_text, palette.selection);
    }

    #[test]
    fn missing_semantic_colors_fall_back_to_indicator_defaults() {
        let palette = palette_from_ini(
            "[Colors:Window]\nBackgroundNormal=30,30,46\nForegroundNormal=205,214,244\n\
             [Colors:Selection]\nBackgroundNormal=143,96,203\n",
        )
        .expect("scheme should parse");
        assert_eq!(palette.positive, DEFAULT_POSITIVE);
        assert_eq!(palette.neutral, DEFAULT_NEUTRAL);
        assert_eq!(palette.negative, DEFAULT_NEGATIVE);
    }

    #[test]
    fn parses_sections_and_inline_comments() {
        let ini = Ini::parse(
            "[Colors:Window]\n; comment\nBackgroundNormal = 1,2,3\n\
             [Colors:View]\nForegroundLink=4,5,6,7\n",
        );
        assert_eq!(
            ini.color("Colors:Window", "BackgroundNormal"),
            Some(rgb(1, 2, 3))
        );
        assert_eq!(
            ini.color("Colors:View", "ForegroundLink"),
            Some(Color32::from_rgba_unmultiplied(4, 5, 6, 7))
        );
    }

    #[test]
    fn snap_uses_real_home_for_kdeglobals() {
        let env = |name: &str| match name {
            "SNAP_REAL_HOME" => Some("/real/home".to_owned()),
            "HOME" => Some("/snap/data".to_owned()),
            _ => None,
        };
        assert_eq!(
            kdeglobals_candidates(env),
            vec![
                PathBuf::from("/real/home/.config/kdeglobals"),
                PathBuf::from("/snap/data/.config/kdeglobals"),
            ]
        );
    }

    #[test]
    fn xdg_config_home_precedes_home() {
        let env = |name: &str| match name {
            "XDG_CONFIG_HOME" => Some("/custom/config".to_owned()),
            "HOME" => Some("/home/user".to_owned()),
            _ => None,
        };
        assert_eq!(
            kdeglobals_candidates(env),
            vec![
                PathBuf::from("/custom/config/kdeglobals"),
                PathBuf::from("/home/user/.config/kdeglobals"),
            ]
        );
    }

    #[test]
    fn type_scale_is_larger_than_egui_defaults() {
        let mut style = egui::Style::default();
        apply_type_scale(&mut style);
        for (text_style, minimum) in [
            (TextStyle::Body, 20.0),
            (TextStyle::Button, 20.0),
            (TextStyle::Heading, 24.0),
            (TextStyle::Small, 16.0),
        ] {
            let size = style.text_styles[&text_style].size;
            assert!(size >= minimum, "{text_style:?} is only {size}");
        }
    }
}
