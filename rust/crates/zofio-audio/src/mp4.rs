//! Encoder padding in MP4 files.
//!
//! AAC encoders add silence before and after a song. MP4 files say how much, but Symphonia
//! 0.6 ignores it, which would leave gaps between tracks and make seeking slightly late.

use std::io::{self, Read, Seek, SeekFrom};

/// Artwork lives in the header too, so allow for large ones, but not for corrupt sizes.
const MAX_HEADER_BYTES: u64 = 64 * 1024 * 1024;

/// The part of the decoded audio that should be heard, in frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AudibleRange {
    pub start: u64,
    pub length: Option<u64>,
}

/// Returns `None` if the file is not an MP4 or does not describe its padding.
pub(crate) fn audible_range(
    file: &mut (impl Read + Seek),
    sample_rate: u32,
) -> io::Result<Option<AudibleRange>> {
    let Some(header) = read_header(file)? else {
        return Ok(None);
    };
    Ok(from_itunes_tag(&header).or_else(|| from_edit_list(&header, sample_rate)))
}

/// Reads the body of the top-level `moov` box.
fn read_header(file: &mut (impl Read + Seek)) -> io::Result<Option<Vec<u8>>> {
    let end = file.seek(SeekFrom::End(0))?;
    let mut position = 0;
    while position + 8 <= end {
        file.seek(SeekFrom::Start(position))?;
        let mut head = [0; 16];
        file.read_exact(&mut head[..8])?;
        let (mut size, mut head_size) = (u64::from(be32(&head, 0).unwrap_or(0)), 8);
        if size == 1 {
            file.read_exact(&mut head[8..])?;
            size = be64(&head, 8).unwrap_or(0);
            head_size = 16;
        } else if size == 0 {
            size = end - position;
        }
        if position == 0 && &head[4..8] != b"ftyp" {
            return Ok(None);
        }
        if size < head_size || size > end - position {
            return Ok(None);
        }
        if &head[4..8] == b"moov" {
            if size > MAX_HEADER_BYTES {
                return Ok(None);
            }
            let mut body = vec![0; (size - head_size) as usize];
            file.read_exact(&mut body)?;
            return Ok(Some(body));
        }
        position += size;
    }
    Ok(None)
}

/// iTunes and Apple encoders: ` 00000000 <start> <end padding> <length> ...` in hex.
fn from_itunes_tag(header: &[u8]) -> Option<AudibleRange> {
    // `meta` starts with four bytes of version and flags.
    let meta = find(header, &[b"udta", b"meta"])?.get(4..)?;
    let list = find(meta, &[b"ilst"])?;
    let entry = boxes(list)
        .filter(|(kind, _)| *kind == b"----")
        .map(|(_, body)| body)
        .find(|body| {
            find(body, &[b"name"])
                .and_then(|name| name.get(4..))
                .is_some_and(|name| name == b"iTunSMPB")
        })?;
    let text = std::str::from_utf8(find(entry, &[b"data"])?.get(8..)?).ok()?;
    let mut fields = text
        .split_whitespace()
        .skip(1)
        .map(|field| u64::from_str_radix(field, 16).ok());
    let start = fields.next()??;
    let _end_padding = fields.next()??;
    let length = fields.next()??;
    (length > 0).then_some(AudibleRange {
        start,
        length: Some(length),
    })
}

/// Most other encoders: an edit list saying which part of the audio track to play.
fn from_edit_list(header: &[u8], sample_rate: u32) -> Option<AudibleRange> {
    let audio = boxes(header)
        .filter(|(kind, _)| *kind == b"trak")
        .map(|(_, body)| body)
        .find(|track| {
            find(track, &[b"mdia", b"hdlr"]).is_some_and(|h| h.get(8..12) == Some(b"soun"))
        })?;
    let to_frames = |ticks: u64, scale: u32| -> Option<u64> {
        let frames = u128::from(ticks) * u128::from(sample_rate) / u128::from(scale.max(1));
        u64::try_from(frames).ok()
    };
    let list = find(audio, &[b"edts", b"elst"])?;
    let long = *list.first()? == 1;
    let count = be32(list, 4)? as usize;
    let entry_size = if long { 20 } else { 12 };
    let mut edits = list
        .get(8..)?
        .chunks_exact(entry_size)
        .take(count)
        .filter_map(|entry| {
            let (duration, start) = if long {
                (be64(entry, 0)?, be64(entry, 8)? as i64)
            } else {
                (
                    u64::from(be32(entry, 0)?),
                    i64::from(be32(entry, 4)? as i32),
                )
            };
            // A negative start is a pause before the audio, not part of it.
            Some((duration, u64::try_from(start).ok()?))
        });
    let (duration, start) = edits.next()?;
    let only_edit = edits.next().is_none();
    Some(AudibleRange {
        start: to_frames(start, time_scale(find(audio, &[b"mdia", b"mdhd"])?)?)?,
        length: if only_edit && duration > 0 {
            to_frames(duration, time_scale(find(header, &[b"mvhd"])?)?)
        } else {
            None
        },
    })
}

/// Ticks per second, from an `mdhd` or `mvhd` box.
fn time_scale(body: &[u8]) -> Option<u32> {
    be32(body, if *body.first()? == 1 { 20 } else { 12 })
}

fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, wanted| {
        boxes(data)
            .find(|(kind, _)| kind == wanted)
            .map(|(_, body)| body)
    })
}

/// Iterates over the boxes in `data`, stopping at the first malformed one.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let kind = data.get(4..8)?.try_into().ok()?;
        let (size, head) = match be32(data, 0)? {
            0 => (data.len(), 8),
            1 => (usize::try_from(be64(data, 8)?).ok()?, 16),
            size => (size as usize, 8),
        };
        let body = data.get(head..size)?;
        data = &data[size..];
        Some((kind, body))
    })
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn be64(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = (body.len() + 8) as u32;
        [&size.to_be_bytes(), &kind[..], body].concat()
    }

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    /// A header like ffmpeg's: movie time in ms, audio time in samples.
    fn file(edits: &[u32]) -> Vec<u8> {
        let handler = atom(b"hdlr", &[&[0; 8], &b"soun"[..], &[0; 12]].concat());
        let media = atom(
            b"mdia",
            &[atom(b"mdhd", &words(&[0, 0, 0, 44_100, 0])), handler].concat(),
        );
        let list = [words(&[0, edits.len() as u32 / 3]), words(edits)].concat();
        let edit = atom(b"edts", &atom(b"elst", &list));
        let video = atom(b"trak", &atom(b"mdia", &atom(b"hdlr", &[0; 24])));
        let audio = atom(b"trak", &[edit, media].concat());
        let movie = [atom(b"mvhd", &words(&[0, 0, 0, 1000, 0])), video, audio].concat();
        [
            atom(b"ftyp", b"M4A "),
            atom(b"mdat", &[0; 50]),
            atom(b"moov", &movie),
        ]
        .concat()
    }

    fn range(data: Vec<u8>) -> Option<AudibleRange> {
        audible_range(&mut Cursor::new(data), 44_100).unwrap()
    }

    #[test]
    fn edit_lists_are_converted_to_frames() {
        let full = AudibleRange {
            start: 1024,
            length: Some(88_200),
        };
        assert_eq!(range(file(&[2000, 1024, 1 << 16])), Some(full));
        let delayed = file(&[500, u32::MAX, 1 << 16, 2000, 1024, 1 << 16]);
        assert_eq!(range(delayed), Some(full));
        let streamed = AudibleRange {
            length: None,
            ..full
        };
        assert_eq!(range(file(&[0, 1024, 1 << 16])), Some(streamed));
    }

    #[test]
    fn damaged_files_are_ignored_without_panicking() {
        let good = file(&[2000, 1024, 1 << 16]);
        for length in 0..good.len() {
            let _ = range(good[..length].to_vec());
        }
        for index in 0..good.len() {
            for value in [0, 1, 0x7F, 0xFF] {
                let mut bad = good.clone();
                bad[index] = value;
                let _ = range(bad);
            }
        }
        assert_eq!(range(b"ID3 this is an mp3 file".to_vec()), None);
    }
}
