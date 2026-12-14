//! Duration formatting helpers.

/// Formats a duration in milliseconds as `M:SS` (under one hour) or `H:MM:SS` (one hour or more).
///
/// Sub-second milliseconds are truncated toward zero.
///
/// # Examples
///
/// ```
/// use wrenn_core::format_duration;
///
/// assert_eq!(format_duration(0), "0:00");
/// assert_eq!(format_duration(187_000), "3:07");
/// assert_eq!(format_duration(3_723_000), "1:02:03");
/// ```
pub fn format_duration(ms: u64) -> String {
    let total_secs = ms / 1000;
    let hours = total_secs / 3600;
    let minutes = (total_secs % 3600) / 60;
    let seconds = total_secs % 60;

    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::format_duration;

    #[test]
    fn formats_seconds_and_minutes() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(999), "0:00");
        assert_eq!(format_duration(1_000), "0:01");
        assert_eq!(format_duration(59_999), "0:59");
        assert_eq!(format_duration(60_000), "1:00");
        assert_eq!(format_duration(187_000), "3:07");
        assert_eq!(format_duration(3_599_000), "59:59");
    }

    #[test]
    fn formats_hours() {
        assert_eq!(format_duration(3_600_000), "1:00:00");
        assert_eq!(format_duration(3_723_000), "1:02:03");
        assert_eq!(format_duration(36_000_000), "10:00:00");
    }
}
