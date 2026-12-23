//! Preparing cover images and embedding them in generated songs of every supported format.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::id3::v2::Id3v2Tag;
use lofty::mp4::{Atom, AtomData, AtomIdent, Mp4File};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{TagExt, TagType};
use wrenn_core::{
    CoverFit, CoverSource, Error, Library, Track, preview_cover_removal, remove_embedded_cover,
    remove_track_cover, scan, set_embedded_cover, set_track_cover,
};

const SONGS: &[&str] = &[
    "song.flac",
    "song.mp3",
    "song-id3v24.mp3",
    "song.ogg",
    "song.opus",
    "song.m4a",
    "song-faststart.m4a",
    "song.wav",
    "song.aiff",
    "song.aac",
    "song.wv",
];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cover-fixtures")
        .join(name)
}

fn encode(image: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .into()
        .write_to(&mut Cursor::new(&mut bytes), format)
        .unwrap();
    bytes
}

fn solid(w: u32, h: u32, color: [u8; 3]) -> RgbImage {
    RgbImage::from_pixel(w, h, Rgb(color))
}

/// A wide image: red on the left third, green in the middle, blue on the right.
fn striped() -> RgbImage {
    RgbImage::from_fn(300, 100, |x, _| match x / 100 {
        0 => Rgb([255, 0, 0]),
        1 => Rgb([0, 255, 0]),
        _ => Rgb([0, 0, 255]),
    })
}

fn source(bytes: Vec<u8>) -> CoverSource {
    CoverSource::from_bytes(bytes).unwrap()
}

/// A scratch library with one folder of music.
struct Fixture {
    _tmp: tempfile::TempDir,
    music: PathBuf,
    covers: PathBuf,
    lib: Library,
}

impl Fixture {
    fn new(songs: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let music = tmp.path().join("music");
        let covers = tmp.path().join("covers");
        fs::create_dir_all(&music).unwrap();
        for song in songs {
            fs::copy(fixture(song), music.join(song)).unwrap();
        }
        let lib = Library::open(tmp.path().join("library.db")).unwrap();
        let mut this = Self {
            _tmp: tmp,
            music,
            covers,
            lib,
        };
        this.scan();
        this
    }

    fn scan(&mut self) -> wrenn_core::ScanReport {
        scan(
            std::slice::from_ref(&self.music),
            &mut self.lib,
            &self.covers,
            |_| {},
        )
        .unwrap()
    }

    fn track(&self, name: &str) -> Track {
        let path = self.music.join(name);
        self.lib
            .all_tracks()
            .unwrap()
            .into_iter()
            .find(|t| t.path == path)
            .unwrap()
    }

    fn leftovers(&self) -> Vec<String> {
        fs::read_dir(&self.music)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with(".wrenn"))
            .collect()
    }
}

fn details(t: &Track) -> impl PartialEq + std::fmt::Debug + use<> {
    (
        t.id,
        t.title.clone(),
        t.artist.clone(),
        t.album.clone(),
        t.album_artist.clone(),
        (t.track_no, t.year, t.duration_ms),
    )
}

#[test]
fn sets_replaces_and_removes_covers_in_every_format() {
    let mut fx = Fixture::new(SONGS);
    let jpeg = source(encode(solid(80, 80, [200, 30, 30]), ImageFormat::Jpeg))
        .prepare(CoverFit::CENTERED)
        .unwrap();
    let png = source(encode(solid(90, 90, [30, 30, 200]), ImageFormat::Png))
        .prepare(CoverFit::CENTERED)
        .unwrap();

    for song in SONGS {
        let before = fx.track(song);
        assert_eq!(before.title, "Tëst song", "{song}");
        assert_eq!(before.cover, None, "{song}");

        let first = set_track_cover(&mut fx.lib, &fx.covers, before.id, &jpeg)
            .unwrap_or_else(|e| panic!("{song}: {e}"));
        let first_cover = first.cover.clone().expect(song);
        assert_eq!(details(&first), details(&before), "{song}");

        let second = set_track_cover(&mut fx.lib, &fx.covers, before.id, &png)
            .unwrap_or_else(|e| panic!("{song}: {e}"));
        assert_ne!(second.cover, Some(first_cover), "{song}");
        assert_eq!(details(&second), details(&before), "{song}");
        // The old cover is replaced, not kept next to the new one.
        let bytes = fs::read(&before.path).unwrap();
        assert!(!contains(&bytes, &jpeg.bytes()[..60]), "{song}");

        let preview = preview_cover_removal(&before.path, &fx.covers).unwrap();
        assert!(preview.embedded, "{song}");
        assert_eq!(preview.after, None, "{song}");
        let removed = remove_track_cover(&mut fx.lib, &fx.covers, before.id)
            .unwrap_or_else(|e| panic!("{song}: {e}"));
        assert_eq!(removed.cover, None, "{song}");
        assert_eq!(details(&removed), details(&before), "{song}");
        assert!(matches!(
            remove_embedded_cover(&before.path),
            Err(Error::NoEmbeddedCover)
        ));
    }

    assert!(fx.leftovers().is_empty());
    // The library already knows the new file states, so nothing is scanned again.
    let report = fx.scan();
    assert_eq!(report.unchanged, SONGS.len());
}

/// The bytes at the first audio chunk's offset in an MP4 file's `stco` table.
fn first_mp4_chunk(file: &[u8]) -> &[u8] {
    let stco = file.windows(4).position(|w| w == b"stco").unwrap();
    // Name, version and flags, entry count, then the offsets.
    let offset = file[stco + 12..stco + 16].try_into().unwrap();
    &file[u32::from_be_bytes(offset) as usize..]
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn audio_bytes_and_custom_tags_survive() {
    let fx = Fixture::new(SONGS);
    let cover = source(encode(solid(80, 80, [9, 99, 9]), ImageFormat::Jpeg))
        .prepare(CoverFit::Whole)
        .unwrap();
    for song in SONGS {
        let path = fx.music.join(song);
        if song.ends_with(".m4a") || song.ends_with(".wav") {
            // ffmpeg doesn't write custom tags to these.
            add_custom_tag(&path);
        }
        let original = fs::read(&path).unwrap();
        assert!(contains(&original, b"custom value"), "{song}");
        set_embedded_cover(&path, &cover).unwrap();
        let edited = fs::read(&path).unwrap();
        assert!(contains(&edited, cover.bytes()) || song.contains("ogg") || song.contains("opus"));
        // Ogg pages are renumbered, so their audio is compared by the tag and duration checks.
        if song.ends_with(".m4a") {
            // Growing the tags can move the audio, and the chunk table must follow it.
            assert_eq!(
                first_mp4_chunk(&edited)[..64],
                first_mp4_chunk(&original)[..64],
                "{song}: audio changed"
            );
        } else if !song.ends_with(".ogg") && !song.ends_with(".opus") {
            let middle = original.len() * 6 / 10;
            let sample = &original[middle..middle + 200];
            assert!(contains(&edited, sample), "{song}: audio changed");
        }
        assert!(contains(&edited, b"custom value"), "{song}: tag lost");
    }
}

fn add_custom_tag(path: &Path) {
    let options = lofty::config::WriteOptions::new();
    let mut file = fs::File::open(path).unwrap();
    let parse = lofty::config::ParseOptions::new();
    if path.extension().unwrap() == "wav" {
        let mut tag = Id3v2Tag::new();
        tag.insert_user_text("keepme".to_owned(), "custom value".to_owned());
        // UTF-8 rather than UTF-16, so the test can search for the text.
        tag.save_to_path(path, options).unwrap();
        return;
    }
    let mut ilst = Mp4File::read_from(&mut file, parse)
        .unwrap()
        .remove_ilst()
        .unwrap();
    ilst.insert(Atom::new(
        AtomIdent::Freeform {
            mean: "com.apple.iTunes".into(),
            name: "keepme".into(),
        },
        AtomData::UTF8("custom value".to_owned()),
    ));
    ilst.save_to_path(path, options).unwrap();
}

/// Replaces a file's ID3v2 tag with a hand-written one of these frames.
fn with_id3v2(original: &[u8], major: u8, frames: &[(&str, &[u8])]) -> Vec<u8> {
    let size = |bytes: &[u8]| {
        bytes
            .iter()
            .fold(0_usize, |n, b| (n << 7) | usize::from(*b))
    };
    let audio = &original[10 + size(&original[6..10])..];
    let mut body = Vec::new();
    for (id, data) in frames {
        body.extend_from_slice(id.as_bytes());
        let len = (data.len() as u32).to_be_bytes();
        if major == 2 {
            body.extend_from_slice(&len[1..]);
        } else {
            body.extend_from_slice(&len);
            body.extend_from_slice(&[0, 0]);
        }
        body.extend_from_slice(data);
    }
    let len = body.len();
    let mut file = vec![b'I', b'D', b'3', major, 0, 0];
    file.extend([21, 14, 7, 0].map(|shift| ((len >> shift) & 0x7f) as u8));
    file.extend(body);
    file.extend_from_slice(audio);
    file
}

#[test]
fn newer_fields_in_an_older_id3_tag_survive() {
    let fx = Fixture::new(&["song.mp3"]);
    let path = fx.music.join("song.mp3");
    let volume: &[u8] = b"album\0\x01\x02\x00\x00";
    let tagged = with_id3v2(
        &fs::read(&path).unwrap(),
        3,
        &[
            ("TIT2", b"\0Title"),
            ("TPE1", b"\0The Artist"),
            ("TSOP", b"\0Artist, The"),
            ("TYER", b"\x002021"),
            ("RVA2", volume),
        ],
    );
    fs::write(&path, &tagged).unwrap();
    let cover = source(encode(solid(80, 80, [9, 9, 9]), ImageFormat::Png))
        .prepare(CoverFit::CENTERED)
        .unwrap();
    set_embedded_cover(&path, &cover).unwrap();
    remove_embedded_cover(&path).unwrap();
    let edited = fs::read(&path).unwrap();
    assert!(contains(&edited, b"Artist, The"));
    assert!(contains(&edited, b"RVA2"));
    assert!(contains(&edited, volume));
    assert!(contains(&edited, b"2021"));

    // A plain 2.3 tag stays 2.3, which more players can read.
    let plain = with_id3v2(&tagged, 3, &[("TIT2", b"\0Title")]);
    fs::write(&path, plain).unwrap();
    set_embedded_cover(&path, &cover).unwrap();
    assert_eq!(fs::read(&path).unwrap()[3], 3);
}

#[test]
fn refuses_when_an_obsolete_field_would_be_lost() {
    let fx = Fixture::new(&["song.mp3"]);
    let path = fx.music.join("song.mp3");
    // ID3v2.2's encrypted frame has no later equivalent.
    let old = with_id3v2(
        &fs::read(&path).unwrap(),
        2,
        &[("TT2", b"\0Title"), ("CRM", b"owner\0text\0data")],
    );
    fs::write(&path, &old).unwrap();
    let cover = source(encode(solid(80, 80, [9, 9, 9]), ImageFormat::Png))
        .prepare(CoverFit::CENTERED)
        .unwrap();
    let err = set_embedded_cover(&path, &cover).unwrap_err();
    assert!(err.to_string().contains("tags would have been lost"));
    assert_eq!(fs::read(&path).unwrap(), old);
}

#[test]
fn songs_without_tags_can_get_and_lose_a_cover() {
    let fx = Fixture::new(&["song.flac", "song.aac"]);
    let cover = source(encode(solid(80, 80, [9, 9, 9]), ImageFormat::Png))
        .prepare(CoverFit::CENTERED)
        .unwrap();
    for (song, tag) in [
        ("song.flac", TagType::VorbisComments),
        ("song.aac", TagType::Id3v2),
    ] {
        let path = fx.music.join(song);
        tag.remove_from_path(&path, lofty::config::WriteOptions::new())
            .unwrap();
        set_embedded_cover(&path, &cover).unwrap_or_else(|e| panic!("{song}: {e}"));
        remove_embedded_cover(&path).unwrap_or_else(|e| panic!("{song}: {e}"));
        assert!(!contains(&fs::read(&path).unwrap(), cover.bytes()));
    }
}

#[test]
fn removing_an_mp4_cover_keeps_the_next_picture() {
    let fx = Fixture::new(&["song.m4a"]);
    let path = fx.music.join("song.m4a");
    let mut file = fs::File::open(&path).unwrap();
    let mut ilst = Mp4File::read_from(&mut file, lofty::config::ParseOptions::new())
        .unwrap()
        .remove_ilst()
        .unwrap();
    let front = encode(solid(40, 40, [250, 1, 1]), ImageFormat::Png);
    let back = encode(solid(41, 41, [1, 250, 1]), ImageFormat::Png);
    for data in [&front, &back] {
        ilst.insert_picture(
            Picture::unchecked(data.clone())
                .mime_type(MimeType::Png)
                .build(),
        );
    }
    ilst.save_to_path(&path, lofty::config::WriteOptions::new())
        .unwrap();

    let preview = preview_cover_removal(&path, &fx.covers).unwrap();
    assert!(preview.after.is_some());
    remove_embedded_cover(&path).unwrap();
    let edited = fs::read(&path).unwrap();
    assert!(!contains(&edited, &front));
    assert!(contains(&edited, &back));
}

#[test]
fn removing_a_cover_keeps_other_pictures_and_falls_back_to_the_folder() {
    let mut fx = Fixture::new(&["song.mp3", "song.flac"]);
    fs::write(
        fx.music.join("cover.jpg"),
        encode(solid(50, 50, [1, 200, 1]), ImageFormat::Jpeg),
    )
    .unwrap();
    let artist = encode(solid(40, 40, [250, 250, 1]), ImageFormat::Png);
    let mp3 = fx.music.join("song.mp3");
    let mut tagged = lofty::read_from_path(&mp3).unwrap();
    let tag = tagged.primary_tag_mut().unwrap();
    tag.push_picture(
        Picture::unchecked(artist.clone())
            .pic_type(PictureType::Artist)
            .mime_type(MimeType::Png)
            .build(),
    );
    tag.save_to_path(&mp3, lofty::config::WriteOptions::new())
        .unwrap();
    fx.scan();

    let cover = source(encode(solid(80, 80, [200, 30, 30]), ImageFormat::Jpeg))
        .prepare(CoverFit::CENTERED)
        .unwrap();
    for song in ["song.mp3", "song.flac"] {
        let id = fx.track(song).id;
        set_track_cover(&mut fx.lib, &fx.covers, id, &cover).unwrap();
        let path = fx.music.join(song);
        let preview = preview_cover_removal(&path, &fx.covers).unwrap();
        let removed = remove_track_cover(&mut fx.lib, &fx.covers, id).unwrap();
        assert!(preview.embedded);
        assert!(preview.after.is_some());
        assert_eq!(removed.cover, preview.after);
    }
    assert!(contains(&fs::read(&mp3).unwrap(), &artist));

    // Only the folder image is left for the FLAC, so there is nothing to remove from it.
    let preview = preview_cover_removal(&fx.music.join("song.flac"), &fx.covers).unwrap();
    assert!(!preview.embedded);
}

#[test]
fn failures_leave_the_song_unchanged() {
    let mut fx = Fixture::new(&["song.mp3"]);
    let cover = source(encode(solid(80, 80, [9, 9, 9]), ImageFormat::Png))
        .prepare(CoverFit::CENTERED)
        .unwrap();
    let track = fx.track("song.mp3");
    let original = fs::read(&track.path).unwrap();

    let mut permissions = fs::metadata(&track.path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&track.path, permissions).unwrap();
    let err = set_track_cover(&mut fx.lib, &fx.covers, track.id, &cover).unwrap_err();
    assert_eq!(err.to_string(), "the file is read-only");
    assert_eq!(fs::read(&track.path).unwrap(), original);

    let broken = fx.music.join("broken.mp3");
    fs::write(&broken, b"this is not a song").unwrap();
    assert!(set_embedded_cover(&broken, &cover).is_err());
    assert_eq!(fs::read(&broken).unwrap(), b"this is not a song");
    assert!(set_embedded_cover(&fx.music.join("missing.mp3"), &cover).is_err());
    assert!(fx.leftovers().is_empty());
}

#[cfg(unix)]
#[test]
fn symlinks_and_permissions_survive() {
    use std::os::unix::fs::PermissionsExt;
    let fx = Fixture::new(&["song.flac"]);
    let real = fx.music.join("song.flac");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    let link = fx.music.join("link.flac");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    // Not every filesystem has extended attributes.
    let has_xattrs = xattr::set(&real, "user.baloo.rating", b"8").is_ok();

    let cover = source(encode(solid(80, 80, [9, 9, 9]), ImageFormat::Png))
        .prepare(CoverFit::CENTERED)
        .unwrap();
    set_embedded_cover(&link, &cover).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert!(contains(&fs::read(&real).unwrap(), cover.bytes()));
    let mode = fs::metadata(&real).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
    if has_xattrs {
        let rating = xattr::get(&real, "user.baloo.rating").unwrap();
        assert_eq!(rating.as_deref(), Some(b"8".as_slice()));
    }
}

#[test]
fn keeps_original_bytes_when_nothing_changes() {
    for format in [ImageFormat::Jpeg, ImageFormat::Png] {
        let bytes = encode(solid(120, 120, [1, 2, 3]), format);
        let data = source(bytes.clone()).prepare(CoverFit::CENTERED).unwrap();
        assert_eq!(data.bytes(), bytes);
        assert_eq!(data.is_png(), format == ImageFormat::Png);
        let wide = encode(striped(), format);
        let data = source(wide.clone()).prepare(CoverFit::Whole).unwrap();
        assert_eq!(data.bytes(), wide);
        assert_eq!(data.dimensions(), (300, 100));
    }
}

#[test]
fn crops_where_asked() {
    let src = source(encode(striped(), ImageFormat::Png));
    assert!(!src.is_square());
    for (position, color) in [(0.0, [255, 0, 0]), (0.5, [0, 255, 0]), (1.0, [0, 0, 255])] {
        let data = src.prepare(CoverFit::Crop { position }).unwrap();
        assert_eq!(data.dimensions(), (100, 100));
        let image = image::load_from_memory(data.bytes()).unwrap().to_rgb8();
        assert_eq!(image.get_pixel(1, 50).0, color);
        assert_eq!(image.get_pixel(98, 50).0, color);
    }
}

#[test]
fn shrinks_large_images_and_converts_webp() {
    let data = source(encode(solid(2400, 1200, [80, 90, 100]), ImageFormat::Jpeg))
        .prepare(CoverFit::Whole)
        .unwrap();
    assert_eq!(data.dimensions(), (2000, 1000));
    assert!(!data.is_png());

    let opaque = source(encode(solid(64, 64, [80, 90, 100]), ImageFormat::WebP));
    let data = opaque.prepare(CoverFit::CENTERED).unwrap();
    assert_eq!(
        image::guess_format(data.bytes()).unwrap(),
        ImageFormat::Jpeg
    );

    let clear = RgbaImage::from_pixel(64, 64, Rgba([255, 0, 0, 0]));
    let clear = source(encode(clear, ImageFormat::WebP));
    let data = clear.prepare(CoverFit::CENTERED).unwrap();
    assert_eq!(image::guess_format(data.bytes()).unwrap(), ImageFormat::Png);
    // Previews show transparency as white, like the thumbnails do.
    assert_eq!(clear.preview_rgba(8).2[..4], [255, 255, 255, 255]);
}

#[test]
fn applies_the_rotation_flag_of_photos() {
    // A minimal EXIF block that says "rotate 90 degrees clockwise" (orientation 6).
    let exif: &[u8] = b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    let plain = encode(striped(), ImageFormat::Jpeg);
    let mut rotated = plain[..2].to_vec();
    rotated.extend_from_slice(exif);
    rotated.extend_from_slice(&plain[2..]);
    let src = source(rotated);
    assert_eq!(src.dimensions(), (100, 300));
    let data = src.prepare(CoverFit::Whole).unwrap();
    let image = image::load_from_memory(data.bytes()).unwrap().to_rgb8();
    assert_eq!(image.dimensions(), (100, 300));
    assert!(image.get_pixel(50, 10).0[0] > 200, "red ends up on top");
}

#[test]
fn rejects_unusable_images() {
    let gif = b"GIF89a\x01\0\x01\0\0\0\0;".to_vec();
    let err = CoverSource::from_bytes(gif).err().unwrap();
    assert_eq!(err.to_string(), "use a JPEG, PNG or WebP image");
    let mut damaged = encode(striped(), ImageFormat::Png);
    damaged.truncate(60);
    let err = CoverSource::from_bytes(damaged).err().unwrap();
    assert_eq!(err.to_string(), "the image is damaged");
}

#[test]
fn an_album_shows_its_most_common_cover() {
    let songs = ["song.flac", "song.mp3", "song.ogg", "song.opus"];
    let mut fx = Fixture::new(&songs);
    for (song, color) in songs
        .iter()
        .zip([[1, 1, 1], [90, 1, 1], [90, 1, 1], [1, 1, 250]])
    {
        let cover = source(encode(solid(80, 80, color), ImageFormat::Png))
            .prepare(CoverFit::CENTERED)
            .unwrap();
        let id = fx.track(song).id;
        set_track_cover(&mut fx.lib, &fx.covers, id, &cover).unwrap();
    }
    let albums = fx.lib.albums().unwrap();
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].cover, fx.track("song.mp3").cover);
}
