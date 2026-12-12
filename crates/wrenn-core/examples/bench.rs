#![forbid(unsafe_code)]
//! Performance benchmark harness for `wrenn-core`.
//!
//! Generates synthetic 10k- and 50k-track SQLite libraries (with 1,000 real 256×256 JPEG cover
//! thumbnails), times library loading, `SearchIndex` build/filter, and column sorting, and
//! generates real 0.2 s FLAC/MP3 audio files (via `ffmpeg` + `lofty`) under `tmp/bench/` to time
//! cold scans and unchanged rescans.
//!
//! Run via `scripts/bench` (or `nice -n 19 cargo run --release -p wrenn-core --example bench -j 4`).

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};
use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, TagExt};
use rusqlite::{Connection, params};
use wrenn_core::{Library, SearchIndex, Track, scan};

const DEFAULT_SCAN_FILES: usize = 2_000;
const COVER_COUNT: usize = 1_000;

const WORDS: &[&str] = &[
    "Harbor",
    "Lantern",
    "Northern",
    "Paper",
    "Orbit",
    "Velvet",
    "Copper",
    "Glasshouse",
    "Drift",
    "Afterglow",
    "Signal",
    "Ember",
    "Hollow",
    "Static",
    "Morning",
    "Valley",
    "Meadow",
    "Tide",
    "Echo",
    "Ridge",
    "Café",
    "Ágætis",
    "Søren",
    "Björk",
];

const ARTISTS: &[&str] = &[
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

struct Config {
    out_dir: PathBuf,
    run_core: bool,
    run_scan: bool,
    only_generate_db: bool,
    fresh: bool,
    scan_files: usize,
}

fn parse_args() -> Config {
    let mut cfg = Config {
        out_dir: PathBuf::from("tmp/bench"),
        run_core: true,
        run_scan: true,
        only_generate_db: false,
        fresh: false,
        scan_files: DEFAULT_SCAN_FILES,
    };

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => {
                if let Some(dir) = args.next() {
                    cfg.out_dir = PathBuf::from(dir);
                }
            }
            "--core-only" => {
                cfg.run_core = true;
                cfg.run_scan = false;
            }
            "--scan-only" => {
                cfg.run_core = false;
                cfg.run_scan = true;
            }
            "--only-generate-db" => {
                cfg.only_generate_db = true;
            }
            "--fresh" => {
                cfg.fresh = true;
            }
            "--scan-files" => {
                if let Some(n) = args.next().and_then(|s| s.parse::<usize>().ok()) {
                    cfg.scan_files = n.max(10);
                }
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }
    cfg
}

fn main() {
    let cfg = parse_args();
    fs::create_dir_all(&cfg.out_dir).expect("create bench output dir");

    println!("=== wrenn-core benchmark ===");
    println!("output dir: {}", cfg.out_dir.display());
    println!(
        "build: {}",
        if cfg!(debug_assertions) {
            "debug (use --release for timing)"
        } else {
            "release"
        }
    );

    if cfg.run_core || cfg.only_generate_db {
        let db_10k = cfg.out_dir.join("db-10k");
        let db_50k = cfg.out_dir.join("db-50k");

        ensure_synthetic_db(&db_10k, 10_000, 800, 200, 5, cfg.fresh);
        ensure_synthetic_db(&db_50k, 50_000, COVER_COUNT, 500, 10, cfg.fresh);

        if !cfg.only_generate_db {
            bench_db("10k", &db_10k.join("library.db"));
            bench_db("50k", &db_50k.join("library.db"));
        }
    }

    if cfg.run_scan && !cfg.only_generate_db {
        bench_scanner(&cfg.out_dir.join("scan-bench"), cfg.scan_files, cfg.fresh);
    }
}

/// Writes `count` deterministic 256×256 procedural JPEG covers into `covers_dir` if missing,
/// returning their content-hash IDs.
fn ensure_covers(covers_dir: &Path, count: usize, fresh: bool) -> Vec<String> {
    if fresh && covers_dir.exists() {
        let _ = fs::remove_dir_all(covers_dir);
    }
    fs::create_dir_all(covers_dir).expect("create covers dir");

    let mut ids = Vec::with_capacity(count);
    for i in 0..count {
        let id = format!("{i:064x}");
        let path = covers_dir.join(format!("{id}.jpg"));
        if !path.is_file() {
            write_procedural_jpeg(&path, 256, 256, i as u32, 82);
        }
        ids.push(id);
    }
    ids
}

fn write_procedural_jpeg(path: &Path, width: u32, height: u32, seed: u32, quality: u8) {
    let mut img = RgbImage::new(width, height);
    let r0 = ((seed.wrapping_mul(73) + 40) % 215) as u8;
    let g0 = ((seed.wrapping_mul(151) + 40) % 215) as u8;
    let b0 = ((seed.wrapping_mul(227) + 40) % 215) as u8;
    let r1 = ((seed.wrapping_mul(193) + 60) % 215) as u8;
    let g1 = ((seed.wrapping_mul(89) + 60) % 215) as u8;
    let b1 = ((seed.wrapping_mul(43) + 60) % 215) as u8;

    let denom = (width + height).max(1);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let t = (x + y) * 255 / denom;
        let inv = 255 - t;
        let stripe = if ((x / 16) ^ (y / 16)).is_multiple_of(2) {
            10u32
        } else {
            0
        };
        let r = ((u32::from(r0) * inv + u32::from(r1) * t) / 255 + stripe).min(255) as u8;
        let g = ((u32::from(g0) * inv + u32::from(g1) * t) / 255 + stripe).min(255) as u8;
        let b = ((u32::from(b0) * inv + u32::from(b1) * t) / 255 + stripe).min(255) as u8;
        *px = Rgb([r, g, b]);
    }

    let file = File::create(path).expect("create cover jpeg");
    let mut writer = BufWriter::new(file);
    let mut enc = JpegEncoder::new_with_quality(&mut writer, quality);
    enc.encode_image(&img).expect("encode cover jpeg");
}

fn ensure_synthetic_db(
    data_dir: &Path,
    track_count: usize,
    album_count: usize,
    artist_count: usize,
    playlist_count: usize,
    fresh: bool,
) {
    let db_path = data_dir.join("library.db");
    let covers_dir = data_dir.join("covers");
    let cover_ids = ensure_covers(&covers_dir, album_count, fresh);

    if !fresh
        && db_path.is_file()
        && let Ok(conn) = Connection::open(&db_path)
        && let Ok(existing) =
            conn.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get::<_, i64>(0))
        && existing as usize == track_count
    {
        return;
    }

    if db_path.exists() {
        let _ = fs::remove_file(&db_path);
        let _ = fs::remove_file(data_dir.join("library.db-wal"));
        let _ = fs::remove_file(data_dir.join("library.db-shm"));
    }

    let started = Instant::now();
    // Run official migrations first so the schema matches production exactly.
    let lib = Library::open(&db_path).expect("open/migrate synthetic library");
    drop(lib);

    let mut conn = Connection::open(&db_path).expect("reopen synthetic library");
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = OFF;",
    )
    .expect("pragmas");

    let tx = conn.transaction().expect("begin tx");
    {
        let mut ins_cover = tx
            .prepare("INSERT OR IGNORE INTO covers (id, width, height) VALUES (?1, 256, 256)")
            .expect("prepare cover");
        for cid in &cover_ids {
            ins_cover.execute(params![cid]).expect("insert cover");
        }
    }

    let mut artists = Vec::with_capacity(artist_count);
    for i in 0..artist_count {
        if i < ARTISTS.len() {
            artists.push(ARTISTS[i].to_owned());
        } else {
            let w1 = WORDS[i % WORDS.len()];
            let w2 = WORDS[(i * 7 + 3) % WORDS.len()];
            artists.push(format!("{w1} {w2} {i}"));
        }
    }

    let mut albums = Vec::with_capacity(album_count);
    {
        let mut ins_album = tx
            .prepare("INSERT INTO albums (title, album_artist) VALUES (?1, ?2) RETURNING id")
            .expect("prepare album");
        for a in 0..album_count {
            let artist = &artists[a % artists.len()];
            let w1 = WORDS[(a * 3 + 1) % WORDS.len()];
            let w2 = WORDS[(a * 11 + 5) % WORDS.len()];
            let title = format!("{w1} {w2} Vol. {}", a + 1);
            let id: i64 = ins_album
                .query_row(params![&title, artist], |r| r.get(0))
                .expect("insert album");
            albums.push((id, title, artist.clone(), cover_ids[a].clone()));
        }
    }

    let mut track_ids = Vec::with_capacity(track_count);
    {
        let mut ins_track = tx
            .prepare(
                "INSERT INTO tracks (
                     path, title, artist, album, album_artist, album_id,
                     track_no, disc_no, year, genre, duration_ms, file_size, mtime, cover_id, mbid
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, NULL)
                 RETURNING id",
            )
            .expect("prepare track");

        for i in 0..track_count {
            let (album_id, ref album_title, ref album_artist, ref cover_id) =
                albums[i % album_count];
            let track_no = (i / album_count + 1) as i64;
            let w1 = WORDS[(i * 5 + 2) % WORDS.len()];
            let w2 = WORDS[(i * 13 + 7) % WORDS.len()];
            let title = format!("{w1} {w2} Track {i}");
            let path = format!("/synthetic/music/a{album_id:04}/t{i:06}.flac");
            let year = 1995 + (i % 30) as i32;
            let duration_ms = 140_000 + ((i * 7919) % 240_000) as i64;
            let file_size = 12_000_000 + ((i * 4096) % 20_000_000) as i64;
            let tid: i64 = ins_track
                .query_row(
                    params![
                        path,
                        title,
                        album_artist,
                        album_title,
                        album_artist,
                        album_id,
                        track_no,
                        1i64,
                        year,
                        "Indie",
                        duration_ms,
                        file_size,
                        1_700_000_000_000_000_000i64,
                        cover_id,
                    ],
                    |r| r.get(0),
                )
                .expect("insert track");
            track_ids.push((
                tid,
                path,
                title,
                album_artist.clone(),
                album_title.clone(),
                duration_ms,
            ));
        }
    }

    {
        let mut ins_pl = tx
            .prepare(
                "INSERT INTO playlists (name, created_at, updated_at)
                 VALUES (?1, 1700000000, 1700000000) RETURNING id",
            )
            .expect("prepare playlist");
        let mut ins_entry = tx
            .prepare(
                "INSERT INTO playlist_entries
                     (playlist_id, position, track_id, path, title, artist, album, duration_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .expect("prepare playlist entry");
        for p in 0..playlist_count {
            let pid: i64 = ins_pl
                .query_row(params![format!("Synthetic Playlist {}", p + 1)], |r| {
                    r.get(0)
                })
                .expect("insert playlist");
            for pos in 0..50usize {
                let idx = (p * 97 + pos * 31) % track_ids.len();
                let (tid, ref path, ref title, ref artist, ref album, dur) = track_ids[idx];
                ins_entry
                    .execute(params![
                        pid, pos as i64, tid, path, title, artist, album, dur
                    ])
                    .expect("insert playlist entry");
            }
        }
    }

    tx.commit().expect("commit synthetic db");
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .expect("checkpoint");
    println!(
        "generated synthetic DB ({track_count} tracks, {album_count} albums/covers) in {}",
        fmt_dur(started.elapsed())
    );
}

fn median_of(runs: usize, mut f: impl FnMut()) -> Duration {
    f(); // warmup
    let mut times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t0 = Instant::now();
        f();
        times.push(t0.elapsed());
    }
    times.sort();
    times[runs / 2]
}

fn bench_db(label: &str, db_path: &Path) {
    println!(
        "\n--- Synthetic library: {label} ({}) ---",
        db_path.display()
    );

    let t_open = median_of(5, || {
        let _ = Library::open(db_path).expect("open db");
    });

    let lib = Library::open(db_path).expect("open db");
    let mut tracks = Vec::new();
    let t_tracks = median_of(5, || {
        tracks = lib.all_tracks().expect("all_tracks");
    });
    let mut albums = Vec::new();
    let t_albums = median_of(5, || {
        albums = lib.albums().expect("albums");
    });
    let mut artists = Vec::new();
    let t_artists = median_of(5, || {
        artists = lib.artists().expect("artists");
    });
    let mut playlists = Vec::new();
    let t_playlists = median_of(5, || {
        playlists = lib.playlists().expect("playlists");
        for pl in &playlists {
            let _ = lib.playlist_entries(pl.id).expect("playlist_entries");
        }
    });

    let mut search_index = SearchIndex::new(&[]);
    let t_search_new = median_of(5, || {
        search_index = SearchIndex::new(&tracks);
    });

    let mut hits_single = 0usize;
    let t_filter_single = median_of(5, || {
        hits_single = search_index.filter("harbor").len();
    });
    let mut hits_multi = 0usize;
    let t_filter_multi = median_of(5, || {
        hits_multi = search_index.filter("sigur ros").len();
    });
    let mut hits_diacritic = 0usize;
    let t_filter_diacritic = median_of(5, || {
        hits_diacritic = search_index.filter("café").len();
    });

    println!(
        "  counts: {} tracks, {} albums, {} artists, {} playlists",
        tracks.len(),
        albums.len(),
        artists.len(),
        playlists.len()
    );
    println!("  Library::open        : {}", fmt_dur(t_open));
    println!("  all_tracks           : {}", fmt_dur(t_tracks));
    println!("  albums               : {}", fmt_dur(t_albums));
    println!("  artists              : {}", fmt_dur(t_artists));
    println!("  playlists+entries    : {}", fmt_dur(t_playlists));
    println!("  SearchIndex::new     : {}", fmt_dur(t_search_new));
    println!(
        "  filter(\"harbor\")     : {} ({hits_single} hits)",
        fmt_dur(t_filter_single)
    );
    println!(
        "  filter(\"sigur ros\")  : {} ({hits_multi} hits)",
        fmt_dur(t_filter_multi)
    );
    println!(
        "  filter(\"café\")       : {} ({hits_diacritic} hits)",
        fmt_dur(t_filter_diacritic)
    );

    for col in ["num", "title", "artist", "album", "time"] {
        let base: Vec<usize> = (0..tracks.len()).collect();
        let t_sort = median_of(5, || {
            let mut rows = base.clone();
            sort_tracks_baseline(&tracks, &mut rows, col);
            std::hint::black_box(rows);
        });
        println!("  sort({col:<6})         : {}", fmt_dur(t_sort));
    }
}

/// Baseline sort mirroring `crates/wrenn/src/state.rs::State::recompute` before optimization.
fn sort_tracks_baseline(tracks: &[Track], rows: &mut [usize], col: &str) {
    match col {
        "num" => rows.sort_by(|&a, &b| {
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
            ka.cmp(&kb)
        }),
        "title" => rows.sort_by(|&a, &b| {
            tracks[a]
                .title
                .to_lowercase()
                .cmp(&tracks[b].title.to_lowercase())
        }),
        "artist" => rows.sort_by(|&a, &b| {
            tracks[a]
                .artist
                .to_lowercase()
                .cmp(&tracks[b].artist.to_lowercase())
        }),
        "album" => rows.sort_by(|&a, &b| {
            tracks[a]
                .album
                .to_lowercase()
                .cmp(&tracks[b].album.to_lowercase())
        }),
        "time" => rows.sort_by(|&a, &b| tracks[a].duration_ms.cmp(&tracks[b].duration_ms)),
        _ => {}
    }
}

fn bench_scanner(work_dir: &Path, file_count: usize, fresh: bool) {
    println!("\n--- Scanner benchmark ({file_count} real 0.2 s audio files) ---");
    let music_dir = work_dir.join("music");
    ensure_scan_corpus(&music_dir, file_count, fresh);

    let db_path = work_dir.join("scan-library.db");
    let covers_dir = work_dir.join("covers");
    if db_path.exists() {
        let _ = fs::remove_file(&db_path);
        let _ = fs::remove_file(work_dir.join("scan-library.db-wal"));
        let _ = fs::remove_file(work_dir.join("scan-library.db-shm"));
    }
    if covers_dir.exists() {
        let _ = fs::remove_dir_all(&covers_dir);
    }

    let mut lib = Library::open(&db_path).expect("open scan bench db");
    let roots = vec![music_dir];

    let mut cold_progress_calls = 0usize;
    let cold_report = scan(&roots, &mut lib, &covers_dir, |_| {
        cold_progress_calls += 1;
    })
    .expect("cold scan");
    let cold_rate = cold_report.added as f64 / cold_report.elapsed.as_secs_f64().max(1e-6);
    println!(
        "  cold scan            : {} ({} added, {} failed, {:.0} files/s, {} progress callbacks)",
        fmt_dur(cold_report.elapsed),
        cold_report.added,
        cold_report.failed,
        cold_rate,
        cold_progress_calls
    );

    let mut warm_times = Vec::with_capacity(3);
    let mut last_report = None;
    for _ in 0..3 {
        let report = scan(&roots, &mut lib, &covers_dir, |_| {}).expect("unchanged rescan");
        warm_times.push(report.elapsed);
        last_report = Some(report);
    }
    warm_times.sort();
    let warm_med = warm_times[1];
    let warm_rep = last_report.unwrap();
    let warm_rate = warm_rep.unchanged as f64 / warm_med.as_secs_f64().max(1e-6);
    println!(
        "  unchanged rescan     : {} ({} unchanged, {} updated, {} removed, {:.0} files/s)",
        fmt_dur(warm_med),
        warm_rep.unchanged,
        warm_rep.updated,
        warm_rep.removed,
        warm_rate
    );
}

fn ensure_scan_corpus(music_dir: &Path, file_count: usize, fresh: bool) {
    let marker = music_dir.join(".corpus-count");
    if !fresh
        && marker.is_file()
        && fs::read_to_string(&marker)
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            == Some(file_count)
    {
        return;
    }

    if music_dir.exists() {
        let _ = fs::remove_dir_all(music_dir);
    }
    fs::create_dir_all(music_dir).expect("create scan music dir");

    let started = Instant::now();
    let templates_dir = music_dir.join(".templates");
    fs::create_dir_all(&templates_dir).expect("create templates dir");
    let base_flac = templates_dir.join("base.flac");
    let base_mp3 = templates_dir.join("base.mp3");

    run_ffmpeg(&[
        "-y",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=0.2",
        "-ar",
        "44100",
        "-ac",
        "1",
        base_flac.to_str().unwrap(),
    ]);
    run_ffmpeg(&[
        "-y",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=523:duration=0.2",
        "-ar",
        "44100",
        "-ac",
        "1",
        "-b:a",
        "64k",
        base_mp3.to_str().unwrap(),
    ]);

    let flac_bytes = fs::read(&base_flac).expect("read base flac");
    let mp3_bytes = fs::read(&base_mp3).expect("read base mp3");

    let tracks_per_album = 10usize;
    let album_count = file_count.div_ceil(tracks_per_album);
    let mut written = 0usize;

    for album_idx in 0..album_count {
        let artist = ARTISTS[album_idx % ARTISTS.len()];
        let album_name = format!(
            "{} {} #{album_idx:03}",
            WORDS[album_idx % WORDS.len()],
            WORDS[(album_idx * 5 + 1) % WORDS.len()]
        );
        let album_dir = music_dir.join(format!("album-{album_idx:04}"));
        fs::create_dir_all(&album_dir).expect("create album dir");

        // Half the albums use a 512×512 folder cover.jpg; the other half embed a 512×512 JPEG
        // in each track so the scanner exercises both embedded and folder cover deduplication and
        // downscaling to <= 256 px.
        let use_embedded_cover = album_idx.is_multiple_of(2);
        let cover_path = album_dir.join("cover.jpg");
        write_procedural_jpeg(&cover_path, 512, 512, album_idx as u32 + 10_000, 80);
        let embedded_bytes = if use_embedded_cover {
            let bytes = fs::read(&cover_path).expect("read temp cover");
            let _ = fs::remove_file(&cover_path);
            Some(bytes)
        } else {
            None
        };

        for track_slot in 0..tracks_per_album {
            if written >= file_count {
                break;
            }
            let is_flac = written.is_multiple_of(2);
            let ext = if is_flac { "flac" } else { "mp3" };
            let file_path =
                album_dir.join(format!("{:02}-track-{written:04}.{ext}", track_slot + 1));
            fs::write(&file_path, if is_flac { &flac_bytes } else { &mp3_bytes })
                .expect("write audio file");

            let mut tagged = Probe::open(&file_path)
                .expect("probe file")
                .read()
                .expect("read base audio");
            let tag_type = tagged.primary_tag_type();
            let tag = match tagged.primary_tag_mut() {
                Some(t) => t,
                None => {
                    tagged.insert_tag(lofty::tag::Tag::new(tag_type));
                    tagged.primary_tag_mut().unwrap()
                }
            };
            tag.set_title(format!(
                "{} Track {written}",
                WORDS[(written * 3 + 2) % WORDS.len()]
            ));
            tag.set_artist(artist.to_owned());
            tag.set_album(album_name.clone());
            tag.set_track((track_slot + 1) as u32);
            tag.insert_text(ItemKey::Year, (2000 + (album_idx % 25)).to_string());
            if let Some(ref pic_bytes) = embedded_bytes {
                let pic = Picture::unchecked(pic_bytes.clone())
                    .pic_type(PictureType::CoverFront)
                    .mime_type(MimeType::Jpeg)
                    .build();
                tag.push_picture(pic);
            }
            tag.save_to_path(&file_path, WriteOptions::default())
                .expect("save audio tag");

            written += 1;
        }
    }

    let _ = fs::remove_dir_all(&templates_dir);
    fs::write(&marker, format!("{file_count}\n")).expect("write corpus marker");
    println!(
        "  generated {written} real audio files ({album_count} albums) in {}",
        fmt_dur(started.elapsed())
    );
}

fn run_ffmpeg(args: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(args)
        .status()
        .expect("spawn ffmpeg (is ffmpeg installed?)");
    assert!(status.success(), "ffmpeg failed with status {status}");
}

fn fmt_dur(d: Duration) -> String {
    let ms = d.as_secs_f64() * 1000.0;
    if ms >= 1000.0 {
        format!("{:.2} s ({:.1} ms)", d.as_secs_f64(), ms)
    } else if ms >= 1.0 {
        format!("{ms:.2} ms")
    } else {
        format!("{:.1} µs", ms * 1000.0)
    }
}
