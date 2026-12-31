use std::fs;
use std::path::{Path, PathBuf};

use wrenn_core::{
    Error, Library, NewPlaylistEntry, WRENN_PLAYLIST_FORMAT, WRENN_PLAYLIST_VERSION,
    export_m3u8_to_file, export_wrenn_to_file, import_m3u_file, import_playlist_file,
    import_wrenn_file, parse_wrenn, scan,
};

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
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
fn wrenn_round_trip_and_missing_entry_preservation() {
    let tmp = tempfile::tempdir().unwrap();
    let music_root = tmp.path().join("music");
    let covers_dir = tmp.path().join("covers");
    copy_dir_recursive(&fixtures_dir(), &music_root);

    let mut lib = Library::open_in_memory().unwrap();
    lib.add_folder(&music_root).unwrap();
    scan(
        std::slice::from_ref(&music_root),
        &mut lib,
        &covers_dir,
        |_| {},
    )
    .unwrap();

    let tracks = lib.all_tracks().unwrap();
    assert_eq!(tracks.len(), 6);

    let pl = lib.create_playlist("Late night").unwrap();
    let mut entries: Vec<NewPlaylistEntry> = tracks
        .iter()
        .take(3)
        .map(NewPlaylistEntry::from_track)
        .collect();
    entries.push(NewPlaylistEntry {
        track_id: None,
        path: PathBuf::from("/gone/drive/ghost-song.flac"),
        title: "Ghost Song".to_owned(),
        artist: "Phantom Band".to_owned(),
        album: "Lost Tape".to_owned(),
        duration_ms: 215_000,
    });
    lib.set_playlist_entries(pl.id, &entries).unwrap();

    let export_path = tmp.path().join("exports/late-night.wrenn");
    let exported = export_wrenn_to_file(&lib, pl.id, &export_path).unwrap();
    assert_eq!(exported.format, WRENN_PLAYLIST_FORMAT);
    assert_eq!(exported.version, WRENN_PLAYLIST_VERSION);
    assert_eq!(exported.name, "Late night");
    assert_eq!(exported.tracks.len(), 4);
    assert!(exported.tracks[0].relative_path.is_some());
    assert!(
        exported.tracks[0]
            .fingerprint
            .as_deref()
            .is_some_and(|fp| fp.starts_with("blake3:"))
    );
    assert!(exported.tracks[0].size.is_some());
    assert!(exported.tracks[3].fingerprint.is_none());

    // Raw file is valid UTF-8 pretty JSON with expected header fields.
    let raw = fs::read_to_string(&export_path).unwrap();
    assert!(raw.contains("\"format\": \"wrenn-playlist\""));
    assert!(raw.contains("\"version\": 1"));
    assert!(parse_wrenn(&raw).is_ok());

    // Re-importing into the same library resolves the 3 present tracks by exact path and keeps the
    // missing track intact.
    let report = import_playlist_file(&mut lib, &export_path).unwrap();
    assert_eq!(report.name, "Late night");
    assert_eq!(report.matched_by.exact_path, 3);
    assert_eq!(report.matched_by.total(), 3);
    assert_eq!(report.missing, 1);

    let imported_entries = lib.playlist_entries(report.playlist_id).unwrap();
    assert_eq!(imported_entries.len(), 4);
    assert!(imported_entries[0..3].iter().all(|e| !e.is_missing()));
    assert!(imported_entries[3].is_missing());
    assert_eq!(imported_entries[3].title, "ghost-song");
    assert_eq!(imported_entries[3].tag_title, "Ghost Song");
    assert_eq!(imported_entries[3].artist, "Phantom Band");
    assert_eq!(imported_entries[3].album, "Lost Tape");
    assert_eq!(imported_entries[3].duration_ms, 215_000);
}

#[test]
fn wrenn_import_matches_by_relative_path_after_moving_library() {
    let tmp = tempfile::tempdir().unwrap();
    let old_root = tmp.path().join("old-machine/Music");
    let new_root = tmp.path().join("new-machine/Audio");
    let covers_old = tmp.path().join("covers-old");
    let covers_new = tmp.path().join("covers-new");
    copy_dir_recursive(&fixtures_dir(), &old_root);
    copy_dir_recursive(&fixtures_dir(), &new_root);

    // Export from old library.
    let export_path = tmp.path().join("moved.wrenn");
    {
        let mut old_lib = Library::open_in_memory().unwrap();
        old_lib.add_folder(&old_root).unwrap();
        scan(
            std::slice::from_ref(&old_root),
            &mut old_lib,
            &covers_old,
            |_| {},
        )
        .unwrap();
        let pl = old_lib.create_playlist("Portable").unwrap();
        let entries: Vec<NewPlaylistEntry> = old_lib
            .all_tracks()
            .unwrap()
            .iter()
            .map(NewPlaylistEntry::from_track)
            .collect();
        old_lib.set_playlist_entries(pl.id, &entries).unwrap();
        export_wrenn_to_file(&old_lib, pl.id, &export_path).unwrap();
    }

    // Remove the old folder so old paths are completely gone, then scan the moved library.
    fs::remove_dir_all(&old_root).unwrap();
    let mut new_lib = Library::open_in_memory().unwrap();
    new_lib.add_folder(&new_root).unwrap();
    scan(
        std::slice::from_ref(&new_root),
        &mut new_lib,
        &covers_new,
        |_| {},
    )
    .unwrap();

    let report = import_wrenn_file(&mut new_lib, &export_path).unwrap();
    assert_eq!(report.matched_by.exact_path, 0);
    assert_eq!(report.matched_by.relative_path, 6);
    assert_eq!(report.missing, 0);

    let entries = new_lib.playlist_entries(report.playlist_id).unwrap();
    assert_eq!(entries.len(), 6);
    assert!(entries.iter().all(|e| e.path.starts_with(&new_root)));
}

#[test]
fn wrenn_import_matches_by_fingerprint_after_renaming_files() {
    let tmp = tempfile::tempdir().unwrap();
    let orig_root = tmp.path().join("orig");
    let renamed_root = tmp.path().join("renamed");
    let covers_a = tmp.path().join("covers-a");
    let covers_b = tmp.path().join("covers-b");
    copy_dir_recursive(&fixtures_dir().join("tagged"), &orig_root);

    // Export playlist from original paths.
    let export_path = tmp.path().join("renamed-test.wrenn");
    {
        let mut lib_a = Library::open_in_memory().unwrap();
        lib_a.add_folder(&orig_root).unwrap();
        scan(
            std::slice::from_ref(&orig_root),
            &mut lib_a,
            &covers_a,
            |_| {},
        )
        .unwrap();
        let pl = lib_a.create_playlist("Fingerprinted").unwrap();
        let entries: Vec<NewPlaylistEntry> = lib_a
            .all_tracks()
            .unwrap()
            .iter()
            .map(NewPlaylistEntry::from_track)
            .collect();
        lib_a.set_playlist_entries(pl.id, &entries).unwrap();
        export_wrenn_to_file(&lib_a, pl.id, &export_path).unwrap();
    }

    // Copy the exact bytes under completely different folder & filenames so neither exact path
    // nor relative_path matches, while bytes (size + first 64 KiB BLAKE3) remain identical.
    fs::create_dir_all(renamed_root.join("misc")).unwrap();
    fs::copy(
        orig_root.join("01-sunrise.flac"),
        renamed_root.join("misc/completely-different-a.flac"),
    )
    .unwrap();
    fs::copy(
        orig_root.join("02-cafe.mp3"),
        renamed_root.join("misc/completely-different-b.mp3"),
    )
    .unwrap();

    let mut lib_b = Library::open_in_memory().unwrap();
    lib_b.add_folder(&renamed_root).unwrap();
    scan(
        std::slice::from_ref(&renamed_root),
        &mut lib_b,
        &covers_b,
        |_| {},
    )
    .unwrap();

    let report = import_wrenn_file(&mut lib_b, &export_path).unwrap();
    assert_eq!(report.matched_by.exact_path, 0);
    assert_eq!(report.matched_by.relative_path, 0);
    assert_eq!(report.matched_by.mbid, 0);
    assert_eq!(report.matched_by.fingerprint, 2);
    assert_eq!(report.missing, 0);
}

#[test]
fn wrenn_rejects_future_version_from_file() {
    let tmp = tempfile::tempdir().unwrap();
    let future_path = tmp.path().join("future.wrenn");
    fs::write(
        &future_path,
        r#"{"format":"wrenn-playlist","version":9,"name":"V9","tracks":[]}"#,
    )
    .unwrap();

    let mut lib = Library::open_in_memory().unwrap();
    let err = import_playlist_file(&mut lib, &future_path).unwrap_err();
    assert!(matches!(
        err,
        Error::UnsupportedPlaylistVersion {
            found: 9,
            supported: 1
        }
    ));
}

#[test]
fn m3u8_import_handles_relative_paths_file_urls_crlf_fallback_and_relink_on_rescan() {
    let tmp = tempfile::tempdir().unwrap();
    let music_root = tmp.path().join("Music");
    let playlist_dir = tmp.path().join("Playlists");
    let covers_dir = tmp.path().join("covers");
    copy_dir_recursive(&fixtures_dir().join("tagged"), &music_root.join("tagged"));
    fs::create_dir_all(&playlist_dir).unwrap();

    let mut lib = Library::open_in_memory().unwrap();
    lib.add_folder(&music_root).unwrap();
    scan(
        std::slice::from_ref(&music_root),
        &mut lib,
        &covers_dir,
        |_| {},
    )
    .unwrap();

    let sunrise_abs = music_root.join("tagged/01-sunrise.flac");
    let sunrise_url = format!(
        "file://{}",
        sunrise_abs.to_string_lossy().replace(' ', "%20")
    );
    let later_path = music_root.join("later/01-rain.ogg");

    let m3u_content = format!(
        "#EXTM3U\r\n\
         # comment ignored\r\n\
         #EXTINF:1,The Wrens - Sunrise\r\n\
         {sunrise_url}\r\n\
         #EXTINF:1,Björk & Friends - Café\r\n\
         ../Music/tagged/02-cafe.mp3\r\n\
         #EXTINF:1,Bjork & Friends - Cafe\r\n\
         /wrong/path/renamed-cafe.mp3\r\n\
         #EXTINF:1,Cloudy - Rain\r\n\
         {}\r\n",
        later_path.display()
    );
    let m3u_path = playlist_dir.join("My Mix.m3u8");
    fs::write(&m3u_path, m3u_content).unwrap();

    let report = import_m3u_file(&mut lib, &m3u_path).unwrap();
    assert_eq!(report.name, "My Mix");
    assert_eq!(report.matched_by.exact_path, 2);
    assert_eq!(report.matched_by.metadata, 1);
    assert_eq!(report.missing, 1);

    // Export back out to relative M3U8 and confirm format.
    let exported_m3u = playlist_dir.join("exported.m3u8");
    export_m3u8_to_file(&lib, report.playlist_id, &exported_m3u, true).unwrap();
    let exported_text = fs::read_to_string(&exported_m3u).unwrap();
    assert!(exported_text.starts_with("#EXTM3U\n"));
    assert!(exported_text.contains("#EXTINF:"));
    assert!(exported_text.contains("../Music/tagged/01-sunrise.flac"));

    // Later scan finds the missing file (`later/01-rain.ogg`) -> existing relink logic links it!
    fs::create_dir_all(later_path.parent().unwrap()).unwrap();
    fs::copy(fixtures_dir().join("folder-cover/01-rain.ogg"), &later_path).unwrap();
    scan(
        std::slice::from_ref(&music_root),
        &mut lib,
        &covers_dir,
        |_| {},
    )
    .unwrap();

    let entries = lib.playlist_entries(report.playlist_id).unwrap();
    assert!(
        entries.iter().all(|e| !e.is_missing()),
        "later scan should relink the previously missing entry: {entries:#?}"
    );
}
