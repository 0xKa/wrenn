use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use wrenn_core::{Library, NewPlaylistEntry, ScanProgress, UNKNOWN_ARTIST, scan, scan_cancellable};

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
fn scans_fixtures_checks_tags_fallbacks_covers_and_incremental_rescan() {
    let tmp = tempfile::tempdir().unwrap();
    let music_root = tmp.path().join("music");
    let covers_dir = tmp.path().join("covers");
    let db_path = tmp.path().join("library.db");

    copy_dir_recursive(&fixtures_dir(), &music_root);

    let mut lib = Library::open(&db_path).unwrap();
    let mut progress_events: Vec<ScanProgress> = Vec::new();

    let report = scan(
        std::slice::from_ref(&music_root),
        &mut lib,
        &covers_dir,
        |p| {
            progress_events.push(p);
        },
    )
    .unwrap();

    // 6 valid audio files (flac, mp3, ogg, opus, m4a, wav) + 1 corrupt.mp3.
    assert_eq!(report.added, 6);
    assert_eq!(report.updated, 0);
    assert_eq!(report.removed, 0);
    assert_eq!(report.unchanged, 0);
    assert_eq!(report.failed, 1);
    assert_eq!(progress_events.len(), 7);
    assert_eq!(progress_events.last().unwrap().scanned, 7);
    assert_eq!(progress_events.last().unwrap().total, 7);

    let tracks = lib.all_tracks().unwrap();
    assert_eq!(tracks.len(), 6);

    let find_by_file = |name: &str| {
        tracks
            .iter()
            .find(|t| t.path.file_name().and_then(|n| n.to_str()) == Some(name))
            .unwrap_or_else(|| panic!("missing track {name}"))
    };

    // 1. Tagged FLAC with embedded cover.
    let sunrise = find_by_file("01-sunrise.flac");
    assert_eq!(
        sunrise.title, "01-sunrise",
        "songs are called what their file is"
    );
    assert_eq!(sunrise.tag_title, "Sunrise");
    assert_eq!(sunrise.artist, "The Wrens");
    assert_eq!(sunrise.album, "Morning Songs");
    assert_eq!(sunrise.album_artist, "The Wrens");
    assert_eq!(sunrise.track_no, Some(1));
    assert_eq!(sunrise.disc_no, Some(1));
    assert_eq!(sunrise.year, Some(2023));
    assert_eq!(sunrise.genre.as_deref(), Some("Indie"));
    assert!(sunrise.duration_ms >= 200 && sunrise.duration_ms <= 500);
    let embedded_cover = sunrise
        .cover
        .as_ref()
        .expect("FLAC should have embedded cover");

    // 2. Tagged MP3 with diacritics and identical embedded cover -> deduped to same CoverId!
    let cafe = find_by_file("02-cafe.mp3");
    assert_eq!(cafe.tag_title, "Café");
    assert_eq!(cafe.artist, "Björk & Friends");
    assert_eq!(cafe.album, "Morning Songs");
    assert_eq!(cafe.album_artist, "The Wrens");
    assert_eq!(cafe.track_no, Some(2));
    assert_eq!(cafe.year, Some(2023));
    assert_eq!(cafe.cover.as_ref(), Some(embedded_cover));

    // 3 & 4. Ogg + Opus picking up folder-cover/cover.jpg, album_artist falling back to artist.
    let rain = find_by_file("01-rain.ogg");
    let wind = find_by_file("02-wind.opus");
    assert_eq!(rain.tag_title, "Rain");
    assert_eq!(rain.artist, "Cloudy");
    assert_eq!(rain.album, "Grey Sky");
    assert_eq!(rain.album_artist, "Cloudy");
    assert_eq!(rain.year, Some(2021));
    assert_eq!(wind.tag_title, "Wind");
    assert_eq!(wind.artist, "Cloudy");
    let folder_cover = rain
        .cover
        .as_ref()
        .expect("ogg should use folder cover.jpg");
    assert_eq!(wind.cover.as_ref(), Some(folder_cover));
    assert_ne!(folder_cover, embedded_cover);

    // Verify cover thumbnails on disk: exactly 2 unique JPEG files, both <= 256x256.
    let cover_files: Vec<PathBuf> = fs::read_dir(&covers_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(cover_files.len(), 2);

    let folder_thumb_path = covers_dir.join(format!("{}.jpg", folder_cover.as_str()));
    let (w, h) = image::image_dimensions(&folder_thumb_path).unwrap();
    assert!(w <= 256 && h <= 256, "expected <= 256x256, got {w}x{h}");
    assert_eq!(w, 256); // 320x200 scaled down preserving aspect ratio -> 256x160.
    assert_eq!(h, 160);

    // 5 & 6. Untagged M4A & WAV -> title from file stem, album from parent folder, artist fallback.
    let mystery = find_by_file("mystery-song.m4a");
    assert_eq!(mystery.title, "mystery-song");
    assert_eq!(mystery.album, "untagged");
    assert_eq!(mystery.artist, UNKNOWN_ARTIST);
    assert_eq!(mystery.album_artist, UNKNOWN_ARTIST);
    assert!(mystery.cover.is_none());

    let plain = find_by_file("plain-tone.wav");
    assert_eq!(plain.title, "plain-tone");
    assert_eq!(plain.album, "untagged");
    assert_eq!(plain.artist, UNKNOWN_ARTIST);
    assert!(plain.duration_ms >= 200 && plain.duration_ms <= 500);

    // Albums: Morning Songs (2 tracks), Grey Sky (2 tracks), untagged (2 tracks).
    let albums = lib.albums().unwrap();
    assert_eq!(albums.len(), 3);

    // Incremental rescan with no changes: 6 unchanged, 0 added/updated/removed, 1 failed.
    let second = scan(
        std::slice::from_ref(&music_root),
        &mut lib,
        &covers_dir,
        |_| {},
    )
    .unwrap();
    assert_eq!(second.added, 0);
    assert_eq!(second.updated, 0);
    assert_eq!(second.removed, 0);
    assert_eq!(second.unchanged, 6);
    assert_eq!(second.failed, 1);

    // Modify one file (replace plain-tone.wav with a copy of 01-sunrise.flac? Better: append a
    // trailing metadata byte or copy a valid file over plain-tone.wav with different size) and
    // delete another file (mystery-song.m4a), then add a new file.
    let deleted_path = music_root.join("untagged/mystery-song.m4a");
    fs::remove_file(&deleted_path).unwrap();

    // Overwrite plain-tone.wav with a slightly larger valid copy by duplicating its content?
    // Simpler: copy 01-rain.ogg over a new path AND rewrite plain-tone.wav with a modified RIFF
    // or copy 02-wind.opus's bytes? Better: copy 01-sunrise.flac to plain-tone.flac, and update
    // plain-tone.wav's mtime & size by appending a valid WAV padding chunk (JUNK chunk, 8 bytes).
    let wav_path = music_root.join("untagged/plain-tone.wav");
    let mut wav_bytes = fs::read(&wav_path).unwrap();
    // Append an 8-byte JUNK chunk ("JUNK" + size=0) and update RIFF header size.
    wav_bytes.extend_from_slice(b"JUNK\x00\x00\x00\x00");
    let new_riff_size = u32::try_from(wav_bytes.len() - 8).unwrap();
    wav_bytes[4..8].copy_from_slice(&new_riff_size.to_le_bytes());
    fs::write(&wav_path, &wav_bytes).unwrap();

    let extra_path = music_root.join("untagged/extra-copy.ogg");
    fs::copy(music_root.join("folder-cover/01-rain.ogg"), &extra_path).unwrap();

    let third = scan(
        std::slice::from_ref(&music_root),
        &mut lib,
        &covers_dir,
        |_| {},
    )
    .unwrap();
    assert_eq!(third.added, 1);
    assert_eq!(third.updated, 1);
    assert_eq!(third.removed, 1);
    assert_eq!(third.unchanged, 4);
    assert_eq!(third.failed, 1);
    assert_eq!(lib.all_tracks().unwrap().len(), 6);
}

#[test]
fn scan_skips_missing_root_without_deleting_its_tracks_and_scans_others() {
    let tmp = tempfile::tempdir().unwrap();
    let root_a = tmp.path().join("drive-a");
    let root_b = tmp.path().join("drive-b");
    let covers_dir = tmp.path().join("covers");
    copy_dir_recursive(&fixtures_dir().join("tagged"), &root_a);
    copy_dir_recursive(&fixtures_dir().join("untagged"), &root_b);

    let mut lib = Library::open_in_memory().unwrap();
    let initial = scan(std::slice::from_ref(&root_a), &mut lib, &covers_dir, |_| {}).unwrap();
    assert_eq!(initial.added, 2);
    assert!(initial.skipped_roots.is_empty());

    // Simulate drive-a being unmounted while drive-b is mounted.
    fs::remove_dir_all(&root_a).unwrap();
    let report = scan(
        &[root_a.clone(), root_b.clone()],
        &mut lib,
        &covers_dir,
        |_| {},
    )
    .unwrap();
    assert_eq!(report.skipped_roots, vec![root_a]);
    assert_eq!(report.added, 2);
    assert_eq!(report.removed, 0);
    // Tracks from the unmounted drive-a survive alongside the newly scanned drive-b tracks.
    assert_eq!(lib.all_tracks().unwrap().len(), 4);
}

#[test]
fn scan_preserves_tracks_under_unmounted_nested_root() {
    let tmp = tempfile::tempdir().unwrap();
    let parent_root = tmp.path().join("Music");
    let nested_root = parent_root.join("External");
    let covers_dir = tmp.path().join("covers");
    copy_dir_recursive(&fixtures_dir().join("tagged"), &parent_root.join("Local"));
    copy_dir_recursive(&fixtures_dir().join("folder-cover"), &nested_root);

    let mut lib = Library::open_in_memory().unwrap();
    lib.add_folder(&parent_root).unwrap();
    lib.add_folder(&nested_root).unwrap();

    let initial = scan(
        &[parent_root.clone(), nested_root.clone()],
        &mut lib,
        &covers_dir,
        |_| {},
    )
    .unwrap();
    assert_eq!(initial.added, 4);
    assert!(initial.skipped_roots.is_empty());

    // Simulate USB drive mounted at `Music/External` being unmounted, and also delete one local
    // file under `Music/Local` to ensure deletion still works outside the skipped child root.
    fs::remove_dir_all(&nested_root).unwrap();
    fs::remove_file(parent_root.join("Local/02-cafe.mp3")).unwrap();

    let report = scan(
        &[parent_root.clone(), nested_root.clone()],
        &mut lib,
        &covers_dir,
        |_| {},
    )
    .unwrap();
    assert_eq!(report.skipped_roots, vec![nested_root.clone()]);
    assert_eq!(report.removed, 1);

    let remaining = lib.all_tracks().unwrap();
    assert_eq!(remaining.len(), 3);
    assert_eq!(
        remaining
            .iter()
            .filter(|t| t.path.starts_with(&nested_root))
            .count(),
        2,
        "tracks under unmounted nested root must survive parent scan"
    );
    assert_eq!(
        remaining
            .iter()
            .filter(|t| t.path.starts_with(parent_root.join("Local")))
            .count(),
        1
    );
}

#[test]
fn moving_and_renaming_files_inside_music_folder_relinks_playlist_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let music_root = tmp.path().join("Music");
    let covers_dir = tmp.path().join("covers");
    copy_dir_recursive(&fixtures_dir().join("tagged"), &music_root.join("tagged"));
    copy_dir_recursive(
        &fixtures_dir().join("untagged"),
        &music_root.join("untagged"),
    );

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
    assert_eq!(tracks.len(), 4);
    let sunrise = tracks
        .iter()
        .find(|t| t.path.ends_with("01-sunrise.flac"))
        .unwrap()
        .clone();
    let plain = tracks
        .iter()
        .find(|t| t.path.ends_with("plain-tone.wav"))
        .unwrap()
        .clone();
    let cafe = tracks
        .iter()
        .find(|t| t.path.ends_with("02-cafe.mp3"))
        .unwrap()
        .clone();

    let pl = lib.create_playlist("Moved Mix").unwrap();
    lib.set_playlist_entries(
        pl.id,
        &[
            NewPlaylistEntry::from_track(&sunrise),
            NewPlaylistEntry::from_track(&plain),
            NewPlaylistEntry::from_track(&cafe),
        ],
    )
    .unwrap();

    // 1. Move & rename tagged FLAC into a new subfolder.
    let moved_sunrise = music_root.join("archive/dawn-renamed.flac");
    fs::create_dir_all(moved_sunrise.parent().unwrap()).unwrap();
    fs::rename(&sunrise.path, &moved_sunrise).unwrap();

    // 2. Move untagged WAV to a different subfolder keeping filename.
    let moved_plain = music_root.join("archive/plain-tone.wav");
    fs::rename(&plain.path, &moved_plain).unwrap();

    // 3. Delete cafe outright; it should remain MISSING and not link to an unrelated track.
    fs::remove_file(&cafe.path).unwrap();

    let report = scan(
        std::slice::from_ref(&music_root),
        &mut lib,
        &covers_dir,
        |_| {},
    )
    .unwrap();
    assert_eq!(report.added, 2);
    assert_eq!(report.removed, 3);

    let entries = lib.playlist_entries(pl.id).unwrap();
    assert_eq!(entries.len(), 3);
    assert!(!entries[0].is_missing(), "moved+renamed FLAC must relink");
    assert_eq!(entries[0].path, moved_sunrise);
    assert!(!entries[1].is_missing(), "moved untagged WAV must relink");
    assert_eq!(entries[1].path, moved_plain);
    assert!(entries[2].is_missing(), "deleted track must remain missing");

    // Subsequent rescan sees moved files as unchanged and keeps playlist entries linked.
    let rescan = scan(
        std::slice::from_ref(&music_root),
        &mut lib,
        &covers_dir,
        |_| {},
    )
    .unwrap();
    assert_eq!(rescan.added, 0);
    assert_eq!(rescan.removed, 0);
    let entries_after = lib.playlist_entries(pl.id).unwrap();
    assert_eq!(entries_after[0].track_id, entries[0].track_id);
    assert_eq!(entries_after[1].track_id, entries[1].track_id);
    assert!(entries_after[2].is_missing());
}

#[test]
fn scan_cancellable_stops_before_writing_to_sqlite() {
    let tmp = tempfile::tempdir().unwrap();
    let music_root = tmp.path().join("Music");
    let covers_dir = tmp.path().join("covers");
    copy_dir_recursive(&fixtures_dir(), &music_root);

    let mut lib = Library::open_in_memory().unwrap();
    let cancel = AtomicBool::new(false);
    let report = scan_cancellable(
        std::slice::from_ref(&music_root),
        &mut lib,
        &covers_dir,
        &cancel,
        |p| {
            if p.scanned >= 1 {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    )
    .unwrap();
    assert!(report.cancelled);
    assert_eq!(report.added, 0);
    assert!(
        lib.all_tracks().unwrap().is_empty(),
        "cancelled scan must not commit partial rows to SQLite"
    );
}
