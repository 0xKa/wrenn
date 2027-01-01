use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde_json::Value;
use wrenn_cli::{EXIT_ERROR, EXIT_OK, EXIT_USAGE, run_with_io};
use wrenn_core::{DataPaths, Library, NewPlaylistEntry, NewTrack};

struct CliResult {
    code: i32,
    stdout: String,
    stderr: String,
}

impl CliResult {
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|err| {
            panic!(
                "expected valid JSON on stdout, got error: {err}\nstdout:\n{}\nstderr:\n{}",
                self.stdout, self.stderr
            )
        })
    }

    fn stderr_json(&self) -> Value {
        serde_json::from_str(&self.stderr).unwrap_or_else(|err| {
            panic!(
                "expected valid JSON on stderr, got error: {err}\nstderr:\n{}",
                self.stderr
            )
        })
    }
}

fn run_cli(data_dir: &Path, args: &[&str]) -> CliResult {
    let mut full: Vec<String> = Vec::with_capacity(args.len() + 2);
    full.push("--data-dir".to_owned());
    full.push(data_dir.to_string_lossy().into_owned());
    full.extend(args.iter().map(|s| (*s).to_owned()));
    run_cli_raw(&full, &AtomicBool::new(false))
}

fn run_cli_raw(args: &[String], cancel: &AtomicBool) -> CliResult {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with_io(args, &mut out, &mut err, cancel);
    CliResult {
        code,
        stdout: String::from_utf8(out).expect("stdout UTF-8"),
        stderr: String::from_utf8(err).expect("stderr UTF-8"),
    }
}

struct TrackSeed<'a> {
    path: &'a str,
    title: &'a str,
    artist: &'a str,
    album: &'a str,
    album_artist: &'a str,
    track_no: Option<u32>,
    year: Option<i32>,
    duration_ms: u64,
}

fn make_track(seed: TrackSeed<'_>) -> NewTrack {
    NewTrack {
        path: PathBuf::from(seed.path),
        title: seed.title.to_owned(),
        artist: seed.artist.to_owned(),
        album: seed.album.to_owned(),
        album_artist: seed.album_artist.to_owned(),
        track_no: seed.track_no,
        disc_no: Some(1),
        year: seed.year,
        genre: Some("Indie".to_owned()),
        duration_ms: seed.duration_ms,
        file_size: 4096,
        mtime: 1_700_000_000,
        cover: None,
        mbid: None,
    }
}

fn seed_library(data_dir: &Path) -> Vec<i64> {
    let paths = DataPaths::from_data_dir(data_dir);
    let mut lib = Library::open(&paths.db_path).unwrap();
    let ids = lib
        .upsert_tracks(&[
            make_track(TrackSeed {
                path: "/music/Harbor/Paper Boats.flac",
                title: "Paper Boats",
                artist: "The Lanterns",
                album: "Harbor",
                album_artist: "The Lanterns",
                track_no: Some(1),
                year: Some(2024),
                duration_ms: 227_000,
            }),
            make_track(TrackSeed {
                path: "/music/Harbor/Sea Glass.flac",
                title: "Sea Glass",
                artist: "The Lanterns",
                album: "Harbor",
                album_artist: "The Lanterns",
                track_no: Some(2),
                year: Some(2024),
                duration_ms: 195_000,
            }),
            make_track(TrackSeed {
                path: "/music/Agaetis/Svefn-g-englar.flac",
                title: "Svefn-g-englar",
                artist: "Sigur Rós",
                album: "Ágætis byrjun",
                album_artist: "Sigur Rós",
                track_no: Some(1),
                year: Some(1999),
                duration_ms: 604_000,
            }),
            make_track(TrackSeed {
                path: "/music/Morning/Café.mp3",
                title: "Café",
                artist: "Björk & Friends",
                album: "Morning Songs",
                album_artist: "Various",
                track_no: Some(1),
                year: Some(2023),
                duration_ms: 182_000,
            }),
        ])
        .unwrap();
    ids.into_iter().map(|id| id.0).collect()
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../wrenn-core/tests/fixtures")
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_recursive(&src_path, &dst_path);
        } else {
            fs::copy(&src_path, &dst_path).unwrap();
        }
    }
}

#[test]
fn help_commands_and_flags_succeed() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [
        &["help"][..],
        &["--help"],
        &["-h"],
        &["help", "search"],
        &["search", "--help"],
        &["playlist", "--help"],
        &["playlist", "show", "--help"],
        &["help", "playlist", "move"],
        &["folder", "--help"],
        &["scan", "--help"],
    ] {
        let res = run_cli(tmp.path(), args);
        assert_eq!(res.code, EXIT_OK, "args {args:?}: stderr={}", res.stderr);
        assert!(res.stdout.contains("Usage:"));
        assert!(res.stderr.is_empty());
    }

    let bad = run_cli(tmp.path(), &["help", "nonexistent"]);
    assert_eq!(bad.code, EXIT_USAGE);
    assert!(bad.stderr.contains("unknown help topic"));
}

#[test]
fn search_matches_with_diacritics_folding_and_limit() {
    let tmp = tempfile::tempdir().unwrap();
    seed_library(tmp.path());

    // Multi-word query with diacritics folded.
    let res = run_cli(tmp.path(), &["search", "sigur ros agaetis"]);
    assert_eq!(res.code, EXIT_OK);
    assert!(res.stdout.contains("ID"));
    assert!(res.stdout.contains("Svefn-g-englar"));
    assert!(res.stdout.contains("10:04"));
    assert!(!res.stdout.contains("Paper Boats"));

    // JSON output + unquoted multi-word query + global options placed after command.
    let raw = vec![
        "search".to_owned(),
        "cafe".to_owned(),
        "bjork".to_owned(),
        "--json".to_owned(),
        format!("--data-dir={}", tmp.path().display()),
    ];
    let res = run_cli_raw(&raw, &AtomicBool::new(false));
    assert_eq!(res.code, EXIT_OK);
    let arr = res.json();
    let items = arr.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["title"], "Café");
    assert_eq!(items[0]["artist"], "Björk & Friends");
    assert_eq!(items[0]["duration_ms"], 182_000);
    assert_eq!(items[0]["path"], "/music/Morning/Café.mp3");
    assert!(items[0]["id"].is_i64());
    assert!(items[0]["album_id"].is_i64());

    // Limit truncates matches.
    let limited = run_cli(
        tmp.path(),
        &["search", "lanterns", "--limit", "1", "--json"],
    );
    assert_eq!(limited.code, EXIT_OK);
    assert_eq!(limited.json().as_array().unwrap().len(), 1);

    // Missing query is a usage error (exit 2), formatted as JSON when --json is passed.
    let missing = run_cli(tmp.path(), &["search", "--json"]);
    assert_eq!(missing.code, EXIT_USAGE);
    assert!(
        missing.stderr_json()["error"]
            .as_str()
            .unwrap()
            .contains("<query>")
    );
}

#[test]
fn tracks_albums_and_artists_human_and_json() {
    let tmp = tempfile::tempdir().unwrap();
    seed_library(tmp.path());

    // Albums
    let albums_human = run_cli(tmp.path(), &["albums"]);
    assert_eq!(albums_human.code, EXIT_OK);
    assert!(albums_human.stdout.contains("Harbor"));
    assert!(albums_human.stdout.contains("7:02")); // 227s + 195s = 422s = 7:02

    let albums_json = run_cli(tmp.path(), &["albums", "--json"]);
    assert_eq!(albums_json.code, EXIT_OK);
    let albums = albums_json.json();
    let album_arr = albums.as_array().unwrap();
    assert_eq!(album_arr.len(), 3);
    let harbor = album_arr
        .iter()
        .find(|a| a["title"] == "Harbor")
        .expect("Harbor album");
    let harbor_id = harbor["id"].as_i64().unwrap();
    assert_eq!(harbor["album_artist"], "The Lanterns");
    assert_eq!(harbor["year"], 2024);
    assert_eq!(harbor["track_count"], 2);
    assert_eq!(harbor["duration_ms"], 422_000);

    // Artists
    let artists_human = run_cli(tmp.path(), &["artists"]);
    assert_eq!(artists_human.code, EXIT_OK);
    assert!(artists_human.stdout.contains("The Lanterns"));
    assert!(artists_human.stdout.contains("Sigur Rós"));

    let artists_json = run_cli(tmp.path(), &["artists", "--json"]);
    assert_eq!(artists_json.code, EXIT_OK);
    let artist_arr = artists_json.json();
    assert_eq!(artist_arr.as_array().unwrap().len(), 3);

    // Tracks: all, --album, --artist (case-insensitive), --limit
    let all_tracks = run_cli(tmp.path(), &["tracks", "--json"]);
    assert_eq!(all_tracks.code, EXIT_OK);
    assert_eq!(all_tracks.json().as_array().unwrap().len(), 4);

    let album_tracks = run_cli(
        tmp.path(),
        &["tracks", "--album", &harbor_id.to_string(), "--json"],
    );
    assert_eq!(album_tracks.code, EXIT_OK);
    let harbor_tracks = album_tracks.json();
    let ht = harbor_tracks.as_array().unwrap();
    assert_eq!(ht.len(), 2);
    assert_eq!(ht[0]["title"], "Paper Boats");
    assert_eq!(ht[1]["title"], "Sea Glass");

    let artist_tracks = run_cli(
        tmp.path(),
        &[
            "tracks",
            "--artist",
            "the lanterns",
            "--limit",
            "1",
            "--json",
        ],
    );
    assert_eq!(artist_tracks.code, EXIT_OK);
    assert_eq!(artist_tracks.json().as_array().unwrap().len(), 1);

    // Nonexistent album ID -> exit 1
    let missing_album = run_cli(tmp.path(), &["tracks", "--album", "9999", "--json"]);
    assert_eq!(missing_album.code, EXIT_ERROR);
    assert!(
        missing_album.stderr_json()["error"]
            .as_str()
            .unwrap()
            .contains("album not found")
    );

    // Invalid album ID -> exit 2
    let bad_album = run_cli(tmp.path(), &["tracks", "--album", "nope"]);
    assert_eq!(bad_album.code, EXIT_USAGE);
}

#[test]
fn playlist_crud_resolution_reordering_and_ambiguity() {
    let tmp = tempfile::tempdir().unwrap();
    let track_ids = seed_library(tmp.path());

    // Create two playlists with distinct names.
    let created = run_cli(tmp.path(), &["playlist", "create", "Late Night", "--json"]);
    assert_eq!(created.code, EXIT_OK);
    let pl1_id = created.json()["id"].as_i64().unwrap();
    assert_eq!(created.json()["name"], "Late Night");
    assert_eq!(created.json()["track_count"], 0);

    // List playlists
    let list = run_cli(tmp.path(), &["playlists"]);
    assert_eq!(list.code, EXIT_OK);
    assert!(list.stdout.contains("Late Night"));

    let list_json = run_cli(tmp.path(), &["playlists", "--json"]);
    assert_eq!(list_json.code, EXIT_OK);
    assert_eq!(list_json.json().as_array().unwrap().len(), 1);

    // Add 3 tracks by case-insensitive playlist name.
    let t1 = track_ids[0].to_string();
    let t2 = track_ids[1].to_string();
    let t3 = track_ids[2].to_string();
    let added = run_cli(
        tmp.path(),
        &["playlist", "add", "late night", &t1, &t2, &t3, "--json"],
    );
    assert_eq!(added.code, EXIT_OK);
    assert_eq!(added.json()["id"], pl1_id);
    assert!(added.json().get("playlist_id").is_none());
    assert_eq!(added.json()["added"], 3);
    assert_eq!(added.json()["track_count"], 3);

    // Adding a nonexistent track fails with exit 1 without mutating the playlist.
    let bad_add = run_cli(
        tmp.path(),
        &["playlist", "add", "late night", &t1, "99999", "--json"],
    );
    assert_eq!(bad_add.code, EXIT_ERROR);
    assert!(
        bad_add.stderr_json()["error"]
            .as_str()
            .unwrap()
            .contains("track not found")
    );

    // Show human + JSON (1-based positions).
    let show_human = run_cli(tmp.path(), &["playlist", "show", "Late Night"]);
    assert_eq!(show_human.code, EXIT_OK);
    assert!(show_human.stdout.contains("Playlist #"));
    assert!(show_human.stdout.contains("Paper Boats"));
    assert!(show_human.stdout.contains("Svefn-g-englar"));

    let show_json = run_cli(
        tmp.path(),
        &["playlist", "show", &pl1_id.to_string(), "--json"],
    );
    assert_eq!(show_json.code, EXIT_OK);
    let entries = show_json.json()["entries"].as_array().unwrap().clone();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0]["position"], 1);
    assert_eq!(entries[0]["title"], "Paper Boats");
    assert_eq!(entries[2]["position"], 3);
    assert_eq!(entries[2]["title"], "Svefn-g-englar");

    // Move position 3 -> 1.
    let moved = run_cli(
        tmp.path(),
        &["playlist", "move", "Late Night", "3", "1", "--json"],
    );
    assert_eq!(moved.code, EXIT_OK);
    assert_eq!(moved.json()["id"], pl1_id);
    assert!(moved.json().get("playlist_id").is_none());
    assert_eq!(moved.json()["from"], 3);
    assert_eq!(moved.json()["to"], 1);

    let after_move = run_cli(tmp.path(), &["playlist", "show", "Late Night", "--json"]);
    let moved_entries = after_move.json()["entries"].as_array().unwrap().clone();
    assert_eq!(moved_entries[0]["title"], "Svefn-g-englar");
    assert_eq!(moved_entries[1]["title"], "Paper Boats");
    assert_eq!(moved_entries[2]["title"], "Sea Glass");

    // Remove position 2 ("Paper Boats").
    let removed = run_cli(
        tmp.path(),
        &["playlist", "remove", "Late Night", "2", "--json"],
    );
    assert_eq!(removed.code, EXIT_OK);
    assert_eq!(removed.json()["id"], pl1_id);
    assert!(removed.json().get("playlist_id").is_none());
    assert_eq!(removed.json()["removed_position"], 2);
    assert_eq!(removed.json()["track_count"], 2);

    // Out-of-bounds position -> exit 1; position 0 -> exit 2.
    assert_eq!(
        run_cli(tmp.path(), &["playlist", "remove", "Late Night", "5"]).code,
        EXIT_ERROR
    );
    assert_eq!(
        run_cli(tmp.path(), &["playlist", "remove", "Late Night", "0"]).code,
        EXIT_USAGE
    );

    // Rename playlist.
    let renamed = run_cli(
        tmp.path(),
        &["playlist", "rename", "Late Night", "Evening Mix", "--json"],
    );
    assert_eq!(renamed.code, EXIT_OK);
    assert_eq!(renamed.json()["name"], "Evening Mix");

    // Ambiguous playlist name: create a second "Evening Mix" and verify resolution fails with IDs.
    let created2 = run_cli(tmp.path(), &["playlist", "create", "Evening Mix", "--json"]);
    assert_eq!(created2.code, EXIT_OK);
    let pl2_id = created2.json()["id"].as_i64().unwrap();

    let ambig = run_cli(tmp.path(), &["playlist", "show", "evening mix", "--json"]);
    assert_eq!(ambig.code, EXIT_ERROR);
    let err_msg = ambig.stderr_json()["error"].as_str().unwrap().to_owned();
    assert!(err_msg.contains("ambiguous"), "err={err_msg}");
    assert!(err_msg.contains(&pl1_id.to_string()), "err={err_msg}");
    assert!(err_msg.contains(&pl2_id.to_string()), "err={err_msg}");

    // Numeric ID still resolves unambiguously.
    let by_id = run_cli(
        tmp.path(),
        &["playlist", "show", &pl2_id.to_string(), "--json"],
    );
    assert_eq!(by_id.code, EXIT_OK);
    assert_eq!(by_id.json()["id"], pl2_id);

    // Delete by numeric ID.
    let deleted = run_cli(
        tmp.path(),
        &["playlist", "delete", &pl2_id.to_string(), "--json"],
    );
    assert_eq!(deleted.code, EXIT_OK);
    assert_eq!(deleted.json()["deleted"], true);
    assert_eq!(deleted.json()["id"], pl2_id);

    // Deleting again -> exit 1.
    assert_eq!(
        run_cli(tmp.path(), &["playlist", "delete", &pl2_id.to_string()]).code,
        EXIT_ERROR
    );
}

#[test]
fn playlist_show_displays_missing_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = DataPaths::from_data_dir(tmp.path());
    {
        let mut lib = Library::open(&paths.db_path).unwrap();
        let pl = lib.create_playlist("Ghost Mix").unwrap();
        lib.append_playlist_entries(
            pl.id,
            &[NewPlaylistEntry {
                track_id: None,
                path: PathBuf::from("/gone/Vanished.flac"),
                title: "Vanished".to_owned(),
                artist: "Nobody".to_owned(),
                album: "Void".to_owned(),
                duration_ms: 120_000,
            }],
        )
        .unwrap();
    }

    let human = run_cli(tmp.path(), &["playlist", "show", "Ghost Mix"]);
    assert_eq!(human.code, EXIT_OK);
    assert!(human.stdout.contains("missing"));
    assert!(human.stdout.contains("Vanished"));

    let json = run_cli(tmp.path(), &["playlist", "show", "Ghost Mix", "--json"]);
    assert_eq!(json.code, EXIT_OK);
    let entry = &json.json()["entries"][0];
    assert!(entry["track_id"].is_null());
    assert_eq!(entry["missing"], true);
}

#[test]
fn playlist_export_and_import_round_trip_wrenn_and_m3u8() {
    let tmp = tempfile::tempdir().unwrap();
    let track_ids = seed_library(tmp.path());

    let create = run_cli(tmp.path(), &["playlist", "create", "Road Trip", "--json"]);
    assert_eq!(create.code, EXIT_OK);
    let pid = create.json()["id"].as_i64().unwrap();

    let add = run_cli(
        tmp.path(),
        &[
            "playlist",
            "add",
            &pid.to_string(),
            &track_ids[0].to_string(),
            &track_ids[2].to_string(),
        ],
    );
    assert_eq!(add.code, EXIT_OK);

    // Export .wrenn
    let wrenn_path = tmp.path().join("road-trip.wrenn");
    let exp_wrenn = run_cli(
        tmp.path(),
        &[
            "playlist",
            "export",
            "Road Trip",
            wrenn_path.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(exp_wrenn.code, EXIT_OK);
    assert_eq!(exp_wrenn.json()["id"], pid);
    assert!(exp_wrenn.json().get("playlist_id").is_none());
    assert_eq!(exp_wrenn.json()["format"], "wrenn");
    assert!(wrenn_path.is_file());

    // Refuses to overwrite existing file unless `--force` is passed.
    let no_force = run_cli(
        tmp.path(),
        &[
            "playlist",
            "export",
            "Road Trip",
            wrenn_path.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(no_force.code, EXIT_ERROR);
    assert!(
        no_force.stderr_json()["error"]
            .as_str()
            .unwrap()
            .contains("--force")
    );

    let with_force = run_cli(
        tmp.path(),
        &[
            "playlist",
            "export",
            "Road Trip",
            wrenn_path.to_str().unwrap(),
            "--force",
            "--json",
        ],
    );
    assert_eq!(with_force.code, EXIT_OK);

    // Unsupported export extension exits 2.
    let bad_ext = tmp.path().join("road-trip.txt");
    let bad_exp = run_cli(
        tmp.path(),
        &["playlist", "export", "Road Trip", bad_ext.to_str().unwrap()],
    );
    assert_eq!(bad_exp.code, EXIT_USAGE);
    assert!(!bad_ext.exists());

    // Export .m3u8
    let m3u_path = tmp.path().join("road-trip.m3u8");
    let exp_m3u = run_cli(
        tmp.path(),
        &[
            "playlist",
            "export",
            "Road Trip",
            m3u_path.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(exp_m3u.code, EXIT_OK);
    assert_eq!(exp_m3u.json()["format"], "m3u8");
    assert!(
        fs::read_to_string(&m3u_path)
            .unwrap()
            .starts_with("#EXTM3U")
    );

    // Delete original playlist, then import both back.
    assert_eq!(
        run_cli(tmp.path(), &["playlist", "delete", &pid.to_string()]).code,
        EXIT_OK
    );

    let imp_wrenn = run_cli(
        tmp.path(),
        &["playlist", "import", wrenn_path.to_str().unwrap(), "--json"],
    );
    assert_eq!(imp_wrenn.code, EXIT_OK);
    let iw = imp_wrenn.json();
    assert!(iw["id"].is_i64());
    assert!(iw.get("playlist_id").is_none());
    assert_eq!(iw["name"], "Road Trip");
    assert_eq!(iw["total_tracks"], 2);
    assert_eq!(iw["matched"], 2);
    assert_eq!(iw["missing"], 0);
    assert_eq!(iw["matched_by"]["exact_path"], 2);

    let imp_m3u = run_cli(
        tmp.path(),
        &["playlist", "import", m3u_path.to_str().unwrap(), "--json"],
    );
    assert_eq!(imp_m3u.code, EXIT_OK);
    assert_eq!(imp_m3u.json()["matched"], 2);
    assert_eq!(imp_m3u.json()["missing"], 0);
}

#[test]
fn folders_add_scan_incremental_cancel_and_remove_with_audio_fixtures() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let music_dir = tmp.path().join("music");
    copy_dir_recursive(&fixtures_dir(), &music_dir);

    // Initially no folders.
    let empty_folders = run_cli(&data_dir, &["folders", "--json"]);
    assert_eq!(empty_folders.code, EXIT_OK);
    assert_eq!(empty_folders.json().as_array().unwrap().len(), 0);

    // Adding a nonexistent directory fails with exit 1.
    let bad_dir = tmp.path().join("does-not-exist");
    assert_eq!(
        run_cli(&data_dir, &["folder", "add", bad_dir.to_str().unwrap()]).code,
        EXIT_ERROR
    );

    // Add fixtures folder -> scans 6 valid tracks + 1 corrupt file and caches covers.
    let add = run_cli(
        &data_dir,
        &["folder", "add", music_dir.to_str().unwrap(), "--json"],
    );
    assert_eq!(add.code, EXIT_OK, "stderr={}", add.stderr);
    assert!(
        add.stderr.contains("Scanning "),
        "expected progress on stderr, got: {:?}",
        add.stderr
    );
    let add_json = add.json();
    assert_eq!(add_json["already_configured"], false);
    assert_eq!(add_json["scan"]["added"], 6);
    assert_eq!(add_json["scan"]["failed"], 1);
    assert_eq!(add_json["scan"]["cancelled"], false);

    // Covers directory populated with the 2 fixture cover thumbnails.
    let covers_dir = data_dir.join("covers");
    assert_eq!(fs::read_dir(&covers_dir).unwrap().count(), 2);

    // Folders lists the added directory.
    let folders = run_cli(&data_dir, &["folders"]);
    assert_eq!(folders.code, EXIT_OK);
    assert!(
        folders
            .stdout
            .contains(&music_dir.to_string_lossy().into_owned())
    );

    // Incremental `scan` sees all 6 tracks unchanged.
    let rescan = run_cli(&data_dir, &["scan", "--json"]);
    assert_eq!(rescan.code, EXIT_OK);
    let sj = rescan.json();
    assert_eq!(sj["added"], 0);
    assert_eq!(sj["updated"], 0);
    assert_eq!(sj["removed"], 0);
    assert_eq!(sj["unchanged"], 6);
    assert_eq!(sj["failed"], 1);

    // Search works on the scanned fixtures (including diacritics).
    let search = run_cli(&data_dir, &["search", "cafe", "bjork", "--json"]);
    assert_eq!(search.code, EXIT_OK);
    assert_eq!(search.json().as_array().unwrap().len(), 1);
    // The name of the file, not the title stored in it.
    assert_eq!(search.json()[0]["title"], "02-cafe");

    // Pre-cancelled scan returns exit 1 without corrupting the library.
    let cancel_args = vec![
        "--data-dir".to_owned(),
        data_dir.to_string_lossy().into_owned(),
        "scan".to_owned(),
        "--json".to_owned(),
    ];
    let cancelled = run_cli_raw(&cancel_args, &AtomicBool::new(true));
    assert_eq!(cancelled.code, EXIT_ERROR);
    assert!(
        cancelled.stderr_json()["error"]
            .as_str()
            .unwrap()
            .contains("cancelled")
    );
    assert_eq!(
        run_cli(&data_dir, &["tracks", "--json"])
            .json()
            .as_array()
            .unwrap()
            .len(),
        6
    );

    // Remove folder deletes its 6 tracks.
    let removed = run_cli(
        &data_dir,
        &["folder", "remove", music_dir.to_str().unwrap(), "--json"],
    );
    assert_eq!(removed.code, EXIT_OK);
    assert_eq!(removed.json()["removed_tracks"], 6);
    assert_eq!(
        run_cli(&data_dir, &["tracks", "--json"])
            .json()
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Removing again fails with exit 1.
    assert_eq!(
        run_cli(
            &data_dir,
            &["folder", "remove", music_dir.to_str().unwrap()]
        )
        .code,
        EXIT_ERROR
    );
}

#[test]
fn usage_errors_double_dash_concurrent_reader_and_empty_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let _ids = seed_library(tmp.path());

    // Keep an open Library connection (WAL mode) while CLI reads and writes.
    let paths = DataPaths::from_data_dir(tmp.path());
    let live_conn = Library::open(&paths.db_path).unwrap();
    let read_while_open = run_cli(tmp.path(), &["tracks", "--json"]);
    assert_eq!(read_while_open.code, EXIT_OK);
    assert_eq!(read_while_open.json().as_array().unwrap().len(), 4);

    // Double-dash allows names starting with `-`.
    let dash_pl = run_cli(
        tmp.path(),
        &["playlist", "create", "--json", "--", "-late-night-"],
    );
    assert_eq!(dash_pl.code, EXIT_OK);
    assert_eq!(dash_pl.json()["name"], "-late-night-");
    assert_eq!(live_conn.playlists().unwrap().len(), 1);
    drop(live_conn);

    // Empty scan with no folders configured exits 0 in both human and JSON modes.
    let empty_scan_human = run_cli(tmp.path(), &["scan"]);
    assert_eq!(empty_scan_human.code, EXIT_OK);
    assert!(empty_scan_human.stdout.contains("No music folders"));

    let empty_scan_json = run_cli(tmp.path(), &["scan", "--json"]);
    assert_eq!(empty_scan_json.code, EXIT_OK);
    assert_eq!(empty_scan_json.json()["added"], 0);

    // Usage errors (exit 2) for unknown options, missing/extra args, and invalid values.
    for bad in [
        &["albums", "--bogus"][..],
        &["albums", "extra"],
        &["tracks", "--limit", "abc"],
        &["playlist"],
        &["playlist", "unknown"],
        &["playlist", "create", "   "],
        &["playlist", "add", "1"],
        &["playlist", "add", "1", "notanid"],
        &["playlist", "move", "1", "0", "2"],
        &["folder"],
        &["folder", "nope"],
        &["scan", "--data-dir"],
    ] {
        let res = run_cli(tmp.path(), bad);
        assert_eq!(
            res.code, EXIT_USAGE,
            "expected exit 2 for {bad:?}, got {}",
            res.code
        );
        assert!(res.stderr.contains("error:"));
    }

    // Unsupported import extension and nonexistent file return exit 1 and name the file.
    let bad_ext = tmp.path().join("notes.txt");
    fs::write(&bad_ext, "hello").unwrap();
    let bad_imp = run_cli(
        tmp.path(),
        &["playlist", "import", bad_ext.to_str().unwrap()],
    );
    assert_eq!(bad_imp.code, EXIT_ERROR);
    assert!(
        bad_imp.stderr.contains("notes.txt"),
        "expected file path in error, got: {}",
        bad_imp.stderr
    );
    let missing_path = tmp.path().join("missing.wrenn");
    let missing_imp = run_cli(
        tmp.path(),
        &["playlist", "import", missing_path.to_str().unwrap()],
    );
    assert_eq!(missing_imp.code, EXIT_ERROR);
    assert!(
        missing_imp.stderr.contains("missing.wrenn"),
        "expected file path in error, got: {}",
        missing_imp.stderr
    );
}

#[test]
fn playlist_numeric_id_vs_other_playlist_name_is_ambiguous() {
    let tmp = tempfile::tempdir().unwrap();
    let first = run_cli(tmp.path(), &["playlist", "create", "First", "--json"]);
    assert_eq!(first.code, EXIT_OK);
    let id1 = first.json()["id"].as_i64().unwrap();

    let named_like_id1 = run_cli(
        tmp.path(),
        &["playlist", "create", &id1.to_string(), "--json"],
    );
    assert_eq!(named_like_id1.code, EXIT_OK);
    let id2 = named_like_id1.json()["id"].as_i64().unwrap();

    // Resolving `id1` matches playlist #id1 by ID and playlist #id2 by name -> ambiguous!
    let ambig = run_cli(
        tmp.path(),
        &["playlist", "show", &id1.to_string(), "--json"],
    );
    assert_eq!(ambig.code, EXIT_ERROR);
    let msg = ambig.stderr_json()["error"].as_str().unwrap().to_owned();
    assert!(msg.contains("ambiguous"), "msg={msg}");
    assert!(msg.contains(&id1.to_string()), "msg={msg}");
    assert!(msg.contains(&id2.to_string()), "msg={msg}");

    // Resolving `id2` matches only playlist #id2.
    let ok = run_cli(
        tmp.path(),
        &["playlist", "show", &id2.to_string(), "--json"],
    );
    assert_eq!(ok.code, EXIT_OK);
    assert_eq!(ok.json()["id"], id2);
}

#[test]
fn cancelled_folder_add_rolls_back_newly_added_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let music_dir = tmp.path().join("music");
    copy_dir_recursive(&fixtures_dir(), &music_dir);

    let cancel_args = vec![
        "--data-dir".to_owned(),
        data_dir.to_string_lossy().into_owned(),
        "folder".to_owned(),
        "add".to_owned(),
        music_dir.to_string_lossy().into_owned(),
        "--json".to_owned(),
    ];
    let res = run_cli_raw(&cancel_args, &AtomicBool::new(true));
    assert_eq!(res.code, EXIT_ERROR);
    assert!(
        res.stderr_json()["error"]
            .as_str()
            .unwrap()
            .contains("cancelled")
    );

    // Newly added folder must have been removed again on cancellation.
    let folders = run_cli(&data_dir, &["folders", "--json"]);
    assert_eq!(folders.code, EXIT_OK);
    assert_eq!(folders.json().as_array().unwrap().len(), 0);

    // If the folder was already configured, cancelling a re-add keeps it configured.
    let ok_add = run_cli(&data_dir, &["folder", "add", music_dir.to_str().unwrap()]);
    assert_eq!(ok_add.code, EXIT_OK);
    let cancelled_again = run_cli_raw(&cancel_args, &AtomicBool::new(true));
    assert_eq!(cancelled_again.code, EXIT_ERROR);
    let still_there = run_cli(&data_dir, &["folders", "--json"]);
    assert_eq!(still_there.json().as_array().unwrap().len(), 1);
}

#[test]
fn mistyped_commands_negative_positions_and_repeated_data_dir() {
    let tmp = tempfile::tempdir().unwrap();
    seed_library(tmp.path());

    // `wrenn --json` and `wrenn --json bogus` and `wrenn serach foo` exit 2.
    let bare_json = run_cli_raw(&["--json".to_owned()], &AtomicBool::new(false));
    assert_eq!(bare_json.code, EXIT_USAGE);
    assert!(bare_json.stderr_json()["error"].is_string());

    let json_bogus = run_cli_raw(
        &["--json".to_owned(), "bogus".to_owned()],
        &AtomicBool::new(false),
    );
    assert_eq!(json_bogus.code, EXIT_USAGE);
    assert!(
        json_bogus.stderr_json()["error"]
            .as_str()
            .unwrap()
            .contains("unknown command")
    );

    let typo = run_cli_raw(
        &["serach".to_owned(), "foo".to_owned()],
        &AtomicBool::new(false),
    );
    assert_eq!(typo.code, EXIT_USAGE);
    assert!(typo.stderr.contains("unknown command: serach"));

    // Negative position reports 1-based error instead of unknown option.
    let neg = run_cli(tmp.path(), &["playlist", "remove", "1", "-1"]);
    assert_eq!(neg.code, EXIT_USAGE);
    assert!(neg.stderr.contains("1-based"), "stderr={}", neg.stderr);

    // Repeated `--data-dir` uses the first directory.
    let other_dir = tempfile::tempdir().unwrap();
    let args = vec![
        "--data-dir".to_owned(),
        tmp.path().to_string_lossy().into_owned(),
        "--data-dir".to_owned(),
        other_dir.path().to_string_lossy().into_owned(),
        "tracks".to_owned(),
        "--json".to_owned(),
    ];
    let res = run_cli_raw(&args, &AtomicBool::new(false));
    assert_eq!(res.code, EXIT_OK);
    assert_eq!(res.json().as_array().unwrap().len(), 4);
}

#[cfg(unix)]
#[test]
fn control_commands_exit_3_when_wrenn_is_not_running() {
    use wrenn_cli::EXIT_NOT_RUNNING;

    let tmp = tempfile::tempdir().unwrap();

    for args in [
        &["status"][..],
        &["play"],
        &["pause"],
        &["toggle"],
        &["stop"],
        &["next"],
        &["prev"],
        &["seek", "10"],
        &["volume"],
        &["volume", "50"],
        &["shuffle"],
        &["repeat"],
        &["queue"],
        &["queue", "add", "1"],
        &["queue", "next", "1"],
        &["queue", "remove", "1"],
        &["queue", "clear"],
        &["open", "/tmp/song.flac"],
        &["show"],
        &["quit"],
    ] {
        let human = run_cli(tmp.path(), args);
        assert_eq!(
            human.code, EXIT_NOT_RUNNING,
            "expected exit 3 for {args:?}, got {} (stderr={})",
            human.code, human.stderr
        );
        assert!(
            human.stderr.contains("Wrenn isn't running"),
            "stderr={}",
            human.stderr
        );

        let mut json_args: Vec<&str> = args.to_vec();
        json_args.push("--json");
        let json = run_cli(tmp.path(), &json_args);
        assert_eq!(json.code, EXIT_NOT_RUNNING);
        assert_eq!(json.stderr_json()["error"], "Wrenn isn't running");
    }

    // Help for all new commands succeeds even when Wrenn isn't running.
    for topic in [
        &["help", "status"][..],
        &["play", "--help"],
        &["seek", "--help"],
        &["volume", "--help"],
        &["shuffle", "--help"],
        &["repeat", "--help"],
        &["queue", "--help"],
        &["help", "queue", "next"],
        &["open", "--help"],
        &["show", "--help"],
        &["quit", "--help"],
    ] {
        let res = run_cli(tmp.path(), topic);
        assert_eq!(res.code, EXIT_OK, "topic {topic:?}: stderr={}", res.stderr);
        assert!(res.stdout.contains("Usage:"));
    }
}

#[test]
fn cover_commands_change_the_song_file() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let core = repo.join("crates/wrenn-core/tests");
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let music = tmp.path().join("music");
    fs::create_dir_all(&music).unwrap();
    let song = music.join("song.mp3");
    fs::copy(core.join("cover-fixtures/song.mp3"), &song).unwrap();
    let add = run_cli(&data, &["folder", "add", music.to_str().unwrap()]);
    assert_eq!(add.code, EXIT_OK, "{}", add.stderr);
    let id = run_cli(&data, &["tracks", "--json"]).json()[0]["id"].to_string();
    let wide = core.join("fixtures/folder-cover/cover.jpg");
    let wide = wide.to_str().unwrap();

    let set = run_cli(&data, &["cover", "set", &id, wide, "--json"]);
    assert_eq!(set.code, EXIT_OK, "{}", set.stderr);
    let set = set.json();
    assert_eq!((&set["width"], &set["height"]), (&200.into(), &200.into()));
    assert_eq!(set["format"], "jpeg");

    let whole = run_cli(&data, &["cover", "set", &id, wide, "--fit", "whole"]);
    assert_eq!(whole.code, EXIT_OK, "{}", whole.stderr);
    assert!(whole.stdout.contains("(320x200 jpeg)"), "{}", whole.stdout);
    let image = fs::read(wide).unwrap();
    let bytes = fs::read(&song).unwrap();
    assert!(bytes.windows(image.len()).any(|w| w == image));

    let removed = run_cli(&data, &["cover", "remove", &id, "--json"]);
    assert_eq!(removed.code, EXIT_OK, "{}", removed.stderr);
    assert_eq!(removed.json()["has_cover"], false);
    let again = run_cli(&data, &["cover", "remove", &id]);
    assert_eq!(again.code, EXIT_ERROR);
    assert!(again.stderr.contains("no cover of its own"));

    let restored = run_cli(&data, &["cover", "restore", &id, "--json"]);
    assert_eq!(restored.code, EXIT_OK, "{}", restored.stderr);
    assert_eq!(restored.json()["has_cover"], true);
    assert_eq!(fs::read(&song).unwrap(), bytes);
    let back = run_cli(&data, &["cover", "restore", &id]);
    assert_eq!(back.stdout, format!("Restored cover of #{id}: song\n"));
    assert_ne!(fs::read(&song).unwrap(), bytes);

    // Another app's cover isn't overwritten.
    fs::write(&song, &bytes).unwrap();
    let refused = run_cli(&data, &["cover", "restore", &id]);
    assert_eq!(refused.code, EXIT_ERROR);
    assert!(refused.stderr.contains("another app changed"));
    assert_eq!(fs::read(&song).unwrap(), bytes);
    assert_eq!(
        run_cli(&data, &["cover", "restore", "999"]).code,
        EXIT_ERROR
    );
    let bare = music.join("bare.mp3");
    fs::copy(core.join("cover-fixtures/song.mp3"), &bare).unwrap();
    assert_eq!(run_cli(&data, &["scan"]).code, EXIT_OK);
    let tracks = run_cli(&data, &["tracks", "--json"]).json();
    let bare_id = tracks
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["path"] == bare.to_str().unwrap())
        .unwrap()["id"]
        .to_string();
    let none = run_cli(&data, &["cover", "restore", &bare_id]);
    assert_eq!(none.code, EXIT_ERROR);
    assert!(none.stderr.contains("no previous cover to restore"));

    let missing = run_cli(&data, &["cover", "set", "999", wide]);
    assert_eq!(missing.code, EXIT_ERROR);
    assert!(missing.stderr.contains("track not found: 999"));
    let not_image = run_cli(&data, &["cover", "set", &id, song.to_str().unwrap()]);
    assert_eq!(not_image.code, EXIT_ERROR);
    assert!(not_image.stderr.contains("use a JPEG, PNG or WebP image"));

    for bad in [
        &["cover"][..],
        &["cover", "paint"],
        &["cover", "set", &id],
        &["cover", "set", &id, wide, "--fit", "stretch"],
        &["cover", "remove", "abc"],
        &["cover", "restore"],
    ] {
        assert_eq!(run_cli(&data, bad).code, EXIT_USAGE, "{bad:?}");
    }
    for topic in [
        &["help", "cover", "set"][..],
        &["cover", "remove", "--help"],
        &["cover", "restore", "--help"],
    ] {
        let help = run_cli(&data, topic);
        assert_eq!(help.code, EXIT_OK);
        assert!(help.stdout.starts_with("Usage: wrenn cover"));
    }
}
