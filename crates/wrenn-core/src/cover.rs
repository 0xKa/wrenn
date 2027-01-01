//! Cover images: decoding and preparing an image the user picked, and embedding it in (or removing
//! it from) an audio file without ever leaving a half-written song behind.

use std::borrow::Cow;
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
use crate::paths::DataPaths;
use crate::previous_covers::{PictureId, PreviousCover, PreviousCoverId, UndoRecord, lock_covers};
use crate::scanner::{
    self, APE_PICTURE_TYPES, SharedCoverCache, embedded_pictures, pick_cover_by, read_file_state,
    read_tagged, track_from_tagged,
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

    /// The whole image as opaque RGBA8 no larger than `max_side`, scaled with care. Slower than
    /// [`Self::preview_rgba`], for a cover that is looked at closely.
    pub fn picture_rgba(&self, max_side: u32) -> (u32, u32, Vec<u8>) {
        let (w, h) = self.dimensions();
        if w.max(h) <= max_side {
            return self.preview_rgba(max_side);
        }
        let small = self
            .image
            .resize(max_side, max_side, image::imageops::FilterType::CatmullRom);
        let rgba = DynamicImage::ImageRgb8(flatten(&small)).to_rgba8();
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

/// Reads the picture that is the cover of the song at `path`: the one in the file, or else the cover
/// image of its folder. The covers directory only has small copies of these.
pub fn song_picture(path: &Path) -> Result<CoverSource> {
    let tagged = read_tagged(path).map_err(Error::CoverImage)?;
    let pictures = embedded_pictures(&tagged);
    if let Some(picture) = scanner::pick_cover(&pictures) {
        return CoverSource::from_bytes(picture.data().to_vec());
    }
    path.parent()
        .and_then(scanner::find_folder_cover_file)
        .ok_or_else(|| Error::CoverImage("the song has no cover".to_owned()))
        .and_then(|file| CoverSource::open(&file))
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

/// What restoring a song's previous cover would change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverRestoration {
    /// The song's cover now, read from the file. Its thumbnail is already in the covers directory.
    pub current: Option<CoverId>,
    /// The cover that comes back.
    pub previous: Option<CoverId>,
    /// `true` when the current cover isn't the one Wrenn put there.
    pub changed_elsewhere: bool,
}

/// A finished cover change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverChange {
    /// The song after the change.
    pub track: Track,
    /// The change to pass to [`restore_cover`] to undo it, or `None` when the song already had
    /// exactly this cover and nothing was changed.
    pub undo: Option<PreviousCoverId>,
}

/// Embeds `cover` as the front cover of the library track `id`, then re-indexes the track. The
/// replaced cover is saved first and can be restored.
pub fn set_track_cover(
    lib: &mut Library,
    paths: &DataPaths,
    id: TrackId,
    cover: &CoverData,
) -> Result<CoverChange> {
    let _lock = lock_covers(paths)?;
    let track = lib.track(id)?.ok_or(Error::TrackNotFound(id))?;
    let song = Song::read(&track.path)?;
    let edit = song.setting(cover);
    change_cover(lib, paths, track, &song, &edit)
}

/// Removes the embedded cover of the library track `id`, then re-indexes the track. The removed
/// cover is saved first and can be restored.
///
/// Fails with [`Error::NoEmbeddedCover`] when the file has no picture of its own.
pub fn remove_track_cover(
    lib: &mut Library,
    paths: &DataPaths,
    id: TrackId,
) -> Result<CoverChange> {
    let _lock = lock_covers(paths)?;
    let track = lib.track(id)?.ok_or(Error::TrackNotFound(id))?;
    let song = Song::read(&track.path)?;
    let edit = song.removing().ok_or(Error::NoEmbeddedCover)?;
    change_cover(lib, paths, track, &song, &edit)
}

/// Undoes the cover change `id`, then re-indexes the track. The cover this replaces is saved in
/// turn, so restoring again switches back.
///
/// Fails with [`Error::CoverChangedElsewhere`] when the song's cover isn't the one the change
/// left, unless `overwrite` is set.
pub fn restore_cover(
    lib: &mut Library,
    paths: &DataPaths,
    id: PreviousCoverId,
    overwrite: bool,
) -> Result<CoverChange> {
    let _lock = lock_covers(paths)?;
    let previous = lib
        .previous_covers()?
        .items
        .into_iter()
        .find(|p| p.id == id)
        .ok_or(Error::NoPreviousCover)?;
    let track_id = previous.track.ok_or(Error::NoPreviousCover)?;
    let track = lib.track(track_id)?.ok_or(Error::TrackNotFound(track_id))?;
    let record = lib.previous_record(id)?.ok_or(Error::NoPreviousCover)?;

    let song = Song::read(&track.path)?;
    let mut edit = PictureEdit {
        remove: record.take_out(),
        add: record.put_back(&paths.previous_covers_dir)?,
    };
    if song.shown().map(|p| p.hash.as_str()) != record.embedded_after.as_deref() {
        if !overwrite {
            return Err(Error::CoverChangedElsewhere);
        }
        // Whatever cover is there now makes way, as when the user sets or removes a cover.
        edit.remove.extend(if edit.add.is_empty() {
            song.removing().map(|e| e.remove).unwrap_or_default()
        } else {
            song.replaced_when_setting()
        });
    }
    change_cover(lib, paths, track, &song, &edit)
}

/// Works out what removing the embedded cover of `path` would leave, without changing the file.
pub fn preview_cover_removal(path: &Path, covers_dir: &Path) -> Result<CoverRemoval> {
    let song = Song::read(path)?;
    let Some(edit) = song.removing() else {
        return Ok(CoverRemoval {
            embedded: false,
            after: None,
        });
    };
    let after = song.expected(&edit);
    let cache = open_cache(covers_dir)?;
    Ok(CoverRemoval {
        embedded: true,
        after: song.shown_cover(&cache, &edit, shown(&after)),
    })
}

/// Works out what restoring `previous` would change, without changing the file.
pub fn preview_cover_restoration(
    previous: &PreviousCover,
    covers_dir: &Path,
) -> Result<CoverRestoration> {
    let song = Song::read(&previous.path)?;
    let cache = open_cache(covers_dir)?;
    Ok(CoverRestoration {
        current: song.shown_cover(&cache, &PictureEdit::default(), song.shown()),
        previous: previous.cover.clone(),
        changed_elsewhere: song.shown().map(|p| p.hash.as_str())
            != previous.embedded_after.as_deref(),
    })
}

fn open_cache(covers_dir: &Path) -> Result<SharedCoverCache<'_>> {
    fs::create_dir_all(covers_dir)?;
    Ok(SharedCoverCache::new(covers_dir))
}

/// Saves how to undo `edit`, applies it to the song, and re-indexes the track. The caller holds
/// [`lock_covers`] since before it read the song.
fn change_cover(
    lib: &mut Library,
    paths: &DataPaths,
    track: Track,
    song: &Song,
    edit: &PictureEdit,
) -> Result<CoverChange> {
    if song.unchanged_by(edit) {
        // Saving a "previous" cover that equals the current one would only lose the real one.
        return Ok(CoverChange { track, undo: None });
    }
    // Everything that commonly fails happens here, before anything is saved or changed.
    let prepared = song.prepare(edit)?;

    let record = {
        let cache = open_cache(&paths.covers_dir)?;
        UndoRecord {
            track: &track,
            cover: song.shown_cover(&cache, &PictureEdit::default(), song.shown()),
            embedded_after: shown(&song.expected(edit)).map(|p| p.hash.clone()),
            put_back: song.removed_by(edit),
            take_out: edit.add.iter().map(|p| song.id_of(p)).collect(),
        }
    };
    let dir = &paths.previous_covers_dir;
    let earlier = lib.previous_record_at(&track.path)?;
    let undo = lib.save_previous_cover(dir, &record).map_err(|err| {
        Error::CoverWrite(format!(
            "the old cover couldn't be saved ({err}), so the song was left unchanged"
        ))
    })?;
    if let Err(err) = prepared.swap_in() {
        // The error that matters is why the song couldn't be changed.
        let _ = lib.reinstate_previous_cover(dir, undo, earlier.as_ref());
        return Err(err);
    }
    // The song is done. Files the earlier record used are also cleared at the next cleanup.
    let _ = lib.clean_previous_covers(dir, |_| Ok(0));
    scanner::reindex_file(&track.path, lib, &paths.covers_dir)?;
    let track = lib.track(track.id)?.ok_or(Error::TrackNotFound(track.id))?;
    Ok(CoverChange {
        track,
        undo: Some(undo),
    })
}

// ---- Editing audio files -------------------------------------------------------------------

/// Exactly which pictures to take out of a song and which to put in.
#[derive(Default)]
struct PictureEdit {
    remove: Vec<PictureId>,
    add: Vec<Picture>,
}

impl PictureEdit {
    fn removes(&self, picture: &Picture) -> bool {
        self.remove.contains(&PictureId::of(picture))
    }
}

/// A song as it is on disk before a cover change.
struct Song {
    path: PathBuf,
    /// When this was read, to notice other apps changing the file afterwards.
    state: FileState,
    tagged: TaggedFile,
    /// Every embedded picture, grouped by tag with the format's main tag first.
    pictures: Vec<Vec<PictureId>>,
}

/// The one of `pictures` that is shown as the cover.
fn shown(pictures: &[Vec<PictureId>]) -> Option<&PictureId> {
    pick_cover_by(pictures, |p| p.picture_type)
}

impl Song {
    fn read(path: &Path) -> Result<Self> {
        let state = read_file_state(path)?;
        let tagged = read_tagged(path).map_err(Error::CoverWrite)?;
        let pictures = embedded_pictures(&tagged)
            .iter()
            .map(|tag| tag.iter().map(|p| PictureId::of(p)).collect())
            .collect();
        Ok(Self {
            path: path.to_owned(),
            state,
            tagged,
            pictures,
        })
    }

    fn shown(&self) -> Option<&PictureId> {
        shown(&self.pictures)
    }

    /// MP4 pictures have no type. The first one is the cover, and the next takes over from it.
    fn untyped(&self) -> bool {
        self.tagged.file_type() == FileType::Mp4
    }

    /// Identifies `picture` the way it will read back from this file.
    fn id_of(&self, picture: &Picture) -> PictureId {
        let mut id = PictureId::of(picture);
        if self.untyped() {
            id.picture_type = PictureType::Other;
        }
        id
    }

    fn of_types(&self, types: &[PictureType]) -> Vec<PictureId> {
        self.pictures
            .iter()
            .flatten()
            .filter(|p| types.contains(&p.picture_type))
            .cloned()
            .collect()
    }

    /// The pictures that make way for a new cover.
    fn replaced_when_setting(&self) -> Vec<PictureId> {
        if self.untyped() {
            return self.shown().cloned().into_iter().collect();
        }
        let front = self.of_types(&[PictureType::CoverFront]);
        if front.is_empty() {
            // The current cover is stored as "Other"; replace it instead of leaving two covers.
            return self.of_types(&[PictureType::Other]);
        }
        front
    }

    fn setting(&self, cover: &CoverData) -> PictureEdit {
        PictureEdit {
            remove: self.replaced_when_setting(),
            add: vec![cover.picture()],
        }
    }

    /// `None` when the file has no embedded picture at all.
    fn removing(&self) -> Option<PictureEdit> {
        let shown = self.shown()?;
        let remove = if self.untyped() {
            vec![shown.clone()]
        } else if matches!(
            shown.picture_type,
            PictureType::CoverFront | PictureType::Other
        ) {
            // Many taggers store the front cover as "Other", so the two go together. Artist
            // photos, back covers and booklets stay.
            self.of_types(&[PictureType::CoverFront, PictureType::Other])
        } else {
            self.of_types(&[shown.picture_type])
        };
        Some(PictureEdit {
            remove,
            add: Vec::new(),
        })
    }

    /// The song's pictures after `edit`.
    fn expected(&self, edit: &PictureEdit) -> Vec<Vec<PictureId>> {
        let mut remove = edit.remove.clone();
        let mut pictures: Vec<Vec<PictureId>> = self
            .pictures
            .iter()
            .map(|tag| {
                tag.iter()
                    .filter(|p| !take_match(&mut remove, p, self.untyped()))
                    .cloned()
                    .collect()
            })
            .collect();
        if pictures.is_empty() {
            pictures.push(Vec::new());
        }
        pictures[0].splice(0..0, edit.add.iter().map(|p| self.id_of(p)));
        pictures
    }

    /// Whether the song has the same pictures and cover after `edit`. Other apps store pictures in
    /// another order, which only means something in MP4.
    fn unchanged_by(&self, edit: &PictureEdit) -> bool {
        let after = self.expected(edit);
        if self.untyped() {
            return after == self.pictures;
        }
        let all_in = |a: &[Vec<PictureId>], b: &[Vec<PictureId>]| {
            a.iter()
                .flatten()
                .all(|p| b.iter().flatten().any(|q| p == q))
        };
        shown(&after) == self.shown()
            && all_in(&after, &self.pictures)
            && all_in(&self.pictures, &after)
    }

    /// The full pictures `edit` takes out, once each.
    fn removed_by(&self, edit: &PictureEdit) -> Vec<Picture> {
        let mut removed: Vec<Picture> = Vec::new();
        for picture in embedded_pictures(&self.tagged).iter().flatten() {
            let id = PictureId::of(picture);
            if edit.removes(picture) && !removed.iter().any(|r| PictureId::of(r) == id) {
                removed.push(picture.clone().into_owned());
            }
        }
        removed
    }

    /// Stores the thumbnail of `cover`, which is in the file or added by `edit`. Without one, the
    /// folder's cover image is shown.
    fn shown_cover(
        &self,
        cache: &SharedCoverCache<'_>,
        edit: &PictureEdit,
        cover: Option<&PictureId>,
    ) -> Option<CoverId> {
        let Some(cover) = cover else {
            return self.path.parent().and_then(|dir| cache.folder_cover(dir));
        };
        let embedded = embedded_pictures(&self.tagged);
        embedded
            .iter()
            .flatten()
            .map(Cow::as_ref)
            .chain(&edit.add)
            .find(|p| self.id_of(p) == *cover)
            .and_then(|p| cache.store_bytes(p.data()))
    }

    /// Applies `edit` to a copy next to the song and checks the copy.
    fn prepare(&self, edit: &PictureEdit) -> Result<PreparedSong> {
        static SEQ: AtomicU64 = AtomicU64::new(0);

        // Replace the file itself, not a symlink pointing at it.
        let target = fs::canonicalize(&self.path)?;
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

        let before = &self.tagged;
        let expected = self.expected(edit);
        let attempt = |id3: Id3Version| -> Result<()> {
            fs::copy(&target, &temp.0)?;
            write_pictures(&temp.0, before, edit, id3).map_err(|err| {
                Error::CoverWrite(format!("this file's tags can't be changed ({err})"))
            })?;
            verify(&self.path, self.state, before, &temp.0, &expected)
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
        Ok(PreparedSong {
            target,
            state: self.state,
            temp,
        })
    }
}

/// Whether `picture` is one of `remove`. For MP4 each entry of `remove` counts once, because the
/// same picture may be there twice and only the first is the cover.
fn take_match(remove: &mut Vec<PictureId>, picture: &PictureId, once: bool) -> bool {
    let Some(at) = remove.iter().position(|r| r == picture) else {
        return false;
    };
    if once {
        remove.remove(at);
    }
    true
}

/// Embeds `cover` as the front cover of the audio file at `path`, replacing the existing one.
/// The old cover isn't saved; see [`set_track_cover`].
pub fn set_embedded_cover(path: &Path, cover: &CoverData) -> Result<()> {
    let song = Song::read(path)?;
    song.prepare(&song.setting(cover))?.swap_in()
}

/// Removes the embedded cover from the audio file at `path`, keeping its other pictures.
/// The old cover isn't saved; see [`remove_track_cover`].
pub fn remove_embedded_cover(path: &Path) -> Result<()> {
    let song = Song::read(path)?;
    let edit = song.removing().ok_or(Error::NoEmbeddedCover)?;
    song.prepare(&edit)?.swap_in()
}

/// An edited and checked copy, ready to replace the song.
struct PreparedSong {
    target: PathBuf,
    state: FileState,
    temp: TempFile,
}

impl PreparedSong {
    fn swap_in(self) -> Result<()> {
        if read_file_state(&self.target)? != self.state {
            return Err(Error::CoverWrite(
                "another app changed the file at the same time".to_owned(),
            ));
        }
        fs::rename(&self.temp.0, &self.target)?;
        // The rename itself reaches the disk with the directory. Not all filesystems support this.
        if let Some(Ok(dir)) = self.target.parent().map(File::open) {
            let _ = dir.sync_all();
        }
        Ok(())
    }
}

/// Deletes its file on drop unless the file was moved into place.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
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
    expected: &[Vec<PictureId>],
) -> Result<()> {
    let failed = |what: &str| Error::CoverWrite(format!("{what}, so the song was left unchanged"));
    let after = read_tagged(edited).map_err(|_| failed("the edited copy couldn't be read"))?;

    let pictures: Vec<Vec<PictureId>> = embedded_pictures(&after)
        .iter()
        .map(|tag| tag.iter().map(|p| PictureId::of(p)).collect())
        .collect();
    if shown(&pictures).map(|p| &p.hash) != shown(expected).map(|p| &p.hash) {
        return Err(failed("the cover couldn't be changed in this file"));
    }
    if !expected
        .iter()
        .flatten()
        .all(|p| pictures.iter().flatten().any(|after| after == p))
    {
        return Err(failed("another picture in the file would have been lost"));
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
    edit: &PictureEdit,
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
                edit_ogg_pictures(comments, edit, false)?;
            }
            edit_ogg_pictures(&mut flac, edit, true)?;
            if flac.vorbis_comments().is_none() && flac.pictures().is_empty() {
                // With neither, lofty writes nothing at all and the removed picture would stay.
                flac.set_vorbis_comments(VorbisComments::new());
            }
            rewind(&mut file)?;
            flac.save_to(&mut file, options)?;
        }
        FileType::Opus => {
            let mut opus = OpusFile::read_from(&mut file, parse)?;
            save_vorbis_comments(opus.vorbis_comments_mut(), &mut file, edit, options)?;
        }
        FileType::Vorbis => {
            let mut vorbis = VorbisFile::read_from(&mut file, parse)?;
            save_vorbis_comments(vorbis.vorbis_comments_mut(), &mut file, edit, options)?;
        }
        FileType::Speex => {
            let mut speex = SpeexFile::read_from(&mut file, parse)?;
            save_vorbis_comments(speex.vorbis_comments_mut(), &mut file, edit, options)?;
        }
        FileType::Mp4 => {
            let mut mp4 = Mp4File::read_from(&mut file, parse)?;
            let mut ilst = mp4.remove_ilst().unwrap_or_else(Ilst::new);
            let mut remove = edit.remove.clone();
            let kept: Vec<Picture> = ilst
                .pictures()
                .into_iter()
                .flatten()
                .filter(|p| !take_match(&mut remove, &PictureId::of(p), true))
                .cloned()
                .collect();
            ilst.remove_pictures();
            // MP4 pictures have no type: the first one is the cover.
            for picture in edit.add.iter().cloned().chain(kept) {
                ilst.insert_picture(picture);
            }
            rewind(&mut file)?;
            ilst.save_to(&mut file, options)?;
        }
        FileType::Mpeg => {
            let mpeg = MpegFile::read_from(&mut file, parse)?;
            if let Some(ape) = mpeg.ape()
                && !removed_ape_keys(ape, edit).is_empty()
            {
                save_ape(ape.clone(), &mut file, edit, false, options)?;
            }
            save_id3v2(
                mpeg.id3v2().cloned(),
                before,
                &mut file,
                edit,
                (id3, options),
            )?;
        }
        FileType::Aac => {
            let tag = lofty::aac::AacFile::read_from(&mut file, parse)?
                .id3v2()
                .cloned();
            save_id3v2(tag, before, &mut file, edit, (id3, options))?;
        }
        FileType::Aiff => {
            let tag = AiffFile::read_from(&mut file, parse)?.id3v2().cloned();
            save_id3v2(tag, before, &mut file, edit, (id3, options))?;
        }
        FileType::Wav => {
            let tag = WavFile::read_from(&mut file, parse)?.id3v2().cloned();
            save_id3v2(tag, before, &mut file, edit, (id3, options))?;
        }
        FileType::WavPack => {
            let tag = WavPackFile::read_from(&mut file, parse)?.ape().cloned();
            let tag = tag.unwrap_or_else(|| seed_tag(before, TagType::Ape));
            save_ape(tag, &mut file, edit, true, options)?;
        }
        FileType::Ape => {
            let tag = ApeFile::read_from(&mut file, parse)?.ape().cloned();
            let tag = tag.unwrap_or_else(|| seed_tag(before, TagType::Ape));
            save_ape(tag, &mut file, edit, true, options)?;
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
    edit: &PictureEdit,
    add: bool,
) -> LoftyResult<()> {
    let kept: Vec<_> = storage
        .remove_pictures()
        .into_iter()
        .filter(|(p, _)| !edit.removes(p))
        .collect();
    let new = edit.add.iter().filter(|_| add).map(|p| {
        // Players read the picture itself, so one whose size can't be told goes in without it.
        let info = PictureInformation::from_picture(p).unwrap_or_default();
        (p.clone(), info)
    });
    for (picture, info) in new.chain(kept) {
        storage.insert_picture(picture, Some(info))?;
    }
    Ok(())
}

fn save_vorbis_comments(
    comments: &mut VorbisComments,
    file: &mut File,
    edit: &PictureEdit,
    options: WriteOptions,
) -> LoftyResult<()> {
    edit_ogg_pictures(comments, edit, true)?;
    rewind(file)?;
    comments.save_to(file, options)?;
    Ok(())
}

fn save_id3v2(
    tag: Option<Id3v2Tag>,
    before: &TaggedFile,
    file: &mut File,
    edit: &PictureEdit,
    (id3, mut options): (Id3Version, WriteOptions),
) -> LoftyResult<()> {
    let has_removed = tag.as_ref().is_some_and(|t| {
        t.into_iter()
            .any(|frame| matches!(frame, Frame::Picture(p) if edit.removes(&p.picture)))
    });
    if edit.add.is_empty() && !has_removed {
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
    // New pictures go before the others: without a front cover, the first picture is shown.
    let kept: Vec<Frame<'static>> = (&tag)
        .into_iter()
        .filter(|frame| matches!(frame, Frame::Picture(p) if !edit.removes(&p.picture)))
        .cloned()
        .collect();
    tag.retain(|frame| !matches!(frame, Frame::Picture(_)));
    for picture in &edit.add {
        tag.insert_picture(picture.clone());
    }
    for frame in kept {
        tag.insert(frame);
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

fn removed_ape_keys(tag: &ApeTag, edit: &PictureEdit) -> Vec<&'static str> {
    APE_PICTURE_TYPES
        .iter()
        .filter(|t| ape_picture(tag, **t).is_some_and(|p| edit.removes(&p)))
        .filter_map(PictureType::as_ape_key)
        .collect()
}

fn save_ape(
    mut tag: ApeTag,
    file: &mut File,
    edit: &PictureEdit,
    add: bool,
    options: WriteOptions,
) -> LoftyResult<()> {
    for key in removed_ape_keys(&tag, edit) {
        tag.remove(key);
    }
    for picture in edit.add.iter().filter(|_| add) {
        let picture_type = picture.pic_type();
        let key = picture_type
            .as_ape_key()
            .ok_or("this kind of picture can't be stored in this file")?;
        // APE stores a file name before the image, and some players need it to know the format.
        let name = picture.description().unwrap_or(match picture.mime_type() {
            Some(MimeType::Png) => "cover.png",
            _ => "cover.jpg",
        });
        let mut value = name.as_bytes().to_vec();
        value.push(0);
        value.extend_from_slice(picture.data());
        tag.insert(ApeItem::new(key.to_owned(), ItemValue::Binary(value))?);
    }
    rewind(file)?;
    tag.save_to(file, options)?;
    Ok(())
}
