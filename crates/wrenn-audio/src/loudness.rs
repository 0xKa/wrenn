//! How loud a song is along the way, for the seek bar.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use libmpv2::Mpv;
use libmpv2::events::Event;

use crate::mpv::isolate;

/// How many parts a song is measured in.
pub const LOUDNESS_PARTS: usize = 200;

/// Mono at this rate still has nearly all of the energy of music, and takes 8 KB a second.
const SAMPLE_RATE: i64 = 4000;
const CANCEL_CHECK_SECS: f64 = 0.1;

/// Decodes the song at `path` as fast as it can be read, without playing it, and returns how loud each
/// of its [`LOUDNESS_PARTS`] equal parts is. 255 is its loudest part. This takes about a second for a
/// normal song, so call it on a thread of its own.
///
/// `scratch` is a file that may be overwritten. It is deleted afterwards. Returns `None` if the song
/// can't be decoded, or if `cancel` is set in the meantime.
pub fn measure_loudness(path: &Path, scratch: &Path, cancel: &AtomicBool) -> Option<Vec<u8>> {
    let decoded = decode(path, scratch, cancel);
    let parts = decoded.and_then(|()| read_parts(scratch));
    let _ = std::fs::remove_file(scratch);
    parts
}

/// Writes the song to `scratch` as raw 16-bit samples.
fn decode(path: &Path, scratch: &Path, cancel: &AtomicBool) -> Option<()> {
    let (path, scratch) = (path.to_str()?, scratch.to_str()?);
    let mpv = Mpv::with_initializer(|init| {
        isolate(&init)?;
        init.set_option("ao", "pcm")?;
        init.set_option("ao-pcm-file", scratch)?;
        init.set_option("ao-pcm-waveheader", "no")?;
        init.set_option("audio-format", "s16")?;
        init.set_option("audio-channels", "mono")?;
        init.set_option("audio-samplerate", SAMPLE_RATE)?;
        init.set_option("ad-lavc-threads", 1_i64)?;
        Ok(())
    })
    .ok()?;
    mpv.command("loadfile", &[path]).ok()?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        match mpv.wait_event(CANCEL_CHECK_SECS) {
            None => {}
            Some(Ok(Event::EndFile(_))) => break,
            Some(Ok(Event::Shutdown) | Err(_)) => return None,
            Some(Ok(_)) => {}
        }
    }
    // The file is complete once mpv is gone.
    drop(mpv);
    Some(())
}

fn read_parts(samples: &Path) -> Option<Vec<u8>> {
    let file = File::open(samples).ok()?;
    let count = file.metadata().ok()?.len() / 2;
    parts(BufReader::new(file), count)
}

/// The loudness of each part of `count` 16-bit samples, compared to the loudest one.
fn parts(mut samples: impl Read, count: u64) -> Option<Vec<u8>> {
    if count < LOUDNESS_PARTS as u64 {
        return None;
    }
    let mut energy = [(0.0_f64, 0_u64); LOUDNESS_PARTS];
    let mut buffer = [0; 2];
    for i in 0..count {
        samples.read_exact(&mut buffer).ok()?;
        let sample = f64::from(i16::from_ne_bytes(buffer));
        let part = &mut energy[(i * LOUDNESS_PARTS as u64 / count) as usize];
        part.0 += sample * sample;
        part.1 += 1;
    }
    let levels = energy.map(|(sum, n)| (sum / n.max(1) as f64).sqrt());
    let loudest = levels.iter().copied().fold(0.0, f64::max).max(1.0);
    Some(
        levels
            .iter()
            .map(|level| (level / loudest * 255.0).round() as u8)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_ne_bytes()).collect()
    }

    #[test]
    fn parts_are_compared_to_the_loudest_one() {
        let samples: Vec<i16> = (0..4000)
            .map(|i| match i / 1000 {
                0 => 0,
                1 => 1000,
                2 => -2000,
                _ => 500,
            })
            .collect();
        let parts = parts(bytes(&samples).as_slice(), 4000).unwrap();
        assert_eq!(parts.len(), LOUDNESS_PARTS);
        assert_eq!(
            [parts[0], parts[60], parts[120], parts[199]],
            [0, 128, 255, 64]
        );
    }

    #[test]
    fn silence_and_tiny_files_are_fine() {
        assert_eq!(
            parts(bytes(&[0; 400]).as_slice(), 400),
            Some(vec![0; LOUDNESS_PARTS])
        );
        assert_eq!(parts(bytes(&[9; 20]).as_slice(), 20), None);
    }
}
