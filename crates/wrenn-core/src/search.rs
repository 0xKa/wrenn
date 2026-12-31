//! Fast in-memory search index with case and diacritics folding, plus zero-allocation track
//! sorting helpers.

use std::cmp::Ordering;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::model::Track;

/// Track table columns supported by [`sort_track_indices`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackSortColumn {
    Number,
    Title,
    Artist,
    Album,
    Duration,
}

/// Zero-allocation case-insensitive string comparison matching `a.to_lowercase().cmp(&b.to_lowercase())`
/// without heap-allocating per comparison.
pub fn cmp_ignore_case(a: &str, b: &str) -> Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let min_len = ab.len().min(bb.len());
    let mut i = 0;
    while i < min_len {
        let ca = ab[i];
        let cb = bb[i];
        if ca < 0x80 && cb < 0x80 {
            let la = ca.to_ascii_lowercase();
            let lb = cb.to_ascii_lowercase();
            if la != lb {
                return la.cmp(&lb);
            }
            i += 1;
        } else {
            // Fall back to Unicode lowercase iterator from the first non-ASCII byte (safe because
            // all preceding bytes were < 0x80, so `i` is guaranteed to lie on a UTF-8 boundary).
            return a[i..]
                .chars()
                .flat_map(char::to_lowercase)
                .cmp(b[i..].chars().flat_map(char::to_lowercase));
        }
    }
    ab.len().cmp(&bb.len())
}

/// Appends the Unicode lowercase form of `s` into `out` (fast byte loop for ASCII).
#[inline]
fn push_lowercased(s: &str, out: &mut Vec<u8>) {
    if s.is_ascii() {
        out.extend(s.bytes().map(|b| b.to_ascii_lowercase()));
        return;
    }
    let mut utf8 = [0u8; 4];
    for ch in s.chars() {
        if ch.is_ascii() {
            out.push((ch as u8).to_ascii_lowercase());
        } else {
            for lower in ch.to_lowercase() {
                out.extend_from_slice(lower.encode_utf8(&mut utf8).as_bytes());
            }
        }
    }
}

fn sort_by_string_key(
    tracks: &[Track],
    rows: &mut [usize],
    descending: bool,
    field: impl Fn(&Track) -> &str,
) {
    if rows.len() <= 1 {
        return;
    }

    // Pack lowercased keys into a single contiguous byte buffer once (O(n)) so comparisons are
    // cache-friendly slice `memcmp`s with zero per-comparison allocations or Unicode re-folding.
    let estimated: usize = rows.iter().map(|&idx| field(&tracks[idx]).len()).sum();
    let mut buf = Vec::with_capacity(estimated);
    let mut keyed: Vec<(u32, u32, usize)> = Vec::with_capacity(rows.len());

    for &idx in rows.iter() {
        let start = buf.len() as u32;
        push_lowercased(field(&tracks[idx]), &mut buf);
        let end = buf.len() as u32;
        keyed.push((start, end, idx));
    }

    let bytes = buf.as_slice();
    keyed.sort_by(|&(sa, ea, _), &(sb, eb, _)| {
        let ord = bytes[sa as usize..ea as usize].cmp(&bytes[sb as usize..eb as usize]);
        if descending { ord.reverse() } else { ord }
    });

    for (dst, (_, _, idx)) in rows.iter_mut().zip(keyed) {
        *dst = idx;
    }
}

/// Sorts `rows` (indices into `tracks`) by `col` in ascending or descending order without
/// allocating temporary strings per comparison.
pub fn sort_track_indices(
    tracks: &[Track],
    rows: &mut [usize],
    col: TrackSortColumn,
    descending: bool,
) {
    let apply = |ord: Ordering| if descending { ord.reverse() } else { ord };
    match col {
        TrackSortColumn::Number => rows.sort_by(|&a, &b| {
            let ka = (
                tracks[a].disc_no.unwrap_or(1),
                tracks[a].track_no.unwrap_or(u32::MAX),
                a,
            );
            let kb = (
                tracks[b].disc_no.unwrap_or(1),
                tracks[b].track_no.unwrap_or(u32::MAX),
                b,
            );
            apply(ka.cmp(&kb))
        }),
        TrackSortColumn::Title => sort_by_string_key(tracks, rows, descending, |t| &t.title),
        TrackSortColumn::Artist => sort_by_string_key(tracks, rows, descending, |t| &t.artist),
        TrackSortColumn::Album => sort_by_string_key(tracks, rows, descending, |t| &t.album),
        TrackSortColumn::Duration => {
            rows.sort_by(|&a, &b| apply(tracks[a].duration_ms.cmp(&tracks[b].duration_ms)));
        }
    }
}

/// In-memory substring filter over a slice of [`Track`]s.
///
/// Stores a single contiguous lowercased, diacritics-folded buffer for cache-friendly filtering
/// across 10k+ tracks.
#[derive(Debug, Clone)]
pub struct SearchIndex {
    buf: String,
    /// Byte offsets into `buf`: entry `i` occupies `offsets[i]..offsets[i + 1]`.
    offsets: Vec<usize>,
}

impl SearchIndex {
    /// Builds a search index over `tracks` using each track's title, artist, and album.
    pub fn new(tracks: &[Track]) -> Self {
        let estimated_bytes: usize = tracks
            .iter()
            .map(|t| t.title.len() + t.artist.len() + t.album.len() + 2)
            .sum();
        let mut bytes = Vec::with_capacity(estimated_bytes);
        let mut offsets = Vec::with_capacity(tracks.len() + 1);
        offsets.push(0);

        for track in tracks {
            push_folded_bytes(&track.title, &mut bytes);
            bytes.push(0);
            push_folded_bytes(&track.artist, &mut bytes);
            bytes.push(0);
            push_folded_bytes(&track.album, &mut bytes);
            offsets.push(bytes.len());
        }

        // All pushed data is either ASCII bytes or valid UTF-8 from `push_folded`.
        let buf = String::from_utf8(bytes).expect("folded search buffer is valid UTF-8");
        Self { buf, offsets }
    }

    /// Returns the number of indexed tracks.
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    /// Returns `true` when the index contains no tracks.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the indices of all tracks matching every whitespace-separated token in `query`.
    ///
    /// Matching is case-insensitive and diacritics-insensitive. An empty or whitespace-only query
    /// returns every index in order.
    pub fn filter(&self, query: &str) -> Vec<usize> {
        let len = self.len();
        if query.trim().is_empty() {
            return (0..len).collect();
        }

        let folded = fold_for_search(query);
        let tokens: Vec<&str> = folded.split_whitespace().collect();
        if tokens.is_empty() {
            return (0..len).collect();
        }

        let mut matches = Vec::new();
        if tokens.len() == 1 {
            let needle = tokens[0];
            for (idx, window) in self.offsets.windows(2).enumerate() {
                if self.buf[window[0]..window[1]].contains(needle) {
                    matches.push(idx);
                }
            }
        } else {
            for (idx, window) in self.offsets.windows(2).enumerate() {
                let haystack = &self.buf[window[0]..window[1]];
                if tokens.iter().all(|&tok| haystack.contains(tok)) {
                    matches.push(idx);
                }
            }
        }
        matches
    }
}

/// Folds `input` to lowercase with combining diacritical marks stripped.
pub fn fold_for_search(input: &str) -> String {
    let mut bytes = Vec::with_capacity(input.len());
    push_folded_bytes(input, &mut bytes);
    String::from_utf8(bytes).expect("folded search string is valid UTF-8")
}

fn push_folded_bytes(input: &str, out: &mut Vec<u8>) {
    if input.is_ascii() {
        out.extend(input.bytes().map(|b| b.to_ascii_lowercase()));
        return;
    }

    let mut utf8_buf = [0u8; 4];
    for ch in input.nfd() {
        if is_combining_mark(ch) {
            continue;
        }
        for lower in ch.to_lowercase() {
            match lower {
                'ø' => out.push(b'o'),
                'ł' => out.push(b'l'),
                'đ' => out.push(b'd'),
                'ß' => out.extend_from_slice(b"ss"),
                'æ' => out.extend_from_slice(b"ae"),
                'œ' => out.extend_from_slice(b"oe"),
                c => out.extend_from_slice(c.encode_utf8(&mut utf8_buf).as_bytes()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Instant;

    use crate::model::TrackId;

    use super::*;

    fn make_track(id: i64, title: &str, artist: &str, album: &str) -> Track {
        Track {
            id: TrackId(id),
            path: PathBuf::from(format!("/music/{id}.flac")),
            title: title.to_owned(),
            tag_title: title.to_owned(),
            artist: artist.to_owned(),
            album: album.to_owned(),
            album_artist: artist.to_owned(),
            track_no: None,
            disc_no: None,
            year: None,
            genre: None,
            duration_ms: 180_000,
            file_size: 1024,
            mtime: 0,
            cover: None,
            mbid: None,
        }
    }

    #[test]
    fn cmp_ignore_case_matches_to_lowercase_for_ascii_and_unicode() {
        let pairs = [
            ("alpha", "Beta"),
            ("Beta", "alpha"),
            ("Harbor", "harbor"),
            ("Café", "café"),
            ("Ágætis", "ágætis"),
            ("Björk", "björk"),
            ("short", "shorter"),
            ("ß", "SS"),
        ];
        for (a, b) in pairs {
            assert_eq!(
                cmp_ignore_case(a, b),
                a.to_lowercase().cmp(&b.to_lowercase()),
                "mismatch comparing {a:?} vs {b:?}"
            );
        }
    }

    #[test]
    fn folds_case_and_diacritics() {
        assert_eq!(fold_for_search("Café Del Mar"), "cafe del mar");
        assert_eq!(fold_for_search("Björk"), "bjork");
        assert_eq!(fold_for_search("Sigur Rós"), "sigur ros");
        assert_eq!(fold_for_search("Röyksopp"), "royksopp");
        assert_eq!(fold_for_search("Søren Łódź"), "soren lodz");
    }

    #[test]
    fn filters_by_tokens_across_fields_with_diacritics_folding() {
        let tracks = vec![
            make_track(1, "Café", "Björk & Friends", "Morning Songs"),
            make_track(2, "Sunrise", "The Wrens", "Morning Songs"),
            make_track(3, "Svefn-g-englar", "Sigur Rós", "Ágætis byrjun"),
            make_track(4, "Foo", "Bar", "Baz"),
        ];

        let index = SearchIndex::new(&tracks);
        assert_eq!(index.len(), 4);
        assert!(!index.is_empty());

        // Empty / whitespace query matches everything in order.
        assert_eq!(index.filter(""), vec![0, 1, 2, 3]);
        assert_eq!(index.filter("   \t  "), vec![0, 1, 2, 3]);

        // Diacritic-insensitive matching both ways.
        assert_eq!(index.filter("cafe bjork"), vec![0]);
        assert_eq!(index.filter("CAFÉ"), vec![0]);
        assert_eq!(index.filter("sigur ros agaetis"), vec![2]);

        // Multi-token across album + artist narrows results.
        assert_eq!(index.filter("morning"), vec![0, 1]);
        assert_eq!(index.filter("morning wrens"), vec![1]);

        // Tokens cannot bridge across field boundaries ("Foo" + "Bar" != "foobar").
        assert!(index.filter("foobar").is_empty());
        assert_eq!(index.filter("foo bar"), vec![3]);

        // No match.
        assert!(index.filter("nonexistent").is_empty());
    }

    #[test]
    #[ignore = "timing benchmark; run with `cargo test -p wrenn-core --release -- --ignored --nocapture`"]
    fn filters_10k_tracks_under_5ms_in_release() {
        let tracks: Vec<Track> = (0..10_000)
            .map(|i| {
                make_track(
                    i,
                    &format!("Track Café Number {i}"),
                    &format!("Artist Björk {}", i % 250),
                    &format!("Album Sigur Rós {}", i % 500),
                )
            })
            .collect();

        let index = SearchIndex::new(&tracks);
        // Warm up once, then measure.
        let _ = index.filter("cafe bjork 42");

        let started = Instant::now();
        let hits = index.filter("cafe bjork 42");
        let elapsed = started.elapsed();

        assert!(!hits.is_empty());
        eprintln!(
            "SearchIndex::filter over 10k tracks returned {} hits in {:?}",
            hits.len(),
            elapsed
        );
        assert!(
            elapsed.as_millis() < 5,
            "expected filter over 10k tracks under 5ms, took {elapsed:?}"
        );
    }
}
