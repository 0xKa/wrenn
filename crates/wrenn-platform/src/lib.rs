#![forbid(unsafe_code)]
//! System media controls wrapper for Wrenn.
//!
//! Hides `souvlaki` (MPRIS via pure-Rust `zbus` on Linux, Now Playing on macOS, SMTC on Windows)
//! behind Wrenn's own types so the app crate never depends on the backend crate directly.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use souvlaki::{MediaControlEvent, MediaMetadata, MediaPlayback, MediaPosition, SeekDirection};
use thiserror::Error;

/// Default relative seek step when a backend sends a direction-only seek event.
pub const DEFAULT_SEEK_STEP_MS: i64 = 5_000;

/// Largest millisecond duration representable in signed MPRIS microseconds (`i64`).
const MAX_MPRIS_DURATION_MS: u64 = (i64::MAX as u64) / 1_000;

/// Errors returned while initializing or updating system media controls.
#[derive(Debug, Error)]
pub enum Error {
    #[error("system session bus unavailable: {0}")]
    SessionBus(String),
    #[error("media controls backend error: {0}")]
    Backend(String),
    #[error("Windows needs the app's window for them")]
    NoWindow,
}

/// Identity configuration used to register Wrenn with the OS media controls service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Suffix of the MPRIS bus name on Linux (`org.mpris.MediaPlayer2.<dbus_name>`).
    pub dbus_name: String,
    /// Human-readable application name shown in media controls (for example `"Wrenn"`).
    pub display_name: String,
    /// Desktop entry identifier without the `.desktop` suffix (for example `"dev.wrenn.Wrenn"`).
    ///
    /// Matches the application ID reported via `rune::set_app_id`. Retained for MPRIS
    /// `DesktopEntry` support (not yet exposed by `souvlaki` 0.9).
    pub desktop_entry: Option<String>,
    /// The handle (`HWND`) of the app's window. Windows needs it, and nothing else uses it.
    pub window: Option<isize>,
    /// Picture for songs without a cover. Only Windows uses it: `souvlaki` can't take a cover away
    /// there, so the one of the song before would stay.
    pub fallback_cover: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            dbus_name: "wrenn".to_owned(),
            display_name: "Wrenn".to_owned(),
            desktop_entry: Some("dev.wrenn.Wrenn".to_owned()),
            window: None,
            fallback_cover: None,
        }
    }
}

/// Track metadata published to system media controls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover_path: Option<PathBuf>,
    pub duration_ms: Option<u64>,
}

/// Playback status and position published to system media controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playback {
    Playing { position_ms: u64 },
    Paused { position_ms: u64 },
    Stopped,
}

/// Events delivered from OS media controls (media keys, Plasma widget, lock screen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ControlEvent {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    /// Relative seek offset in milliseconds (positive = forward, negative = backward).
    Seek(i64),
    /// Absolute target playback position in milliseconds.
    SetPosition(u64),
    /// Target volume normalized to `0.0..=1.0`.
    SetVolume(f64),
    /// Bring the main window to the front.
    Raise,
    /// Quit the application cleanly.
    Quit,
}

/// Live handle to the OS media controls service.
///
/// Dropping the handle detaches from the OS service and joins its background thread.
pub struct MediaControls {
    inner: souvlaki::MediaControls,
    dbus_name: String,
    fallback_cover: Option<PathBuf>,
}

impl fmt::Debug for MediaControls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaControls")
            .field("dbus_name", &self.dbus_name)
            .finish()
    }
}

impl MediaControls {
    /// Connects to the OS media controls service and invokes `on_event` for incoming commands.
    ///
    /// On Linux, verifies that a D-Bus session bus is reachable before starting `souvlaki`'s
    /// `zbus` service thread (preventing a background panic when no session bus is present), and
    /// falls back to `<dbus_name>.instance<pid>` per the MPRIS2 spec if another instance already
    /// owns `org.mpris.MediaPlayer2.<dbus_name>`.
    pub fn new(
        config: Config,
        on_event: impl Fn(ControlEvent) + Send + 'static,
    ) -> Result<Self, Error> {
        // souvlaki panics without it.
        if cfg!(windows) && config.window.is_none() {
            return Err(Error::NoWindow);
        }
        let resolved_dbus_name = prepare_dbus_name(&config.dbus_name)?;
        let platform_config = souvlaki::PlatformConfig {
            dbus_name: &resolved_dbus_name,
            display_name: &config.display_name,
            hwnd: config
                .window
                .map(|window| std::ptr::without_provenance_mut(window.cast_unsigned())),
        };
        let mut inner = souvlaki::MediaControls::new(platform_config)
            .map_err(|err| Error::Backend(err.to_string()))?;

        inner
            .attach(move |ev| {
                if let Some(mapped) = map_control_event(ev) {
                    on_event(mapped);
                }
            })
            .map_err(|err| Error::Backend(err.to_string()))?;

        Ok(Self {
            inner,
            dbus_name: resolved_dbus_name,
            fallback_cover: config.fallback_cover,
        })
    }

    /// Returns the resolved MPRIS bus name suffix (for example `"wrenn"` or `"wrenn.instance123"`).
    pub fn dbus_name(&self) -> &str {
        &self.dbus_name
    }

    /// Returns `true` when the active platform backend supports publishing volume updates.
    pub const fn supports_volume() -> bool {
        cfg!(all(
            unix,
            not(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "android"
            ))
        ))
    }

    /// Publishes track metadata (including a `file://` URL for `cover_path` when present).
    pub fn set_metadata(&mut self, metadata: Metadata) -> Result<(), Error> {
        if cfg!(windows) {
            return self.set_metadata_on_windows(&metadata);
        }
        let cover_url = metadata.cover_path.as_deref().and_then(resolve_cover_url);
        let duration = metadata.duration_ms.map(clamp_duration_ms);
        let mapped = MediaMetadata {
            title: normalize_text(metadata.title.as_deref()),
            album: normalize_text(metadata.album.as_deref()),
            artist: normalize_text(metadata.artist.as_deref()),
            cover_url: cover_url.as_deref(),
            duration,
        };
        self.inner
            .set_metadata(mapped)
            .map_err(|err| Error::Backend(err.to_string()))
    }

    /// `souvlaki` keeps what the last song had for everything that is missing, and publishes nothing
    /// if the cover can't be read.
    fn set_metadata_on_windows(&mut self, metadata: &Metadata) -> Result<(), Error> {
        let covers = [&metadata.cover_path, &self.fallback_cover]
            .into_iter()
            .flatten()
            .map(|path| Some(windows_cover_url(path)))
            .chain([None]);
        let mut result = Ok(());
        for cover_url in covers {
            result = self.inner.set_metadata(MediaMetadata {
                title: Some(metadata.title.as_deref().unwrap_or_default()),
                album: Some(metadata.album.as_deref().unwrap_or_default()),
                artist: Some(metadata.artist.as_deref().unwrap_or_default()),
                cover_url: cover_url.as_deref(),
                duration: metadata.duration_ms.map(clamp_duration_ms),
            });
            if result.is_ok() {
                break;
            }
        }
        result.map_err(|err| Error::Backend(err.to_string()))
    }

    /// Publishes the current playback status and anchor position.
    pub fn set_playback(&mut self, playback: Playback) -> Result<(), Error> {
        self.inner
            .set_playback(to_souvlaki_playback(playback))
            .map_err(|err| Error::Backend(err.to_string()))
    }

    /// Publishes the player volume (`0.0..=1.0`) when supported by the platform backend (MPRIS).
    /// Non-finite values are ignored; finite values are clamped to `0.0..=1.0`.
    pub fn set_volume(&mut self, volume: f64) -> Result<(), Error> {
        let Some(clamped) = normalize_volume(volume) else {
            return Ok(());
        };
        #[cfg(all(
            unix,
            not(any(target_os = "macos", target_os = "ios", target_os = "android"))
        ))]
        {
            self.inner
                .set_volume(clamped)
                .map_err(|err| Error::Backend(err.to_string()))?;
        }
        #[cfg(not(all(
            unix,
            not(any(target_os = "macos", target_os = "ios", target_os = "android"))
        )))]
        {
            let _ = clamped;
        }
        Ok(())
    }
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
fn prepare_dbus_name(requested: &str) -> Result<String, Error> {
    // souvlaki 0.9's `use_zbus` backend unwraps the session-bus connection inside its spawned
    // service thread. Probing the session bus and name ownership here turns missing-bus errors
    // into a clean `Err` and avoids bus-name collisions across concurrent instances.
    let conn =
        zbus::blocking::Connection::session().map_err(|err| Error::SessionBus(err.to_string()))?;
    let dbus_proxy = zbus::blocking::fdo::DBusProxy::new(&conn)
        .map_err(|err| Error::SessionBus(err.to_string()))?;
    let full_name = format!("org.mpris.MediaPlayer2.{requested}");
    let already_owned = zbus::names::BusName::try_from(full_name.as_str())
        .ok()
        .and_then(|bn| dbus_proxy.name_has_owner(bn).ok())
        .unwrap_or(false);
    if already_owned {
        Ok(format!("{requested}.instance{}", std::process::id()))
    } else {
        Ok(requested.to_owned())
    }
}

#[cfg(not(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
)))]
fn prepare_dbus_name(requested: &str) -> Result<String, Error> {
    Ok(requested.to_owned())
}

/// Normalizes an optional metadata string, dropping empty strings.
fn normalize_text(s: Option<&str>) -> Option<&str> {
    s.filter(|v| !v.is_empty())
}

/// Clamps a millisecond duration so microsecond conversion never overflows signed 64-bit MPRIS time.
pub(crate) fn clamp_duration_ms(ms: u64) -> Duration {
    Duration::from_millis(ms.min(MAX_MPRIS_DURATION_MS))
}

/// Normalizes a volume level to `0.0..=1.0`, rejecting `NaN` and infinities.
pub(crate) fn normalize_volume(volume: f64) -> Option<f64> {
    volume.is_finite().then(|| volume.clamp(0.0, 1.0))
}

/// What `souvlaki` wants on Windows: it removes `file://` and opens the rest as a normal path.
fn windows_cover_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// Converts a local filesystem path to a percent-encoded `file://` URL, resolving relative paths
/// against the current working directory if possible.
pub fn resolve_cover_url(path: &Path) -> Option<String> {
    if path.is_absolute() {
        path_to_file_url(path)
    } else {
        let abs = std::env::current_dir().ok()?.join(path);
        path_to_file_url(&abs)
    }
}

/// Converts an absolute local filesystem path to a percent-encoded `file://` URL.
/// Returns `None` for relative or empty paths.
pub fn path_to_file_url(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }

    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes()
    };

    #[cfg(not(unix))]
    let owned_bytes: String;
    #[cfg(not(unix))]
    let bytes = {
        let s = path.to_str()?;
        let normalized = s.replace('\\', "/");
        owned_bytes = if normalized.starts_with('/') {
            normalized
        } else {
            format!("/{normalized}")
        };
        owned_bytes.as_bytes()
    };

    if bytes.is_empty() {
        return None;
    }

    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity("file://".len() + bytes.len());
    out.push_str("file://");
    for &b in bytes {
        // The only colon a Windows path can have is the one after its drive, which URLs keep.
        if b.is_ascii_alphanumeric()
            || matches!(b, b'/' | b'-' | b'.' | b'_' | b'~')
            || (cfg!(windows) && b == b':')
        {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    Some(out)
}

/// Maps Wrenn's [`Playback`] state into `souvlaki::MediaPlayback`.
pub(crate) fn to_souvlaki_playback(playback: Playback) -> MediaPlayback {
    match playback {
        Playback::Playing { position_ms } => MediaPlayback::Playing {
            progress: Some(MediaPosition(clamp_duration_ms(position_ms))),
        },
        Playback::Paused { position_ms } => MediaPlayback::Paused {
            progress: Some(MediaPosition(clamp_duration_ms(position_ms))),
        },
        Playback::Stopped => MediaPlayback::Stopped,
    }
}

/// Maps a `souvlaki::MediaControlEvent` into Wrenn's [`ControlEvent`].
pub(crate) fn map_control_event(ev: MediaControlEvent) -> Option<ControlEvent> {
    match ev {
        MediaControlEvent::Play => Some(ControlEvent::Play),
        MediaControlEvent::Pause => Some(ControlEvent::Pause),
        MediaControlEvent::Toggle => Some(ControlEvent::Toggle),
        MediaControlEvent::Next => Some(ControlEvent::Next),
        MediaControlEvent::Previous => Some(ControlEvent::Previous),
        MediaControlEvent::Stop => Some(ControlEvent::Stop),
        MediaControlEvent::Seek(SeekDirection::Forward) => {
            Some(ControlEvent::Seek(DEFAULT_SEEK_STEP_MS))
        }
        MediaControlEvent::Seek(SeekDirection::Backward) => {
            Some(ControlEvent::Seek(-DEFAULT_SEEK_STEP_MS))
        }
        MediaControlEvent::SeekBy(dir, dur) => {
            let ms = dur.as_millis().min(i64::MAX as u128) as i64;
            let signed = match dir {
                SeekDirection::Forward => ms,
                SeekDirection::Backward => -ms,
            };
            Some(ControlEvent::Seek(signed))
        }
        MediaControlEvent::SetPosition(MediaPosition(dur)) => {
            let ms = dur.as_millis().min(u64::MAX as u128) as u64;
            Some(ControlEvent::SetPosition(ms))
        }
        MediaControlEvent::SetVolume(vol) => normalize_volume(vol).map(ControlEvent::SetVolume),
        MediaControlEvent::Raise => Some(ControlEvent::Raise),
        MediaControlEvent::Quit => Some(ControlEvent::Quit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_matches_wrenn_identity() {
        let cfg = Config::default();
        assert_eq!(cfg.dbus_name, "wrenn");
        assert_eq!(cfg.display_name, "Wrenn");
        assert_eq!(cfg.desktop_entry.as_deref(), Some("dev.wrenn.Wrenn"));
    }

    #[test]
    fn covers_on_windows_are_plain_paths() {
        assert_eq!(
            windows_cover_url(Path::new(r"C:\My Music\é.jpg")),
            r"file://C:\My Music\é.jpg"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_missing_window_is_an_error_on_windows() {
        let controls = MediaControls::new(Config::default(), |_| {});
        assert!(matches!(controls, Err(Error::NoWindow)));
    }

    #[cfg(windows)]
    #[test]
    fn path_to_file_url_keeps_the_drive() {
        assert_eq!(
            path_to_file_url(Path::new(r"C:\My Music\café #1.jpg")).as_deref(),
            Some("file:///C:/My%20Music/caf%C3%A9%20%231.jpg")
        );
        assert_eq!(path_to_file_url(Path::new(r"relative\cover.jpg")), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn path_to_file_url_encodes_special_and_utf8_characters() {
        assert_eq!(
            path_to_file_url(Path::new("/home/user/.cache/wrenn/covers/ab12.jpg")).as_deref(),
            Some("file:///home/user/.cache/wrenn/covers/ab12.jpg")
        );
        assert_eq!(
            path_to_file_url(Path::new("/tmp/My Music/café #1?100%.jpg")).as_deref(),
            Some("file:///tmp/My%20Music/caf%C3%A9%20%231%3F100%25.jpg")
        );
        assert_eq!(path_to_file_url(Path::new("relative/cover.jpg")), None);
        assert_eq!(path_to_file_url(Path::new("")), None);
    }

    #[test]
    fn clamp_duration_ms_stays_within_mpris_i64_microseconds() {
        assert_eq!(clamp_duration_ms(0), Duration::ZERO);
        assert_eq!(clamp_duration_ms(214_500), Duration::from_millis(214_500));

        let huge = clamp_duration_ms(u64::MAX);
        assert!(i64::try_from(huge.as_micros()).is_ok());
    }

    #[test]
    fn playback_mapping_preserves_status_and_position() {
        assert_eq!(
            to_souvlaki_playback(Playback::Playing {
                position_ms: 86_000
            }),
            MediaPlayback::Playing {
                progress: Some(MediaPosition(Duration::from_secs(86))),
            }
        );
        assert_eq!(
            to_souvlaki_playback(Playback::Paused { position_ms: 1_250 }),
            MediaPlayback::Paused {
                progress: Some(MediaPosition(Duration::from_millis(1_250))),
            }
        );
        assert_eq!(
            to_souvlaki_playback(Playback::Stopped),
            MediaPlayback::Stopped
        );
    }

    #[test]
    fn control_event_mapping_handles_all_transport_seek_volume_and_lifecycle_events() {
        assert_eq!(
            map_control_event(MediaControlEvent::Play),
            Some(ControlEvent::Play)
        );
        assert_eq!(
            map_control_event(MediaControlEvent::Pause),
            Some(ControlEvent::Pause)
        );
        assert_eq!(
            map_control_event(MediaControlEvent::Toggle),
            Some(ControlEvent::Toggle)
        );
        assert_eq!(
            map_control_event(MediaControlEvent::Next),
            Some(ControlEvent::Next)
        );
        assert_eq!(
            map_control_event(MediaControlEvent::Previous),
            Some(ControlEvent::Previous)
        );
        assert_eq!(
            map_control_event(MediaControlEvent::Stop),
            Some(ControlEvent::Stop)
        );
        assert_eq!(
            map_control_event(MediaControlEvent::Seek(SeekDirection::Forward)),
            Some(ControlEvent::Seek(DEFAULT_SEEK_STEP_MS))
        );
        assert_eq!(
            map_control_event(MediaControlEvent::Seek(SeekDirection::Backward)),
            Some(ControlEvent::Seek(-DEFAULT_SEEK_STEP_MS))
        );
        assert_eq!(
            map_control_event(MediaControlEvent::SeekBy(
                SeekDirection::Forward,
                Duration::from_millis(10_500)
            )),
            Some(ControlEvent::Seek(10_500))
        );
        assert_eq!(
            map_control_event(MediaControlEvent::SeekBy(
                SeekDirection::Backward,
                Duration::from_secs(7)
            )),
            Some(ControlEvent::Seek(-7_000))
        );
        assert_eq!(
            map_control_event(MediaControlEvent::SetPosition(MediaPosition(
                Duration::from_millis(42_123)
            ))),
            Some(ControlEvent::SetPosition(42_123))
        );
        assert_eq!(
            map_control_event(MediaControlEvent::SetVolume(0.75)),
            Some(ControlEvent::SetVolume(0.75))
        );
        assert_eq!(
            map_control_event(MediaControlEvent::SetVolume(-0.2)),
            Some(ControlEvent::SetVolume(0.0))
        );
        assert_eq!(
            map_control_event(MediaControlEvent::SetVolume(1.8)),
            Some(ControlEvent::SetVolume(1.0))
        );
        assert_eq!(
            map_control_event(MediaControlEvent::SetVolume(f64::NAN)),
            None
        );
        assert_eq!(
            map_control_event(MediaControlEvent::SetVolume(f64::INFINITY)),
            None
        );
        assert_eq!(
            map_control_event(MediaControlEvent::Raise),
            Some(ControlEvent::Raise)
        );
        assert_eq!(
            map_control_event(MediaControlEvent::Quit),
            Some(ControlEvent::Quit)
        );
        assert_eq!(
            map_control_event(MediaControlEvent::OpenUri("file:///tmp/a.flac".into())),
            None
        );
        assert_eq!(map_control_event(MediaControlEvent::SetShuffle(true)), None);
    }

    #[test]
    fn normalize_text_drops_empty_strings() {
        assert_eq!(normalize_text(None), None);
        assert_eq!(normalize_text(Some("")), None);
        assert_eq!(normalize_text(Some("Paper Boats")), Some("Paper Boats"));
    }
}
