//! A kept meeting's audio, for a few days, so that its phrases can be
//! heard again: to check by ear who a speaker is before naming them
//! (docs/decisions/2026-12-02-the-audio-is-kept-for-days.md).
//!
//! The pending folder's audio is raw, in files of 5 minutes, deleted as
//! the final segments pass them (pending.rs, `trim`). A meeting that keeps
//! its audio (`Saved::keep_audio`) has each of those files compressed
//! before it goes: Opus at 16 kbit/s (6 MB an hour a channel instead of
//! 115), engine codec.rs's upload framing, one file per 5 minutes
//! (`<channel>-<n>.lbo`, the channel by name, as the utterances name it),
//! into `<pending>/audio`. Once the meeting is kept that folder becomes
//! `<data>/meetings/<id>.audio` (history.rs), removed after the settings'
//! days (`history::expire_audio`) or with the meeting.
//!
//! Measured on the dev Mac (release): 5 minutes of a channel compress in
//! 2 s, once, off the runtime's threads (meeting.rs, `publisher`), into
//! 0.5 MB; a phrase is read by decoding only its 5 minutes (two at a
//! boundary), 70 ms whatever the meeting's length.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use logbook_engine::codec::{StreamDecoder, StreamEncoder};
use logbook_engine::protocol::SAMPLE_RATE;
use logbook_engine::recording::SEGMENT;

/// Enough to tell one voice from another by ear, at half the upload's.
const BITRATE: i32 = 16_000;

/// The file of `channel`'s `n`-th 5 minutes in `dir`.
pub fn path(dir: &Path, channel: &str, n: u64) -> PathBuf {
    // The channel names a file: nothing but letters, digits, - and _.
    let name: String = channel
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    dir.join(format!("{name}-{n}.lbo"))
}

/// Compresses the raw 16 kHz s16le file `pcm` into `out`, replaced whole:
/// a file cut by a crash is never left under its name.
pub fn compress(pcm: &Path, out: &Path) -> Result<()> {
    let bytes = std::fs::read(pcm).with_context(|| format!("could not read {}", pcm.display()))?;
    let samples: Vec<i16> = bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    let (mut encoder, mut data) = StreamEncoder::with_bitrate(samples.len() as u64, BITRATE)?;
    encoder.push(&samples, &mut data)?;
    encoder.finish(&mut data)?;
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("could not create {}", dir.display()))?;
    }
    let tmp = out.with_extension("lbo.tmp");
    std::fs::write(&tmp, &data)
        .and_then(|_| std::fs::rename(&tmp, out))
        .with_context(|| format!("could not write {}", out.display()))
}

/// `channel`'s samples [from, to) in seconds on the meeting's clock, as
/// floats at 16 kHz; silence where nothing was kept. None if nothing of
/// that range was.
pub fn read(dir: &Path, channel: &str, from: f64, to: f64) -> Result<Option<Vec<f32>>> {
    let rate = SAMPLE_RATE as f64;
    let start = (from.max(0.0) * rate) as u64;
    let end = (to.max(0.0) * rate) as u64;
    let mut out = vec![0f32; end.saturating_sub(start) as usize];
    let mut found = false;
    let mut n = start / SEGMENT;
    while n * SEGMENT < end {
        let file = path(dir, channel, n);
        match std::fs::read(&file) {
            Ok(bytes) => {
                let mut decoder = StreamDecoder::new()?;
                let mut samples = Vec::new();
                decoder
                    .push(&bytes, &mut samples)
                    .with_context(|| format!("could not read {}", file.display()))?;
                let first = n * SEGMENT;
                for (i, s) in samples.into_iter().enumerate() {
                    let at = first + i as u64;
                    if at >= start && at < end {
                        out[(at - start) as usize] = s;
                    }
                }
                found = true;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(e).with_context(|| format!("could not read {}", file.display()));
            }
        }
        n += 1;
    }
    Ok(found.then_some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phrase_is_read_back_across_two_files() {
        let dir = std::env::temp_dir().join(format!("logbook-clips-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The first 5 minutes silent, a tone over the next 10 s.
        let raw = dir.join("raw.pcm");
        let write = |samples: &[i16]| {
            let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
            std::fs::write(&raw, bytes).unwrap();
        };
        write(&vec![0i16; SEGMENT as usize]);
        compress(&raw, &path(&dir, "mic", 0)).unwrap();
        let tone: Vec<i16> = (0..160_000)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                ((t * 440.0 * std::f32::consts::TAU).sin() * 12_000.0) as i16
            })
            .collect();
        write(&tone);
        compress(&raw, &path(&dir, "mic", 1)).unwrap();
        // Well under the raw size.
        let size = std::fs::metadata(path(&dir, "mic", 1)).unwrap().len();
        assert!(size < 320_000 / 10, "{size} bytes");

        let clip = read(&dir, "mic", 299.0, 301.0).unwrap().unwrap();
        assert_eq!(clip.len(), 32_000);
        let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32;
        assert!(energy(&clip[..15_800]) < 1e-5);
        assert!(energy(&clip[16_400..]) > 0.05);
        // Past what was kept: silence; nothing kept at all: none.
        assert_eq!(
            read(&dir, "mic", 309.0, 311.0).unwrap().unwrap().len(),
            32_000
        );
        assert!(read(&dir, "system", 299.0, 301.0).unwrap().is_none());
        assert!(read(&dir, "mic", 900.0, 901.0).unwrap().is_none());
        assert_eq!(path(&dir, "../x", 0).file_name().unwrap(), "___x-0.lbo");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
