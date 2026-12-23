//! Cover images: decoding and preparing an image the user picked, and embedding it in (or removing
//! it from) an audio file without ever leaving a half-written song behind.

use std::fs::{self, File, OpenOptions};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, RgbImage};
use lofty::ape::{ApeFile, ApeItem, ApeTag};
use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::flac::FlacFile;
use lofty::id3::v2::{Frame, Id3v2Tag, Id3v2Version};
use lofty::iff::aiff::AiffFile;
use lofty::iff::wav::WavFile;
use lofty::mp4::{Ilst, Mp4File};
use lofty::mpeg::MpegFile;
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::{OggPictureStorage, OpusFile, SpeexFile, VorbisFile};
use lofty::picture::{MimeType, Picture, PictureInformation, PictureType};
use lofty::tag::{ItemValue, Tag, TagExt, TagType};
use lofty::wavpack::WavPackFile;

use crate::error::{Error, Result};
use crate::library::Library;
use crate::model::{CoverId, FileState, Track, TrackId};
use crate::scanner::{
    self, SharedCoverCache, embedded_pictures, pick_cover, read_file_state, read_tagged,
    track_from_tagged,
};

/// Image file extensions Wrenn accepts as covers (case-insensitive).
pub const SUPPORTED_COVER_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp"];

/// Longest side of an embedded cover; larger images are scaled down.
pub const MAX_EMBEDDED_COVER_SIDE: u32 = 2000;

/// Largest image file Wrenn reads as a cover.
const MAX_SOURCE_BYTES: u64 = 100 * 1024 * 1024;
/// Largest encoded cover. FLAC metadata blocks can't exceed 16 MiB.
const MAX_EMBEDDED_BYTES: usize = 10 * 1024 * 1024;
const MAX_SOURCE_SIDE: u32 = 16_384;
const EMBEDDED_JPEG_QUALITY: u8 = 92;
/// lofty counts an ID3v2 header as audio when it estimates the length of a raw AAC file, so adding
/// or removing the tag moves the result by a few milliseconds.
const AAC_DURATION_DRIFT_MS: u64 = 20;

/// Returns `true` if `path` has an image extension Wrenn accepts as a cover.
pub fn is_supported_cover_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        SUPPORTED_COVER_EXTENSIONS
            .iter()
            .any(|s| e.eq_ignore_ascii_case(s))
    })
}

/// How a cover image that isn't square is embedded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CoverFit {
    /// Crop to a square. `position` is where the square sits along the longer side, from `0.0`
    /// (left or top) to `1.0` (right or bottom); `0.5` is centred.
    Crop { position: f32 },
    /// Keep the whole image in its own shape.
    Whole,
}

impl CoverFit {
    /// A centred square crop.
    pub const CENTERED: Self = Self::Crop { position: 0.5 };
}

/// A decoded image the user picked as a cover, upright and ready to preview or embed.
pub struct CoverSource {
    image: DynamicImage,
    /// Original file bytes, when they can be embedded untouched (upright JPEG or PNG).
    original: Option<(Vec<u8>, ImageFormat)>,
}

impl CoverSource {
    /// Reads and decodes a JPEG, PNG or WebP file, detected by content rather than extension.
    pub fn open(path: &Path) -> Result<Self> {
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            return Err(Error::CoverImage("it isn't a file".to_owned()));
        }
        if meta.len() > MAX_SOURCE_BYTES {
            return Err(Error::CoverImage("the image is too large".to_owned()));
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_SOURCE_BYTES)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(bytes)
    }

    /// Decodes an in-memory JPEG, PNG or WebP image.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        let format = match image::guess_format(&bytes) {
            Ok(f @ (ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)) => f,
            _ => {
                return Err(Error::CoverImage(
                    "use a JPEG, PNG or WebP image".to_owned(),
                ));
            }
        };
        let unreadable = |_| Error::CoverImage("the image is damaged".to_owned());

        let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_SOURCE_SIDE);
        limits.max_image_height = Some(MAX_SOURCE_SIDE);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(|err| match err {
            image::ImageError::Limits(_) => Error::CoverImage("the image is too large".to_owned()),
            other => unreadable(other),
        })?;
        // Phone photos are often stored sideways with a rotation flag that players ignore.
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let mut image = DynamicImage::from_decoder(decoder).map_err(|err| match err {
            image::ImageError::Limits(_) => Error::CoverImage("the image is too large".to_owned()),
            other => unreadable(other),
        })?;
        image.apply_orientation(orientation);

        let embeddable = format != ImageFormat::WebP && orientation == Orientation::NoTransforms;
        Ok(Self {
            image,
            original: embeddable.then_some((bytes, format)),
        })
    }

    /// Wraps raw RGBA8 pixels, for generated covers. `None` if the length doesn't match.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let image = image::RgbaImage::from_raw(width, height, rgba)?;
        Some(Self {
            image: DynamicImage::ImageRgba8(image),
            original: None,
        })
    }

    /// Width and height in pixels, after rotation.
    pub fn dimensions(&self) -> (u32, u32) {
        self.image.dimensions()
    }

    /// Whether the image is square, so [`CoverFit`] makes no difference.
    pub fn is_square(&self) -> bool {
        let (w, h) = self.dimensions();
        w == h
    }

    /// The whole image as opaque RGBA8 no larger than `max_side`, for an on-screen preview.
    pub fn preview_rgba(&self, max_side: u32) -> (u32, u32, Vec<u8>) {
        let (w, h) = self.dimensions();
        let small = if w.max(h) > max_side {
            flatten(&self.image.thumbnail(max_side, max_side))
        } else {
            flatten(&self.image)
        };
        let rgba = DynamicImage::ImageRgb8(small).to_rgba8();
        (rgba.width(), rgba.height(), rgba.into_raw())
    }

    /// Crops, scales and encodes the image for embedding. An upright JPEG or PNG that needs no
    /// change is embedded byte for byte.
    pub fn prepare(&self, fit: CoverFit) -> Result<CoverData> {
        let (w, h) = self.dimensions();
        let side = w.min(h);
        let crop = match fit {
            CoverFit::Crop { position } if w != h => {
                let position = if position.is_finite() {
                    position.clamp(0.0, 1.0)
                } else {
                    0.5
                };
                let offset = (f64::from(w.max(h) - side) * f64::from(position)).round() as u32;
                Some(if w > h { (offset, 0) } else { (0, offset) })
            }
            _ => None,
        };

        if crop.is_none()
            && w.max(h) <= MAX_EMBEDDED_COVER_SIDE
            && let Some((bytes, format)) = &self.original
            && bytes.len() <= MAX_EMBEDDED_BYTES
        {
            return Ok(CoverData {
                bytes: bytes.clone(),
                png: *format == ImageFormat::Png,
                width: w,
                height: h,
            });
        }

        let cropped = crop.map(|(x, y)| self.image.crop_imm(x, y, side, side));
        let image = cropped.as_ref().unwrap_or(&self.image);
        let scaled = (image.width().max(image.height()) > MAX_EMBEDDED_COVER_SIDE).then(|| {
            image.resize(
                MAX_EMBEDDED_COVER_SIDE,
                MAX_EMBEDDED_COVER_SIDE,
                image::imageops::FilterType::Lanczos3,
            )
        });
        let image = scaled.as_ref().unwrap_or(image);

        let was_png = matches!(self.original, Some((_, ImageFormat::Png)));
        if was_png || is_transparent(image) {
            let mut bytes = Vec::new();
            // 8 bits per channel: 16-bit covers are large and poorly supported.
            let eight_bit = if image.color().has_alpha() {
                DynamicImage::ImageRgba8(image.to_rgba8())
            } else {
                DynamicImage::ImageRgb8(image.to_rgb8())
            };
            eight_bit
                .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
                .map_err(|err| Error::CoverImage(err.to_string()))?;
            if bytes.len() <= MAX_EMBEDDED_BYTES {
                return Ok(CoverData {
                    bytes,
                    png: true,
                    width: image.width(),
                    height: image.height(),
                });
            }
        }

        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, EMBEDDED_JPEG_QUALITY)
            .encode_image(&flatten(image))
            .map_err(|err| Error::CoverImage(err.to_string()))?;
        Ok(CoverData {
            bytes,
            png: false,
            width: image.width(),
            height: image.height(),
        })
    }
}

/// An encoded JPEG or PNG ready to be embedded in audio files.
#[derive(Clone, PartialEq, Eq)]
pub struct CoverData {
    bytes: Vec<u8>,
    png: bool,
    width: u32,
    height: u32,
}

impl CoverData {
    /// The encoded image file.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// `true` for PNG, `false` for JPEG.
    pub fn is_png(&self) -> bool {
        self.png
    }

    /// Width and height in pixels.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn picture(&self) -> Picture {
        Picture::unchecked(self.bytes.clone())
            .pic_type(PictureType::CoverFront)
            .mime_type(if self.png {
                MimeType::Png
            } else {
                MimeType::Jpeg
            })
            .build()
    }

    fn information(&self) -> PictureInformation {
        PictureInformation {
            width: self.width,
            height: self.height,
            color_depth: 24,
            num_colors: 0,
        }
    }
}

fn is_transparent(image: &DynamicImage) -> bool {
    image.color().has_alpha() && image.to_rgba8().pixels().any(|p| p.0[3] != 255)
}

/// Drops transparency by drawing the image over white, since JPEG can't store it.
pub(crate) fn flatten(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let over = |c: u8| {
            let a = u32::from(a);
            ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8
        };
        image::Rgb([over(r), over(g), over(b)])
    })
}

// ---- Library operations --------------------------------------------------------------------

/// What Wrenn would show for a song after its embedded cover is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverRemoval {
    /// `false` when the song has no picture of its own (its cover is the folder's image, or none).
    pub embedded: bool,
    /// The cover shown afterwards: another picture in the file, or the folder's cover image.
    /// Its thumbnail is already in the covers directory.
    pub after: Option<CoverId>,
}

/// Embeds `cover` as the front cover of the library track `id`, then re-indexes the track.
pub fn set_track_cover(
    lib: &mut Library,
    covers_dir: &Path,
    id: TrackId,
    cover: &CoverData,
) -> Result<Track> {
    let track = lib.track(id)?.ok_or(Error::TrackNotFound(id))?;
    set_embedded_cover(&track.path, cover)?;
    scanner::reindex_file(&track.path, lib, covers_dir)?;
    lib.track(id)?.ok_or(Error::TrackNotFound(id))
}

/// Removes the embedded cover of the library track `id`, then re-indexes the track.
///
/// Fails with [`Error::NoEmbeddedCover`] when the file has no picture of its own.
pub fn remove_track_cover(lib: &mut Library, covers_dir: &Path, id: TrackId) -> Result<Track> {
    let track = lib.track(id)?.ok_or(Error::TrackNotFound(id))?;
    remove_embedded_cover(&track.path)?;
    scanner::reindex_file(&track.path, lib, covers_dir)?;
    lib.track(id)?.ok_or(Error::TrackNotFound(id))
}

/// Works out what removing the embedded cover of `path` would leave, without changing the file.
pub fn preview_cover_removal(path: &Path, covers_dir: &Path) -> Result<CoverRemoval> {
    let tagged = read_tagged(path).map_err(Error::CoverWrite)?;
    let Some(plan) = RemovalPlan::new(&tagged) else {
        return Ok(CoverRemoval {
            embedded: false,
            after: None,
        });
    };
    fs::create_dir_all(covers_dir)?;
    let cache = SharedCoverCache::new(covers_dir);
    let after = match &plan.left {
        Some(bytes) => cache.store_bytes(bytes),
        None => path.parent().and_then(|dir| cache.folder_cover(dir)),
    };
    Ok(CoverRemoval {
        embedded: true,
        after,
    })
}

// ---- Editing audio files -------------------------------------------------------------------

/// Which pictures go when the cover is removed, and what is left to show.
struct RemovalPlan {
    types: Vec<PictureType>,
    left: Option<Vec<u8>>,
}

impl RemovalPlan {
    /// `None` when the file has no embedded picture at all.
    fn new(tagged: &TaggedFile) -> Option<Self> {
        let mut pictures = embedded_pictures(tagged);
        let shown = pick_cover(&pictures)?.pic_type();
        if tagged.file_type() == FileType::Mp4 {
            // MP4 pictures have no type: the first one is the cover, and the next takes over.
            let left = pictures.iter().flatten().nth(1).map(|p| p.data().to_vec());
            return Some(Self {
                types: vec![shown],
                left,
            });
        }
        // Many taggers store the front cover as "Other", so the two go together. Artist photos,
        // back covers and booklets stay.
        let types = if matches!(shown, PictureType::CoverFront | PictureType::Other) {
            vec![PictureType::CoverFront, PictureType::Other]
        } else {
            vec![shown]
        };
        for tag in &mut pictures {
            tag.retain(|p| !types.contains(&p.pic_type()));
        }
        let left = pick_cover(&pictures).map(|p| p.data().to_vec());
        Some(Self { types, left })
    }
}

/// Embeds `cover` as the front cover of the audio file at `path`, replacing the existing one.
pub fn set_embedded_cover(path: &Path, cover: &CoverData) -> Result<()> {
    let tagged = read_tagged(path).map_err(Error::CoverWrite)?;
    let has_front = embedded_pictures(&tagged)
        .iter()
        .flatten()
        .any(|p| p.pic_type() == PictureType::CoverFront);
    let mut replaced = vec![PictureType::CoverFront];
    if !has_front {
        // The current cover is stored as "Other"; replace it instead of leaving two covers.
        replaced.push(PictureType::Other);
    }
    edit_file(path, &tagged, &replaced, Some(cover), Some(cover.bytes()))
}

/// Removes the embedded cover from the audio file at `path`, keeping its other pictures.
pub fn remove_embedded_cover(path: &Path) -> Result<()> {
    let tagged = read_tagged(path).map_err(Error::CoverWrite)?;
    let plan = RemovalPlan::new(&tagged).ok_or(Error::NoEmbeddedCover)?;
    edit_file(path, &tagged, &plan.types, None, plan.left.as_deref())
}

/// Deletes its file on drop unless the file was moved into place.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Applies the change to a copy next to the song, checks the copy, then swaps it in.
fn edit_file(
    path: &Path,
    before: &TaggedFile,
    remove: &[PictureType],
    add: Option<&CoverData>,
    expected_cover: Option<&[u8]>,
) -> Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);

    // Replace the file itself, not a symlink pointing at it.
    let target = fs::canonicalize(path)?;
    let original_state = read_file_state(&target)?;
    if fs::metadata(&target)?.permissions().readonly() {
        return Err(Error::CoverWrite("the file is read-only".to_owned()));
    }
    let dir = target
        .parent()
        .ok_or_else(|| Error::InvalidPath(target.clone()))?;
    let temp = TempFile(dir.join(format!(
        ".wrenn-cover-{}-{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )));

    let attempt = |id3: Id3Version| -> Result<()> {
        fs::copy(&target, &temp.0)?;
        write_pictures(&temp.0, before, remove, add, id3).map_err(|err| {
            Error::CoverWrite(format!("this file's tags can't be changed ({err})"))
        })?;
        verify(path, original_state, before, &temp.0, expected_cover)
    };
    let result = attempt(Id3Version::Keep);
    let uses_id3 = matches!(
        before.file_type(),
        FileType::Mpeg | FileType::Aac | FileType::Aiff | FileType::Wav
    );
    if result.is_err() && uses_id3 {
        // Many taggers put 2.4 fields such as sort names in a 2.3 tag. Only 2.4 can hold them.
        attempt(Id3Version::V4)?;
    } else {
        result?;
    }
    copy_xattrs(&target, &temp.0);
    OpenOptions::new().write(true).open(&temp.0)?.sync_all()?;

    if read_file_state(&target)? != original_state {
        return Err(Error::CoverWrite(
            "another app changed the file at the same time".to_owned(),
        ));
    }
    fs::rename(&temp.0, &target)?;
    // The rename itself reaches the disk with the directory. Not all filesystems support this.
    if let Ok(dir) = File::open(dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// The ID3v2 version to write.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Id3Version {
    /// The version the file has, or 2.3 for a new tag.
    Keep,
    V4,
}

/// Keeps extended attributes such as Dolphin's ratings and tags, where supported.
#[cfg(unix)]
fn copy_xattrs(from: &Path, to: &Path) {
    let Ok(names) = xattr::list(from) else {
        return;
    };
    for name in names {
        if let Ok(Some(value)) = xattr::get(from, &name) {
            let _ = xattr::set(to, &name, &value);
        }
    }
}

#[cfg(not(unix))]
fn copy_xattrs(_from: &Path, _to: &Path) {}

/// Confirms that the edited copy has the expected cover and that nothing else was lost.
fn verify(
    path: &Path,
    state: FileState,
    before: &TaggedFile,
    edited: &Path,
    expected_cover: Option<&[u8]>,
) -> Result<()> {
    let failed = |what: &str| Error::CoverWrite(format!("{what}, so the song was left unchanged"));
    let after = read_tagged(edited).map_err(|_| failed("the edited copy couldn't be read"))?;

    if pick_cover(&embedded_pictures(&after))
        .map(|p| p.data().to_vec())
        .as_deref()
        != expected_cover
    {
        return Err(failed("the cover couldn't be changed in this file"));
    }
    // Same path for both, since missing tags fall back to file and folder names.
    let old = track_from_tagged(path, state, before, None);
    let mut new = track_from_tagged(path, state, &after, None);
    if before.file_type() == FileType::Aac
        && new.duration_ms.abs_diff(old.duration_ms) <= AAC_DURATION_DRIFT_MS
    {
        new.duration_ms = old.duration_ms;
    }
    if new != old {
        return Err(failed("the song's details would have changed"));
    }
    for tag in before.tags() {
        let kept = after.tag(tag.tag_type());
        let lost = tag
            .items()
            .any(|item| !kept.is_some_and(|t| t.items().any(|i| i == item)));
        if lost || (tag.tag_type() == TagType::Id3v2 && !keeps_id3_frames(tag, kept)) {
            return Err(failed("some of the song's tags would have been lost"));
        }
    }
    Ok(())
}

/// Whether every ID3v2 frame but the pictures is still there, including those that lofty's generic
/// tag has no field for, such as volume adjustments.
fn keeps_id3_frames(before: &Tag, after: Option<&Tag>) -> bool {
    let frames = |tag: &Tag| -> Vec<Frame<'static>> {
        Id3v2Tag::from(tag.clone())
            .into_iter()
            .filter(|frame| !matches!(frame, Frame::Picture(_)))
            .collect()
    };
    let after = after.map(frames).unwrap_or_default();
    frames(before).iter().all(|frame| after.contains(frame))
}

type LoftyResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Edits pictures through each format's own tag type, which keeps every other field as it is.
fn write_pictures(
    path: &Path,
    before: &TaggedFile,
    remove: &[PictureType],
    add: Option<&CoverData>,
    id3: Id3Version,
) -> LoftyResult<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let parse = ParseOptions::new();
    // Fail rather than shorten a field that doesn't fit.
    let options = WriteOptions::new().implicit_truncation(false);

    match before.file_type() {
        FileType::Flac => {
            let mut flac = FlacFile::read_from(&mut file, parse)?;
            // Read-only in lofty. Dropping it here only stops it from being written again.
            flac.remove_id3v2();
            if let Some(comments) = flac.vorbis_comments_mut() {
                edit_ogg_pictures(comments, remove, None)?;
            }
            edit_ogg_pictures(&mut flac, remove, add)?;
            if flac.vorbis_comments().is_none() && flac.pictures().is_empty() {
                // With neither, lofty writes nothing at all and the removed picture would stay.
                flac.set_vorbis_comments(VorbisComments::new());
            }
            rewind(&mut file)?;
            flac.save_to(&mut file, options)?;
        }
        FileType::Opus => {
            let mut opus = OpusFile::read_from(&mut file, parse)?;
            save_vorbis_comments(opus.vorbis_comments_mut(), &mut file, remove, add, options)?;
        }
        FileType::Vorbis => {
            let mut vorbis = VorbisFile::read_from(&mut file, parse)?;
            save_vorbis_comments(
                vorbis.vorbis_comments_mut(),
                &mut file,
                remove,
                add,
                options,
            )?;
        }
        FileType::Speex => {
            let mut speex = SpeexFile::read_from(&mut file, parse)?;
            save_vorbis_comments(speex.vorbis_comments_mut(), &mut file, remove, add, options)?;
        }
        FileType::Mp4 => {
            let mut mp4 = Mp4File::read_from(&mut file, parse)?;
            let mut ilst = mp4.remove_ilst().unwrap_or_else(Ilst::new);
            // MP4 pictures have no type: the first one is the cover.
            let kept: Vec<Picture> = ilst
                .pictures()
                .into_iter()
                .flatten()
                .skip(1)
                .cloned()
                .collect();
            ilst.remove_pictures();
            for picture in add.map(CoverData::picture).into_iter().chain(kept) {
                ilst.insert_picture(picture);
            }
            rewind(&mut file)?;
            ilst.save_to(&mut file, options)?;
        }
        FileType::Mpeg => {
            let mpeg = MpegFile::read_from(&mut file, parse)?;
            if let Some(ape) = mpeg.ape()
                && remove.iter().any(|t| ape_picture(ape, *t).is_some())
            {
                save_ape(ape.clone(), &mut file, remove, None, options)?;
            }
            save_id3v2(
                mpeg.id3v2().cloned(),
                before,
                &mut file,
                remove,
                add,
                (id3, options),
            )?;
        }
        FileType::Aac => {
            let tag = lofty::aac::AacFile::read_from(&mut file, parse)?
                .id3v2()
                .cloned();
            save_id3v2(tag, before, &mut file, remove, add, (id3, options))?;
        }
        FileType::Aiff => {
            let tag = AiffFile::read_from(&mut file, parse)?.id3v2().cloned();
            save_id3v2(tag, before, &mut file, remove, add, (id3, options))?;
        }
        FileType::Wav => {
            let tag = WavFile::read_from(&mut file, parse)?.id3v2().cloned();
            save_id3v2(tag, before, &mut file, remove, add, (id3, options))?;
        }
        FileType::WavPack => {
            let tag = WavPackFile::read_from(&mut file, parse)?.ape().cloned();
            let tag = tag.unwrap_or_else(|| seed_tag(before, TagType::Ape));
            save_ape(tag, &mut file, remove, add, options)?;
        }
        FileType::Ape => {
            let tag = ApeFile::read_from(&mut file, parse)?.ape().cloned();
            let tag = tag.unwrap_or_else(|| seed_tag(before, TagType::Ape));
            save_ape(tag, &mut file, remove, add, options)?;
        }
        _ => return Err("this audio format isn't supported".into()),
    }
    Ok(())
}

fn rewind(file: &mut File) -> std::io::Result<()> {
    std::io::Seek::rewind(file)
}

/// A new tag for a file that lacks its format's main one, filled from the tag it does have.
/// Players read the main tag first, so an empty one would hide the song's title and artist.
fn seed_tag<T: From<lofty::tag::Tag>>(before: &TaggedFile, tag_type: TagType) -> T {
    let mut tag = before
        .first_tag()
        .cloned()
        .unwrap_or_else(|| lofty::tag::Tag::new(tag_type));
    tag.re_map(tag_type);
    while !tag.pictures().is_empty() {
        tag.remove_picture(0);
    }
    T::from(tag)
}

fn edit_ogg_pictures(
    storage: &mut impl OggPictureStorage,
    remove: &[PictureType],
    add: Option<&CoverData>,
) -> LoftyResult<()> {
    let kept: Vec<_> = storage
        .remove_pictures()
        .into_iter()
        .filter(|(p, _)| !remove.contains(&p.pic_type()))
        .collect();
    let new = add.map(|c| (c.picture(), c.information()));
    for (picture, info) in new.into_iter().chain(kept) {
        storage.insert_picture(picture, Some(info))?;
    }
    Ok(())
}

fn save_vorbis_comments(
    comments: &mut VorbisComments,
    file: &mut File,
    remove: &[PictureType],
    add: Option<&CoverData>,
    options: WriteOptions,
) -> LoftyResult<()> {
    edit_ogg_pictures(comments, remove, add)?;
    rewind(file)?;
    comments.save_to(file, options)?;
    Ok(())
}

fn save_id3v2(
    tag: Option<Id3v2Tag>,
    before: &TaggedFile,
    file: &mut File,
    remove: &[PictureType],
    add: Option<&CoverData>,
    (id3, mut options): (Id3Version, WriteOptions),
) -> LoftyResult<()> {
    let has_removed = tag.as_ref().is_some_and(|t| {
        t.into_iter().any(
            |frame| matches!(frame, Frame::Picture(p) if remove.contains(&p.picture.pic_type())),
        )
    });
    if add.is_none() && !has_removed {
        return Ok(());
    }
    // Older players and Windows only read 2.3, so new tags use it.
    options.use_id3v23(
        id3 == Id3Version::Keep
            && tag
                .as_ref()
                .is_none_or(|t| t.original_version() != Id3v2Version::V4),
    );
    let mut tag = tag.unwrap_or_else(|| seed_tag(before, TagType::Id3v2));
    for picture_type in remove {
        tag.remove_picture_type(*picture_type);
    }
    if let Some(cover) = add {
        tag.insert_picture(cover.picture());
    }
    rewind(file)?;
    tag.save_to(file, options)?;
    Ok(())
}

/// Reads a picture out of an APE tag, where lofty leaves pictures as unparsed binary items.
pub(crate) fn ape_picture(tag: &ApeTag, picture_type: PictureType) -> Option<Picture> {
    let key = picture_type.as_ape_key()?;
    match tag.get(key)?.value() {
        ItemValue::Binary(bytes) => Picture::from_ape_bytes(key, bytes).ok(),
        _ => None,
    }
}

fn save_ape(
    mut tag: ApeTag,
    file: &mut File,
    remove: &[PictureType],
    add: Option<&CoverData>,
    options: WriteOptions,
) -> LoftyResult<()> {
    for key in remove.iter().filter_map(PictureType::as_ape_key) {
        tag.remove(key);
    }
    if let Some(cover) = add {
        // APE stores a file name before the image, and some players need it to know the format.
        let mut value = if cover.png {
            b"cover.png\0".to_vec()
        } else {
            b"cover.jpg\0".to_vec()
        };
        value.extend_from_slice(&cover.bytes);
        tag.insert(ApeItem::new(
            "Cover Art (Front)".to_owned(),
            ItemValue::Binary(value),
        )?);
    }
    rewind(file)?;
    tag.save_to(file, options)?;
    Ok(())
}
