//! Renaming songs: the file, and everything the library knows about it.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use wrenn_core::{
    CoverFit, CoverSource, DataPaths, Library, NewPlaylistEntry, ScanReport, Track, TrackId,
    rename_song, restore_cover, scan, set_track_cover, undo_song_rename,
};

struct Music {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    paths: DataPaths,
    lib: Library,
}

impl Music {
    /// `Hello.flac`, whose stored title is "Sunrise", `Other.mp3`, and `Plain.wav` without tags.
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("music");
        fs::create_dir(&dir).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for (from, to) in [
            ("tagged/01-sunrise.flac", "Hello.flac"),
            ("tagged/02-cafe.mp3", "Other.mp3"),
            ("untagged/plain-tone.wav", "Plain.wav"),
        ] {
            fs::copy(fixtures.join(from), dir.join(to)).unwrap();
        }
        let paths = DataPaths::from_data_dir(tmp.path().join("data"));
        let lib = Library::open(&paths.db_path).unwrap();
        let mut music = Self {
            _tmp: tmp,
            dir,
            paths,
            lib,
        };
        assert_eq!(music.scan().added, 3);
        music
    }

    fn scan(&mut self) -> ScanReport {
        let roots = [self.dir.clone()];
        scan(&roots, &mut self.lib, &self.paths.covers_dir, |_| {}).unwrap()
    }

    fn track(&self, name: &str) -> Track {
        let path = self.dir.join(name);
        let tracks = self.lib.all_tracks().unwrap();
        tracks.into_iter().find(|t| t.path == path).unwrap()
    }

    fn files(&self) -> HashSet<String> {
        fs::read_dir(&self.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    fn rename(&mut self, id: TrackId, name: &str) -> Result<(), String> {
        rename_song(&mut self.lib, &self.paths, id, name)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

fn names(names: &[&str]) -> HashSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

#[test]
fn everything_about_a_song_follows_its_new_name_and_undo_brings_it_all_back() {
    let mut m = Music::new();
    let before = m.track("Hello.flac");
    let bytes = fs::read(&before.path).unwrap();
    let playlist = m.lib.create_playlist("Mix").unwrap().id;
    let entries = [NewPlaylistEntry::from_track(&before)];
    m.lib.append_playlist_entries(playlist, &entries).unwrap();
    m.lib.set_song_volume(&before.path, Some(40)).unwrap();

    let rename = rename_song(&mut m.lib, &m.paths, before.id, "Шома тигр")
        .unwrap()
        .unwrap();
    assert_eq!(
        m.files(),
        names(&["Шома тигр.flac", "Other.mp3", "Plain.wav"])
    );
    let after = m.track("Шома тигр.flac");
    assert_eq!(
        after,
        Track {
            path: rename.to.clone(),
            title: "Шома тигр".to_owned(),
            ..before.clone()
        },
        "only the name changes, not the ID or the stored title"
    );
    assert_eq!(fs::read(&after.path).unwrap(), bytes);
    let entry = m.lib.playlist_entries(playlist).unwrap().remove(0);
    assert_eq!(
        (entry.track_id, &entry.path),
        (Some(before.id), &after.path)
    );
    assert_eq!(entry.title, "Шома тигр");
    let volumes = m.lib.song_volumes().unwrap();
    assert_eq!(volumes, [(after.path.clone(), 40)].into());
    let report = m.scan();
    assert_eq!((report.unchanged, report.added, report.removed), (3, 0, 0));

    undo_song_rename(&mut m.lib, &m.paths, &rename).unwrap();
    assert_eq!(m.track("Hello.flac"), before);
    assert_eq!(m.lib.song_volumes().unwrap(), [(before.path, 40)].into());
    assert!(
        undo_song_rename(&mut m.lib, &m.paths, &rename).is_err(),
        "a rename is undone once"
    );
}

#[test]
fn another_file_is_never_replaced() {
    let mut m = Music::new();
    let song = m.track("Hello.flac");
    let plain = m.track("Plain.wav");
    // Not in the library, so only the disk knows about it.
    fs::write(m.dir.join("Taken.flac"), b"keep me").unwrap();
    m.lib.set_song_volume(&plain.path, Some(20)).unwrap();

    let err = m.rename(song.id, "Taken").unwrap_err();
    assert!(err.contains("already has this name"), "{err}");
    assert_eq!(fs::read(m.dir.join("Taken.flac")).unwrap(), b"keep me");
    assert_eq!(m.track("Hello.flac"), song);

    // A song of another type can have the same name.
    m.rename(song.id, "Plain").unwrap();
    assert_eq!(
        m.files(),
        names(&["Plain.flac", "Plain.wav", "Other.mp3", "Taken.flac"])
    );
    assert_eq!(m.track("Plain.wav"), plain);
    assert_eq!(m.lib.song_volumes().unwrap(), [(plain.path, 20)].into());
}

#[test]
fn a_failed_rename_leaves_the_library_as_it_was() {
    let mut m = Music::new();
    let song = m.track("Hello.flac");
    for name in ["", "AC/DC", "../Hello"] {
        assert!(m.rename(song.id, name).is_err(), "{name:?}");
    }
    m.rename(song.id, "Hello").unwrap();
    assert_eq!(m.track("Hello.flac"), song);

    fs::remove_file(&song.path).unwrap();
    let err = m.rename(song.id, "Gone").unwrap_err();
    assert!(err.contains("isn't there anymore"), "{err}");
    assert_eq!(m.track("Hello.flac"), song);
}

#[test]
fn a_song_does_not_inherit_what_belonged_to_a_deleted_one() {
    let mut m = Music::new();
    let song = m.track("Hello.flac");
    m.lib
        .set_song_volume(&m.dir.join("Old.flac"), Some(5))
        .unwrap();
    m.rename(song.id, "Old").unwrap();
    assert!(m.lib.song_volumes().unwrap().is_empty());

    // Deleted, but still in the library because nothing was scanned since.
    fs::copy(m.dir.join("Old.flac"), m.dir.join("Second.flac")).unwrap();
    assert_eq!(m.scan().added, 1);
    fs::remove_file(m.dir.join("Second.flac")).unwrap();
    m.rename(song.id, "Second").unwrap();
    assert_eq!(m.track("Second.flac").id, song.id);
    let report = m.scan();
    assert_eq!((report.unchanged, report.removed), (3, 0));
}

#[test]
fn songs_without_a_stored_title_are_stored_under_the_new_name() {
    let mut m = Music::new();
    let song = m.track("Plain.wav");
    assert_eq!(song.tag_title, "Plain");
    m.rename(song.id, "Tone").unwrap();
    assert_eq!(m.track("Tone.wav").tag_title, "Tone");
}

#[test]
fn changing_only_upper_and_lower_case_works() {
    let mut m = Music::new();
    let song = m.track("Hello.flac");
    m.rename(song.id, "HELLO").unwrap();
    assert_eq!(m.track("HELLO.flac").id, song.id);
}

#[test]
fn a_previous_cover_can_still_be_restored_after_a_rename() {
    let mut m = Music::new();
    let song = m.track("Hello.flac");
    let red = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 0, 0]));
    let mut png = std::io::Cursor::new(Vec::new());
    red.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let data = CoverSource::from_bytes(png.into_inner())
        .unwrap()
        .prepare(CoverFit::Whole)
        .unwrap();
    set_track_cover(&mut m.lib, &m.paths, song.id, &data).unwrap();

    m.rename(song.id, "Goodbye").unwrap();
    let previous = m.lib.previous_cover(song.id).unwrap().unwrap();
    assert_eq!(previous.title, "Goodbye");
    restore_cover(&mut m.lib, &m.paths, previous.id, false).unwrap();
    assert_eq!(m.track("Goodbye.flac").cover, song.cover);
    assert_eq!(m.files().len(), 3);
}
