//! Persistence of playback state (queue, position, volume, mute, shuffle, repeat) in SQLite.

use std::fmt::Write as _;
use std::path::Path;

use wrenn_core::{Library, Repeat, TrackId};

const PLAYBACK_STATE_KEY: &str = "playback_state";

/// Playback state snapshot stored in the SQLite `settings` table and restored paused on launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistedPlayback {
    pub queue: Vec<TrackId>,
    pub current_index: Option<usize>,
    pub position_ms: u64,
    pub volume: u8,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
}

impl Default for PersistedPlayback {
    fn default() -> Self {
        Self {
            queue: Vec::new(),
            current_index: None,
            position_ms: 0,
            volume: 75,
            muted: false,
            shuffle: false,
            repeat: Repeat::Off,
        }
    }
}

impl PersistedPlayback {
    /// Serializes the snapshot as a compact, human-readable `key=value` block.
    pub fn encode(&self) -> String {
        let mut out = String::with_capacity(self.queue.len() * 6 + 128);
        out.push_str("queue=");
        for (i, id) in self.queue.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "{}", id.0);
        }
        out.push('\n');

        out.push_str("index=");
        if let Some(idx) = self.current_index {
            let _ = write!(out, "{idx}");
        }
        out.push('\n');

        let _ = writeln!(out, "position_ms={}", self.position_ms);
        let _ = writeln!(out, "volume={}", self.volume.min(100));
        let _ = writeln!(out, "muted={}", self.muted);
        let _ = writeln!(out, "shuffle={}", self.shuffle);
        let repeat = match self.repeat {
            Repeat::Off => "off",
            Repeat::All => "all",
            Repeat::One => "one",
        };
        let _ = writeln!(out, "repeat={repeat}");
        out
    }

    /// Parses a stored `key=value` block, falling back to sensible defaults for missing or
    /// malformed fields without ever panicking.
    pub fn decode(raw: &str) -> Self {
        let mut state = Self::default();
        for line in raw.lines() {
            let Some((key, val)) = line.split_once('=') else {
                continue;
            };
            let val = val.trim();
            match key.trim() {
                "queue" => {
                    state.queue = val
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .filter_map(|s| s.parse::<i64>().ok().map(TrackId))
                        .collect();
                }
                "index" => {
                    state.current_index = if val.is_empty() {
                        None
                    } else {
                        val.parse::<usize>().ok()
                    };
                }
                "position_ms" => {
                    if let Ok(ms) = val.parse::<u64>() {
                        state.position_ms = ms;
                    }
                }
                "volume" => {
                    if let Ok(vol) = val.parse::<u8>() {
                        state.volume = vol.min(100);
                    }
                }
                "muted" => {
                    if let Ok(m) = val.parse::<bool>() {
                        state.muted = m;
                    }
                }
                "shuffle" => {
                    if let Ok(sh) = val.parse::<bool>() {
                        state.shuffle = sh;
                    }
                }
                "repeat" => {
                    state.repeat = match val {
                        "all" => Repeat::All,
                        "one" => Repeat::One,
                        _ => Repeat::Off,
                    };
                }
                _ => {}
            }
        }
        state
    }
}

/// Loads persisted playback state from `lib`, returning defaults when absent or unreadable.
pub fn load_playback_state(lib: &Library) -> PersistedPlayback {
    match lib.get_setting(PLAYBACK_STATE_KEY) {
        Ok(Some(raw)) => PersistedPlayback::decode(&raw),
        _ => PersistedPlayback::default(),
    }
}

/// Saves `state` atomically to the `settings` table in `lib`.
pub fn save_playback_state(lib: &mut Library, state: &PersistedPlayback) -> wrenn_core::Result<()> {
    let encoded = state.encode();
    lib.set_setting(PLAYBACK_STATE_KEY, &encoded)
}

/// Opens `db_path` (SQLite WAL mode) and persists `state` synchronously (used on quit).
pub fn save_playback_state_to_db(
    db_path: &Path,
    state: &PersistedPlayback,
) -> wrenn_core::Result<()> {
    let mut lib = Library::open(db_path)?;
    save_playback_state(&mut lib, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_round_trip() {
        let original = PersistedPlayback {
            queue: vec![TrackId(10), TrackId(42), TrackId(7)],
            current_index: Some(1),
            position_ms: 86_500,
            volume: 64,
            muted: true,
            shuffle: true,
            repeat: Repeat::All,
        };
        let encoded = original.encode();
        let decoded = PersistedPlayback::decode(&encoded);
        assert_eq!(decoded, original);
    }

    #[test]
    fn sqlite_round_trip_and_malformed_fallback() {
        let mut lib = Library::open_in_memory().unwrap();
        assert_eq!(load_playback_state(&lib), PersistedPlayback::default());

        let saved = PersistedPlayback {
            queue: vec![TrackId(1), TrackId(2)],
            current_index: Some(0),
            position_ms: 12_345,
            volume: 90,
            muted: false,
            shuffle: false,
            repeat: Repeat::One,
        };
        save_playback_state(&mut lib, &saved).unwrap();
        assert_eq!(load_playback_state(&lib), saved);

        // Corrupted setting never panics and falls back gracefully.
        lib.set_setting(PLAYBACK_STATE_KEY, "volume=999\nindex=nope\nrepeat=weird\n")
            .unwrap();
        let recovered = load_playback_state(&lib);
        assert_eq!(recovered.volume, 75); // parse::<u8>() fails -> default 75
        assert_eq!(recovered.current_index, None);
        assert_eq!(recovered.repeat, Repeat::Off);
    }
}
