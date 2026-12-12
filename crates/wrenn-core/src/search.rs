//! Fast in-memory search index with case and diacritics folding.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::model::Track;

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
        let mut buf = String::with_capacity(estimated_bytes);
        let mut offsets = Vec::with_capacity(tracks.len() + 1);
        offsets.push(0);

        for track in tracks {
            push_folded(&track.title, &mut buf);
            buf.push('\0');
            push_folded(&track.artist, &mut buf);
            buf.push('\0');
            push_folded(&track.album, &mut buf);
            offsets.push(buf.len());
        }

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
    let mut out = String::with_capacity(input.len());
    push_folded(input, &mut out);
    out
}

fn push_folded(input: &str, out: &mut String) {
    if input.is_ascii() {
        out.extend(input.bytes().map(|b| b.to_ascii_lowercase() as char));
        return;
    }

    for ch in input.nfd() {
        if is_combining_mark(ch) {
            continue;
        }
        for lower in ch.to_lowercase() {
            match lower {
                'ø' => out.push('o'),
                'ł' => out.push('l'),
                'đ' => out.push('d'),
                'ß' => out.push_str("ss"),
                'æ' => out.push_str("ae"),
                'œ' => out.push_str("oe"),
                c => out.push(c),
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
