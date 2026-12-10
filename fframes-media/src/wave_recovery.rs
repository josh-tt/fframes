//! Compatibility for RIFF writers that emit a LIST smaller than its four-byte list type.
//! Only used after a demuxer open failure. Preserve offsets, sample data and all other chunks.
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};
use tempfile::NamedTempFile;

pub(crate) fn readable_copy(path: &Path) -> io::Result<Option<NamedTempFile>> {
    let mut source = File::open(path)?;
    let mut header = [0u8; 12];
    source.read_exact(&mut header)?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Ok(None);
    }
    // Some editors append a complete metadata chain without updating RIFF's length.
    // FFmpeg reads those sibling chunks too. Bound every seek by the physical file.
    let end = source.metadata()?.len();
    let mut offset = 12;
    let mut copy = None;
    while offset + 8 <= end {
        source.seek(SeekFrom::Start(offset))?;
        let mut chunk = [0; 8];
        source.read_exact(&mut chunk)?;
        let size = u64::from(u32::from_le_bytes(chunk[4..].try_into().unwrap()));
        let next = offset + 8 + size;
        if next > end {
            return Ok(None);
        }
        if &chunk[..4] == b"LIST" && size < 4 {
            if copy.is_none() {
                let mut tmp = tempfile::Builder::new().suffix(".wav").tempfile()?;
                source.rewind()?;
                io::copy(&mut source, tmp.as_file_mut())?;
                copy = Some(tmp);
            }
            let file = copy.as_mut().unwrap().as_file_mut();
            file.seek(SeekFrom::Start(offset))?;
            file.write_all(b"JUNK")?;
        }
        offset = next + size % 2;
    }
    Ok(copy)
}

/// Some PCM writers include the RIFF alignment byte in the data length.
/// Recognize that exact case so streaming readers can omit the byte without
/// dropping a sample or accepting a truncated PCM frame.
pub(crate) fn pcm_pad_position(path: &Path, align: u16) -> Option<i64> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut h = [0; 12];
    f.read_exact(&mut h).ok()?;
    if &h[..4] != b"RIFF" || &h[8..] != b"WAVE" || align <= 1 {
        return None;
    }
    let align = u64::from(align);
    let mut offset = 12;
    while offset + 8 <= len {
        f.seek(SeekFrom::Start(offset)).ok()?;
        let mut chunk = [0; 8];
        f.read_exact(&mut chunk).ok()?;
        let size = u64::from(u32::from_le_bytes(chunk[4..].try_into().ok()?));
        let end = offset + 8 + size;
        if end > len {
            return None;
        }
        if &chunk[..4] == b"data" {
            if size <= align || size % 2 != 0 || size % align != 1 {
                return None;
            }
            f.seek(SeekFrom::Start(end - 1)).ok()?;
            let mut byte = [0];
            f.read_exact(&mut byte).ok()?;
            return (byte == [0]).then_some(i64::try_from(end - 1).ok()?);
        }
        offset = end + size % 2;
    }
    None
}
