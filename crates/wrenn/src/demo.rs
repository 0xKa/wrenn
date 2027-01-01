//! Deterministic demo library generator (~10,000 tracks, 800 albums, 150 artists, 3 playlists).
//!
//! Performs no file I/O and uses a fixed seed so snapshots, scripts, and tests are reproducible.

use std::collections::HashMap;
use std::path::PathBuf;

use rune::Color;
use wrenn_core::{Album, AlbumId, Artist, Playlist, PlaylistEntry, PlaylistId, Track, TrackId};

/// Generated demo library payload passed into `State::with_library`.
pub struct DemoLibrary {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub playlists: Vec<Playlist>,
    pub playlist_entries: HashMap<PlaylistId, Vec<PlaylistEntry>>,
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }
}

/// Showcase tracks matching the desktop reference mockup so the default view reads naturally.
const SHOWCASE_TRACKS: &[(&str, &str, &str, u64, i32)] = &[
    (
        "Northern Lights",
        "Aurelia Vance",
        "Polar Hours",
        252_000,
        2023,
    ),
    ("Paper Boats", "The Lanterns", "Harbor", 227_000, 2022),
    ("Slow Orbit", "Mika Rhee", "Satellites", 303_000, 2024),
    ("Field Notes", "Owen Hart", "Field Notes", 178_000, 2021),
    ("Copper Sky", "Delta Rose", "Copper Sky", 271_000, 2023),
    (
        "Wrenfield Road",
        "Sam Ashby",
        "Country Miles",
        202_000,
        2020,
    ),
    ("Glasshouse", "Nora Lind", "Glasshouse", 235_000, 2022),
    ("Low Tide", "The Lanterns", "Harbor", 280_000, 2022),
    ("Afterglow", "Aurelia Vance", "Polar Hours", 196_000, 2023),
    ("Hollow Pines", "Owen Hart", "Field Notes", 245_000, 2021),
    ("Static Bloom", "Kite Theory", "Static Bloom", 678_000, 2024),
    ("Morning Rain", "Mika Rhee", "Satellites", 288_000, 2024),
    ("Velvet Hours", "Delta Rose", "Copper Sky", 208_000, 2023),
    (
        "Signal Fire Across the Northern Ridge at Half Past Midnight (Extended Tape Mix)",
        "Kite Theory",
        "Static Bloom",
        312_000,
        2024,
    ),
    ("Small Hours", "Nora Lind", "Glasshouse", 164_000, 2022),
    ("Ember", "Sam Ashby", "Country Miles", 238_000, 2020),
    ("Lighthouse", "The Lanterns", "Harbor", 259_000, 2022),
    ("Echo Valley", "Owen Hart", "Field Notes", 213_000, 2021),
    ("Drift", "Aurelia Vance", "Polar Hours", 361_000, 2023),
    ("Kites", "Kite Theory", "Static Bloom", 191_000, 2024),
];

const SHOWCASE_ARTISTS: &[&str] = &[
    "Aurelia Vance",
    "The Lanterns",
    "Mika Rhee",
    "Owen Hart",
    "Delta Rose",
    "Sam Ashby",
    "Nora Lind",
    "Kite Theory",
    "Sigur Rós",
    "Björk & Friends",
    "Søren Lind",
    "Café del Norte",
];

const SHOWCASE_ALBUMS: &[(&str, &str, i32)] = &[
    ("Polar Hours", "Aurelia Vance", 2023),
    ("Harbor", "The Lanterns", 2022),
    ("Satellites", "Mika Rhee", 2024),
    ("Field Notes", "Owen Hart", 2021),
    ("Copper Sky", "Delta Rose", 2023),
    ("Country Miles", "Sam Ashby", 2020),
    ("Glasshouse", "Nora Lind", 2022),
    ("Static Bloom", "Kite Theory", 2024),
    ("Ágætis byrjun", "Sigur Rós", 1999),
    (
        "The Collected Late-Night Recordings from the Northern Observatory",
        "Aurelia Vance",
        2024,
    ),
];

const ARTIST_FIRST: &[&str] = &[
    "Alder", "Bram", "Clara", "Dorian", "Elise", "Finn", "Greta", "Harlan", "Iris", "Jonah",
    "Klara", "Linus", "Maren", "Nils", "Orla", "Petra", "Quinn", "Rowan", "Sable", "Tomas", "Una",
    "Vesper", "Willa", "Yael", "Zora", "Cedar", "Juniper", "Linden", "Moss", "Reed",
];

const ARTIST_LAST: &[&str] = &[
    "Ashby",
    "Berg",
    "Cove",
    "Dahl",
    "Elliot",
    "Farrow",
    "Gale",
    "Holm",
    "Ivers",
    "Kerr",
    "Lark",
    "Mercer",
    "Nolan",
    "Olsen",
    "Pike",
    "Quill",
    "Ridge",
    "Sloane",
    "Thorn",
    "Vale",
    "Ward",
    "Wren",
    "York",
    "Quartet",
    "Ensemble",
    "Collective",
    "Trio",
    "Club",
    "Coast",
    "Lines",
];

const ADJECTIVES: &[&str] = &[
    "Amber", "Quiet", "Silver", "Faded", "Distant", "Velvet", "Hollow", "Northern", "Paper",
    "Glass", "Warm", "Low", "High", "Winter", "Autumn", "Salt", "Copper", "Small", "Still",
    "Golden", "Pale", "Soft", "Midnight", "Morning", "Open", "Slow", "Cedar", "Harbor", "Bright",
    "Foggy",
];

const NOUNS: &[&str] = &[
    "Harbor", "Lights", "Orbit", "Notes", "Sky", "Miles", "Tide", "Pines", "Bloom", "Rain",
    "Hours", "Fire", "Ember", "Valley", "Drift", "Kites", "Lantern", "Window", "Meadow", "Shore",
    "Canyon", "Bridge", "Station", "Garden", "Letters", "Shadows", "Compass", "Threads", "Echoes",
    "Waves", "Bells", "Maps", "Fields", "Frames", "Rivers", "Sparks",
];

const GENRES: &[&str] = &[
    "Ambient",
    "Indie Folk",
    "Post-Rock",
    "Chamber Pop",
    "Electronic",
    "Modern Classical",
    "Dream Pop",
    "Acoustic",
];

/// Builds the deterministic 10,000-track demo library.
pub fn generate() -> DemoLibrary {
    let mut rng = Rng::new(0x5752_454E_4E5F_4445);

    // 1. Build 150 unique artists.
    let mut artist_names: Vec<String> = SHOWCASE_ARTISTS.iter().map(|s| (*s).to_owned()).collect();
    let mut a_idx = 0usize;
    while artist_names.len() < 150 {
        let f = ARTIST_FIRST[a_idx % ARTIST_FIRST.len()];
        let l = ARTIST_LAST[(a_idx / ARTIST_FIRST.len() + a_idx * 7) % ARTIST_LAST.len()];
        let candidate = if a_idx.is_multiple_of(5) {
            format!("The {f} {l}")
        } else {
            format!("{f} {l}")
        };
        if !artist_names.contains(&candidate) {
            artist_names.push(candidate);
        }
        a_idx += 1;
    }

    // 2. Build 800 unique (album_title, album_artist) specs.
    let mut album_specs: Vec<(String, String, i32)> = SHOWCASE_ALBUMS
        .iter()
        .map(|(t, a, y)| ((*t).to_owned(), (*a).to_owned(), *y))
        .collect();
    let mut alb_counter = 0usize;
    while album_specs.len() < 800 {
        let artist = artist_names[alb_counter % artist_names.len()].clone();
        let adj = ADJECTIVES[(alb_counter * 3 + rng.usize(ADJECTIVES.len())) % ADJECTIVES.len()];
        let noun = NOUNS[(alb_counter * 5 + rng.usize(NOUNS.len())) % NOUNS.len()];
        let suffix = if alb_counter > 300 {
            format!(" Vol. {}", (alb_counter % 9) + 1)
        } else {
            String::new()
        };
        let title = if alb_counter % 73 == 19 {
            format!("{adj} {noun} — Variations for Tape, Piano, and Distant Brass{suffix}")
        } else {
            format!("{adj} {noun}{suffix}")
        };
        let year = 1994 + (alb_counter % 32) as i32;
        if !album_specs
            .iter()
            .any(|(t, a, _)| t == &title && a == &artist)
        {
            album_specs.push((title, artist, year));
        }
        alb_counter += 1;
    }

    // Track next track_no per album so showcase tracks and generated tracks stay cleanly numbered.
    let mut album_next_no: Vec<u32> = vec![1; album_specs.len()];
    let mut album_map: HashMap<(String, String), usize> = HashMap::with_capacity(album_specs.len());
    for (idx, (t, a, _)) in album_specs.iter().enumerate() {
        album_map.insert((t.clone(), a.clone()), idx);
    }

    // 3. Build 10,000 tracks, starting with the 20 showcase tracks.
    let total_tracks = 10_000usize;
    let mut tracks: Vec<Track> = Vec::with_capacity(total_tracks);
    let mut next_id: i64 = 1;

    for &(title, artist, album, duration_ms, year) in SHOWCASE_TRACKS {
        let a_i = album_map[&(album.to_owned(), artist.to_owned())];
        let track_no = album_next_no[a_i];
        album_next_no[a_i] += 1;
        let id = TrackId(next_id);
        next_id += 1;
        tracks.push(Track {
            id,
            path: PathBuf::from(format!("/demo/{artist}/{album}/{track_no:02}/{title}.flac")),
            title: title.to_owned(),
            tag_title: title.to_owned(),
            artist: artist.to_owned(),
            album: album.to_owned(),
            album_artist: artist.to_owned(),
            track_no: Some(track_no),
            disc_no: Some(1),
            year: Some(year),
            genre: Some("Indie Folk".to_owned()),
            duration_ms,
            file_size: 28_000_000,
            mtime: 1_700_000_000_000_000_000,
            cover: None,
            mbid: None,
        });
    }

    // Fill the remaining 9,980 tracks evenly across all 800 albums.
    let mut album_cursor = 0usize;
    while tracks.len() < total_tracks {
        let a_i = album_cursor % album_specs.len();
        album_cursor += 1;
        let (ref alb_title, ref alb_artist, year) = album_specs[a_i];
        let track_no = album_next_no[a_i];
        album_next_no[a_i] += 1;

        let adj = ADJECTIVES[rng.usize(ADJECTIVES.len())];
        let noun = NOUNS[rng.usize(NOUNS.len())];
        let title = if tracks.len() % 97 == 13 {
            format!("{adj} {noun} (Live Acoustic Session in the Old Paper Mill, Part {track_no})")
        } else if tracks.len().is_multiple_of(11) {
            format!("{noun} No. {track_no}")
        } else {
            format!("{adj} {noun}")
        };
        let duration_ms = (125 + (rng.next_u64() % 290)) * 1000;
        let genre = GENRES[a_i % GENRES.len()].to_owned();
        let id = TrackId(next_id);
        next_id += 1;

        tracks.push(Track {
            id,
            path: PathBuf::from(format!(
                "/demo/{alb_artist}/{alb_title}/{track_no:02}/{title}.flac"
            )),
            tag_title: title.clone(),
            title,
            artist: alb_artist.clone(),
            album: alb_title.clone(),
            album_artist: alb_artist.clone(),
            track_no: Some(track_no),
            disc_no: Some(if track_no > 12 { 2 } else { 1 }),
            year: Some(year),
            genre: Some(genre),
            duration_ms,
            file_size: 24_000_000 + (rng.next_u64() % 18_000_000),
            mtime: 1_700_000_000_000_000_000,
            cover: None,
            mbid: None,
        });
    }

    // 4. Aggregate Albums and Artists to match `wrenn-core`'s exact model.
    let mut album_counts = vec![0u32; album_specs.len()];
    let mut album_durs = vec![0u64; album_specs.len()];
    let mut artist_track_counts: HashMap<String, u32> = HashMap::new();
    let mut artist_album_counts: HashMap<String, u32> = HashMap::new();

    for tr in &tracks {
        if let Some(&a_i) = album_map.get(&(tr.album.clone(), tr.album_artist.clone())) {
            album_counts[a_i] += 1;
            album_durs[a_i] = album_durs[a_i].saturating_add(tr.duration_ms);
        }
        *artist_track_counts.entry(tr.artist.clone()).or_insert(0) += 1;
    }

    let albums: Vec<Album> = album_specs
        .iter()
        .enumerate()
        .map(|(i, (title, artist, year))| {
            *artist_album_counts.entry(artist.clone()).or_insert(0) += 1;
            Album {
                id: AlbumId((i + 1) as i64),
                title: title.clone(),
                album_artist: artist.clone(),
                year: Some(*year),
                track_count: album_counts[i],
                total_duration_ms: album_durs[i],
                cover: None,
            }
        })
        .collect();

    let mut artists: Vec<Artist> = artist_names
        .into_iter()
        .map(|name| Artist {
            album_count: artist_album_counts.get(&name).copied().unwrap_or(0),
            track_count: artist_track_counts.get(&name).copied().unwrap_or(0),
            name,
        })
        .collect();
    // Keep showcase artists first or sort alphabetically? Alphabetical is natural for an Artists tab.
    artists.sort_by_key(|a| a.name.to_lowercase());

    // 5. Build 3 playlists, with a couple of missing entries to exercise dimmed missing rows.
    let mut playlist_entries: HashMap<PlaylistId, Vec<PlaylistEntry>> = HashMap::new();

    let make_entry = |pos: u32, tr: &Track| PlaylistEntry {
        position: pos,
        track_id: Some(tr.id),
        path: tr.path.clone(),
        title: tr.title.clone(),
        tag_title: tr.tag_title.clone(),
        artist: tr.artist.clone(),
        album: tr.album.clone(),
        duration_ms: tr.duration_ms,
    };

    let mut pl1 = Vec::new();
    for (pos, &idx) in [1usize, 0, 2, 4, 6, 8, 10, 12, 14, 18].iter().enumerate() {
        pl1.push(make_entry(pos as u32, &tracks[idx]));
    }
    // Insert two missing entries (file deleted or unmounted drive).
    pl1.insert(
        3,
        PlaylistEntry {
            position: 3,
            track_id: None,
            path: PathBuf::from("/Volumes/Archive/Old Tape/04 - Paper Cranes.flac"),
            title: "Paper Cranes (Original Demo)".to_owned(),
            tag_title: "Paper Cranes (Original Demo)".to_owned(),
            artist: "The Lanterns".to_owned(),
            album: "Harbor B-Sides".to_owned(),
            duration_ms: 214_000,
        },
    );
    pl1.insert(
        7,
        PlaylistEntry {
            position: 7,
            track_id: None,
            path: PathBuf::from("/Volumes/Archive/Sketches/09 - Rain on Tin.ogg"),
            title: "Rain on Tin".to_owned(),
            tag_title: "Rain on Tin".to_owned(),
            artist: "Owen Hart".to_owned(),
            album: "Uncollected".to_owned(),
            duration_ms: 189_000,
        },
    );
    for (i, e) in pl1.iter_mut().enumerate() {
        e.position = i as u32;
    }

    let pl2: Vec<PlaylistEntry> = [1usize, 7, 16, 3, 9, 17, 5, 15, 0, 8, 18, 2, 11, 6]
        .iter()
        .enumerate()
        .map(|(i, &idx)| make_entry(i as u32, &tracks[idx]))
        .collect();

    let mut pl3: Vec<PlaylistEntry> = (20..44)
        .enumerate()
        .map(|(i, idx)| make_entry(i as u32, &tracks[idx]))
        .collect();
    pl3.push(PlaylistEntry {
        position: pl3.len() as u32,
        track_id: None,
        path: PathBuf::from("/music/removed/midnight-sketch.mp3"),
        title: "Midnight Sketch".to_owned(),
        tag_title: "Midnight Sketch".to_owned(),
        artist: "Nora Lind".to_owned(),
        album: "Glasshouse Outtakes".to_owned(),
        duration_ms: 205_000,
    });

    let p1 = PlaylistId(1);
    let p2 = PlaylistId(2);
    let p3 = PlaylistId(3);

    let playlists = vec![
        Playlist {
            id: p1,
            name: "Late Night Paper".to_owned(),
            created_at: 1_700_000_000,
            updated_at: 1_700_100_000,
            track_count: pl1.len() as u32,
        },
        Playlist {
            id: p2,
            name: "Harbor & Coast".to_owned(),
            created_at: 1_700_010_000,
            updated_at: 1_700_090_000,
            track_count: pl2.len() as u32,
        },
        Playlist {
            id: p3,
            name: "Quiet Focus".to_owned(),
            created_at: 1_700_020_000,
            updated_at: 1_700_080_000,
            track_count: pl3.len() as u32,
        },
    ];

    playlist_entries.insert(p1, pl1);
    playlist_entries.insert(p2, pl2);
    playlist_entries.insert(p3, pl3);

    DemoLibrary {
        tracks,
        albums,
        artists,
        playlists,
        playlist_entries,
    }
}

/// How loud a made-up song is along the way: a quiet start, two loud parts and an end that fades.
pub fn loudness() -> Vec<u8> {
    let mut rng = Rng::new(0x574F_4F44);
    (0..wrenn_audio::LOUDNESS_PARTS)
        .map(|i| {
            let at = i as f32 / wrenn_audio::LOUDNESS_PARTS as f32;
            let level = match at {
                _ if at < 0.08 => 0.25 + at * 3.0,
                _ if at < 0.32 => 0.62,
                _ if at < 0.50 => 0.90,
                _ if at < 0.62 => 0.50,
                _ if at < 0.90 => 0.95,
                _ => (1.0 - at) * 8.0,
            };
            let change = 0.72 + 0.28 * (rng.usize(100) as f32 / 100.0);
            (level * change * 255.0) as u8
        })
        .collect()
}

/// Deterministic placeholder gradient pair derived from `AlbumId`, matching `desktop.html`.
pub fn cover_gradient_colors(album_id: AlbumId) -> (Color, Color) {
    let idx = (album_id.0.saturating_sub(1)) as u64;
    let hue = ((idx.wrapping_mul(47).wrapping_add(20)) % 360) as f32;
    (
        hsl_to_srgb(hue, 0.45, 0.62),
        hsl_to_srgb((hue + 40.0) % 360.0, 0.50, 0.34),
    )
}

fn hsl_to_srgb(h: f32, s: f32, l: f32) -> Color {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h % 360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r1, g1, b1) = if hp < 1.0 {
        (c, x, 0.0)
    } else if hp < 2.0 {
        (x, c, 0.0)
    } else if hp < 3.0 {
        (0.0, c, x)
    } else if hp < 4.0 {
        (0.0, x, c)
    } else if hp < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c * 0.5;
    let to_u8 = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::srgb_u8(to_u8(r1), to_u8(g1), to_u8(b1))
}
