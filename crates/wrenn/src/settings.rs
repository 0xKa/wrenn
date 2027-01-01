//! App settings chosen on the Settings page, stored in SQLite.

use std::path::Path;

use wrenn_core::{DEFAULT_PREVIOUS_COVER_DAYS, Library, MAX_PREVIOUS_COVER_DAYS};

const THEME_KEY: &str = "theme";
const SONG_VOLUMES_KEY: &str = "song_volumes";
const ADAPTIVE_COLORS_KEY: &str = "cover_colors";
const IDLE_CONTROLS_KEY: &str = "big_view_controls";
const IDLE_WAIT_KEY: &str = "big_view_wait";
const SHOW_PILE_KEY: &str = "big_view_pile";
const OPEN_FULL_SCREEN_KEY: &str = "big_view_full_screen";
const KEEP_AWAKE_KEY: &str = "big_view_keep_awake";
const WIDE_PLAYER_KEY: &str = "player_open_wide";
const NARROW_PLAYER_KEY: &str = "player_open_narrow";

/// How many seconds the big view can wait until it is idle.
pub const IDLE_WAITS: [u32; 4] = [3, 5, 10, 30];

/// Which appearance Wrenn uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    /// Follow the desktop's light or dark setting.
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Theme::System => "System",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
        }
    }

    fn encode(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    /// An unknown value, such as one from a newer version, means the default.
    fn decode(raw: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|theme| theme.encode() == raw)
            .unwrap_or_default()
    }
}

/// What takes its colors from the playing song's cover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdaptiveColors {
    Off,
    /// The accent, on neutral paper.
    Accent,
    /// The accent and the paper.
    #[default]
    Full,
}

impl AdaptiveColors {
    pub const ALL: [AdaptiveColors; 3] = [Self::Off, Self::Accent, Self::Full];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Accent => "Accent only",
            Self::Full => "Full",
        }
    }

    fn encode(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Accent => "accent",
            Self::Full => "full",
        }
    }

    /// An unknown value means the default. So does "on", from when this was a switch.
    fn decode(raw: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|colors| colors.encode() == raw)
            .unwrap_or_default()
    }
}

/// What happens to the controls of the big view while it is idle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IdleControls {
    #[default]
    Keep,
    Dim,
    /// Hide them, and let the cover have their room.
    Hide,
}

impl IdleControls {
    pub const ALL: [IdleControls; 3] = [Self::Keep, Self::Dim, Self::Hide];

    pub fn label(self) -> &'static str {
        match self {
            Self::Keep => "Keep",
            Self::Dim => "Dim",
            Self::Hide => "Hide",
        }
    }

    fn encode(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Dim => "dim",
            Self::Hide => "hide",
        }
    }

    fn decode(raw: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|controls| controls.encode() == raw)
            .unwrap_or_default()
    }
}

/// How the big view of the playing song behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BigView {
    pub idle_controls: IdleControls,
    /// After how many seconds without the pointer it is idle, one of [`IDLE_WAITS`].
    pub idle_wait: u32,
    /// Whether the next songs' covers lie under the playing one.
    pub show_pile: bool,
    /// Whether a click on the cover opens it on the whole screen.
    pub open_full_screen: bool,
    /// Whether the screen stays on while it shows a song that plays.
    pub keep_awake: bool,
}

impl Default for BigView {
    fn default() -> Self {
        Self {
            idle_controls: IdleControls::default(),
            idle_wait: IDLE_WAITS[0],
            show_pile: true,
            open_full_screen: false,
            keep_awake: false,
        }
    }
}

impl BigView {
    fn load(lib: &Library) -> Self {
        let default = Self::default();
        let wait = lib.get_setting(IDLE_WAIT_KEY).ok().flatten();
        Self {
            idle_controls: match lib.get_setting(IDLE_CONTROLS_KEY) {
                Ok(Some(raw)) => IdleControls::decode(&raw),
                _ => default.idle_controls,
            },
            idle_wait: wait
                .and_then(|raw| raw.parse().ok())
                .filter(|wait| IDLE_WAITS.contains(wait))
                .unwrap_or(default.idle_wait),
            show_pile: load_switch(lib, SHOW_PILE_KEY, default.show_pile),
            open_full_screen: load_switch(lib, OPEN_FULL_SCREEN_KEY, default.open_full_screen),
            keep_awake: load_switch(lib, KEEP_AWAKE_KEY, default.keep_awake),
        }
    }
}

/// Whether the player and the queue are open, or tucked away at the edge of the window. Wide and narrow
/// windows each remember their own. The folded corner changes it, not the Settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerOpen {
    pub wide: bool,
    pub narrow: bool,
}

impl Default for PlayerOpen {
    fn default() -> Self {
        Self {
            wide: true,
            narrow: false,
        }
    }
}

impl PlayerOpen {
    fn load(lib: &Library) -> Self {
        let default = Self::default();
        Self {
            wide: load_switch(lib, WIDE_PLAYER_KEY, default.wide),
            narrow: load_switch(lib, NARROW_PLAYER_KEY, default.narrow),
        }
    }
}

/// Everything on the Settings page, and what else the user chose about the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub theme: Theme,
    /// How long replaced and removed covers are kept.
    pub previous_cover_days: u32,
    /// Whether each song keeps the volume it was given.
    pub song_volumes: bool,
    pub adaptive_colors: AdaptiveColors,
    pub big_view: BigView,
    pub player_open: PlayerOpen,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            previous_cover_days: DEFAULT_PREVIOUS_COVER_DAYS,
            song_volumes: true,
            adaptive_colors: AdaptiveColors::default(),
            big_view: BigView::default(),
            player_open: PlayerOpen::default(),
        }
    }
}

impl Settings {
    /// Reads the settings before the library is loaded, so the first frame has the right theme.
    pub fn peek(db_path: &Path) -> Self {
        Library::peek(db_path, Self::load).unwrap_or_default()
    }

    /// Loads the settings, using the default for anything missing or unreadable.
    pub fn load(lib: &Library) -> Self {
        let default = Self::default();
        Self {
            theme: match lib.get_setting(THEME_KEY) {
                Ok(Some(raw)) => Theme::decode(&raw),
                _ => default.theme,
            },
            previous_cover_days: lib
                .previous_cover_days()
                .unwrap_or(default.previous_cover_days),
            song_volumes: load_switch(lib, SONG_VOLUMES_KEY, default.song_volumes),
            adaptive_colors: match lib.get_setting(ADAPTIVE_COLORS_KEY) {
                Ok(Some(raw)) => AdaptiveColors::decode(&raw),
                _ => default.adaptive_colors,
            },
            big_view: BigView::load(lib),
            player_open: PlayerOpen::load(lib),
        }
    }
}

fn load_switch(lib: &Library, key: &str, default: bool) -> bool {
    match lib.get_setting(key) {
        Ok(Some(raw)) if raw == "on" => true,
        Ok(Some(raw)) if raw == "off" => false,
        _ => default,
    }
}

fn save_switch(lib: &mut Library, key: &str, on: bool) -> wrenn_core::Result<()> {
    lib.set_setting(key, if on { "on" } else { "off" })
}

/// One changed setting. Settings are saved one by one, so a change made before the library has
/// loaded can't write defaults over the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingChange {
    Theme(Theme),
    PreviousCoverDays(u32),
    SongVolumes(bool),
    AdaptiveColors(AdaptiveColors),
    IdleControls(IdleControls),
    IdleWait(u32),
    ShowPile(bool),
    OpenFullScreen(bool),
    KeepAwake(bool),
    WidePlayer(bool),
    NarrowPlayer(bool),
}

impl SettingChange {
    pub fn apply(self, settings: &mut Settings) {
        match self {
            Self::Theme(theme) => settings.theme = theme,
            Self::PreviousCoverDays(days) => settings.previous_cover_days = days,
            Self::SongVolumes(on) => settings.song_volumes = on,
            Self::AdaptiveColors(colors) => settings.adaptive_colors = colors,
            Self::IdleControls(controls) => settings.big_view.idle_controls = controls,
            Self::IdleWait(wait) => settings.big_view.idle_wait = wait,
            Self::ShowPile(on) => settings.big_view.show_pile = on,
            Self::OpenFullScreen(on) => settings.big_view.open_full_screen = on,
            Self::KeepAwake(on) => settings.big_view.keep_awake = on,
            Self::WidePlayer(open) => settings.player_open.wide = open,
            Self::NarrowPlayer(open) => settings.player_open.narrow = open,
        }
    }

    pub fn save(self, lib: &mut Library) -> wrenn_core::Result<()> {
        match self {
            Self::Theme(theme) => lib.set_setting(THEME_KEY, theme.encode()),
            Self::PreviousCoverDays(days) => lib.set_previous_cover_days(days),
            Self::SongVolumes(on) => save_switch(lib, SONG_VOLUMES_KEY, on),
            Self::AdaptiveColors(colors) => lib.set_setting(ADAPTIVE_COLORS_KEY, colors.encode()),
            Self::IdleControls(controls) => lib.set_setting(IDLE_CONTROLS_KEY, controls.encode()),
            Self::IdleWait(wait) => lib.set_setting(IDLE_WAIT_KEY, &wait.to_string()),
            Self::ShowPile(on) => save_switch(lib, SHOW_PILE_KEY, on),
            Self::OpenFullScreen(on) => save_switch(lib, OPEN_FULL_SCREEN_KEY, on),
            Self::KeepAwake(on) => save_switch(lib, KEEP_AWAKE_KEY, on),
            Self::WidePlayer(open) => save_switch(lib, WIDE_PLAYER_KEY, open),
            Self::NarrowPlayer(open) => save_switch(lib, NARROW_PLAYER_KEY, open),
        }
    }
}

/// Reads the number of days typed into the custom field.
pub fn parse_days(text: &str) -> Option<u32> {
    let text = text.trim();
    // `parse` alone would also take "+7".
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse()
        .ok()
        .filter(|days| (1..=MAX_PREVIOUS_COVER_DAYS).contains(days))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_and_bad_values() {
        let mut lib = Library::open_in_memory().unwrap();
        assert_eq!(Settings::load(&lib), Settings::default());
        for (theme, adaptive_colors) in Theme::ALL.into_iter().zip(AdaptiveColors::ALL) {
            SettingChange::Theme(theme).save(&mut lib).unwrap();
            SettingChange::PreviousCoverDays(45).save(&mut lib).unwrap();
            let song_volumes = theme != Theme::Dark;
            SettingChange::SongVolumes(song_volumes)
                .save(&mut lib)
                .unwrap();
            SettingChange::AdaptiveColors(adaptive_colors)
                .save(&mut lib)
                .unwrap();
            let settings = Settings {
                theme,
                previous_cover_days: 45,
                song_volumes,
                adaptive_colors,
                big_view: BigView::default(),
                player_open: PlayerOpen::default(),
            };
            assert_eq!(Settings::load(&lib), settings);
        }
        lib.set_setting(THEME_KEY, "sepia").unwrap();
        assert_eq!(Settings::load(&lib).theme, Theme::System);
        lib.set_setting(ADAPTIVE_COLORS_KEY, "on").unwrap();
        assert_eq!(Settings::load(&lib).adaptive_colors, AdaptiveColors::Full);
    }

    #[test]
    fn the_big_view_settings_survive_a_round_trip_and_bad_values() {
        let mut lib = Library::open_in_memory().unwrap();
        let changes = |controls, wait, on: bool| {
            [
                SettingChange::IdleControls(controls),
                SettingChange::IdleWait(wait),
                SettingChange::ShowPile(!on),
                SettingChange::OpenFullScreen(on),
                SettingChange::KeepAwake(on),
            ]
        };
        for (controls, wait) in IdleControls::ALL.into_iter().zip(IDLE_WAITS) {
            let mut settings = Settings::default();
            for change in changes(controls, wait, controls != IdleControls::Dim) {
                change.apply(&mut settings);
                change.save(&mut lib).unwrap();
            }
            assert_eq!(settings.big_view.idle_controls, controls);
            assert_eq!(Settings::load(&lib), settings);
        }
        for key in [
            IDLE_CONTROLS_KEY,
            IDLE_WAIT_KEY,
            SHOW_PILE_KEY,
            OPEN_FULL_SCREEN_KEY,
            KEEP_AWAKE_KEY,
        ] {
            lib.set_setting(key, "7").unwrap();
        }
        assert_eq!(Settings::load(&lib).big_view, BigView::default());
    }

    #[test]
    fn the_player_survives_a_round_trip_and_bad_values() {
        let mut lib = Library::open_in_memory().unwrap();
        for (wide, narrow) in [(false, true), (true, false), (false, false)] {
            SettingChange::WidePlayer(wide).save(&mut lib).unwrap();
            SettingChange::NarrowPlayer(narrow).save(&mut lib).unwrap();
            assert_eq!(
                Settings::load(&lib).player_open,
                PlayerOpen { wide, narrow }
            );
        }
        lib.set_setting(WIDE_PLAYER_KEY, "7").unwrap();
        lib.set_setting(NARROW_PLAYER_KEY, "").unwrap();
        assert_eq!(Settings::load(&lib).player_open, PlayerOpen::default());
    }

    #[test]
    fn only_whole_days_in_range_are_accepted() {
        assert_eq!(parse_days(" 45 "), Some(45));
        assert_eq!(parse_days("1"), Some(1));
        assert_eq!(parse_days("3650"), Some(3650));
        for bad in [
            "",
            "0",
            "3651",
            "-3",
            "+7",
            "7.5",
            "a week",
            "99999999999999",
        ] {
            assert_eq!(parse_days(bad), None, "{bad:?}");
        }
    }
}
