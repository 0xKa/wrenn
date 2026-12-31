//! App settings chosen on the Settings page, stored in SQLite.

use std::path::Path;

use wrenn_core::{DEFAULT_PREVIOUS_COVER_DAYS, Library, MAX_PREVIOUS_COVER_DAYS};

const THEME_KEY: &str = "theme";
const SONG_VOLUMES_KEY: &str = "song_volumes";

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

/// Everything on the Settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub theme: Theme,
    /// How long replaced and removed covers are kept.
    pub previous_cover_days: u32,
    /// Whether each song keeps the volume it was given.
    pub song_volumes: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            previous_cover_days: DEFAULT_PREVIOUS_COVER_DAYS,
            song_volumes: true,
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
            song_volumes: match lib.get_setting(SONG_VOLUMES_KEY) {
                Ok(Some(raw)) => raw != "off",
                _ => default.song_volumes,
            },
        }
    }
}

/// One changed setting. Settings are saved one by one, so a change made before the library has
/// loaded can't write defaults over the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingChange {
    Theme(Theme),
    PreviousCoverDays(u32),
    SongVolumes(bool),
}

impl SettingChange {
    pub fn apply(self, settings: &mut Settings) {
        match self {
            Self::Theme(theme) => settings.theme = theme,
            Self::PreviousCoverDays(days) => settings.previous_cover_days = days,
            Self::SongVolumes(on) => settings.song_volumes = on,
        }
    }

    pub fn save(self, lib: &mut Library) -> wrenn_core::Result<()> {
        match self {
            Self::Theme(theme) => lib.set_setting(THEME_KEY, theme.encode()),
            Self::PreviousCoverDays(days) => lib.set_previous_cover_days(days),
            Self::SongVolumes(on) => {
                lib.set_setting(SONG_VOLUMES_KEY, if on { "on" } else { "off" })
            }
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
        for theme in Theme::ALL {
            SettingChange::Theme(theme).save(&mut lib).unwrap();
            SettingChange::PreviousCoverDays(45).save(&mut lib).unwrap();
            let song_volumes = theme != Theme::Dark;
            SettingChange::SongVolumes(song_volumes)
                .save(&mut lib)
                .unwrap();
            let settings = Settings {
                theme,
                previous_cover_days: 45,
                song_volumes,
            };
            assert_eq!(Settings::load(&lib), settings);
        }
        lib.set_setting(THEME_KEY, "sepia").unwrap();
        assert_eq!(Settings::load(&lib).theme, Theme::System);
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
