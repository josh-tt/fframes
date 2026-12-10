//! Authored file tags and container properties. This reader does no signal analysis.
mod apple;
pub use apple::{AppleMetadata, AppleTag};
use ffmpeg_sys_fframes::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::{CStr, CString},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    ptr,
};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct AudioFileMetadata {
    pub tags: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apple: Option<AppleMetadata>,
    pub broadcast_wave: BTreeMap<String, String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioFileProperties {
    pub container: String,
    pub sample_rate_hz: i32,
    pub channels: i32,
    pub duration_seconds: Option<f64>,
}

fn tag_key(k: &str) -> Option<&'static str> {
    Some(match k.to_ascii_uppercase().as_str() {
        "TITLE" | "TIT2" | "TT2" | "INAM" => "title",
        "ARTIST" | "TPE1" | "TP1" | "IART" => "artist",
        "ALBUM" | "TALB" | "TAL" | "IPRD" => "album",
        "GENRE" | "TCON" | "TCO" | "IGNR" => "genre",
        "COMPOSER" | "TCOM" | "TCM" | "IMUS" => "composer",
        "DESCRIPTION" | "DESC" => "description",
        "COMMENT" | "COMM" | "COM" | "ICMT" => "comment",
        "DATE" | "YEAR" | "TDRC" | "TYER" | "TYE" | "ICRD" => "date",
        "COPYRIGHT" | "TCOP" | "TCR" | "ICOP" => "copyright",
        "TRACK" | "TRACKNUMBER" | "TRCK" | "TRK" | "ITRK" => "track",
        "BPM" | "TBPM" | "TBP" | "TMPO" | "TEMPO" => "bpm",
        "KEY" | "INITIALKEY" | "TKEY" | "TKE" => "musical_key",
        "IKEY" | "KEYWORDS" => "keywords",
        _ => return None,
    })
}

fn field(b: &[u8]) -> String {
    let raw = b.split(|c| *c == 0).next().unwrap_or_default();
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .unwrap_or_else(|_| raw.iter().map(|&c| char::from(c)).collect())
        .trim()
        .to_owned()
}
// Walk RIFF containers by seeking over sample data, including unknown chunks and padding.
fn wave_fields(path: &Path, meta: &mut AudioFileMetadata) -> std::io::Result<()> {
    let mut f = File::open(path)?;
    let mut header = [0; 12];
    f.read_exact(&mut header)?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Ok(());
    }
    let end = f
        .metadata()?
        .len()
        .min(8 + u32::from_le_bytes(header[4..8].try_into().unwrap()) as u64);
    fn chunks(
        f: &mut File,
        end: u64,
        info: bool,
        m: &mut AudioFileMetadata,
    ) -> std::io::Result<()> {
        for _ in 0..4096 {
            if f.stream_position()? + 8 > end {
                break;
            }
            let mut h = [0; 8];
            f.read_exact(&mut h)?;
            let size = u32::from_le_bytes(h[4..].try_into().unwrap()) as u64;
            let next = f.stream_position()? + size;
            if next > end {
                break;
            }
            if info {
                if let Some(key) = tag_key(&String::from_utf8_lossy(&h[..4])) {
                    let mut v = vec![0; size.min(4096) as usize];
                    f.read_exact(&mut v)?;
                    let v = field(&v);
                    if !v.is_empty() {
                        m.tags.entry(key.into()).or_insert(v);
                    }
                }
            } else if &h[..4] == b"adLD" && !info && size <= apple::MAX_BYTES {
                let mut bytes = vec![0; size as usize];
                f.read_exact(&mut bytes)?;
                apple::read_archive(&bytes, &mut m.apple);
            } else if &h[..4] == b"bext" && size >= 602 {
                let mut v = [0; 348];
                f.read_exact(&mut v)?;
                for (k, r) in [
                    ("description", 0..256),
                    ("originator", 256..288),
                    ("originator_reference", 288..320),
                    ("origination_date", 320..330),
                    ("origination_time", 330..338),
                ] {
                    let s = field(&v[r]);
                    if !s.is_empty() {
                        m.broadcast_wave.insert(k.into(), s);
                    }
                }
                m.broadcast_wave.insert(
                    "time_reference_samples".into(),
                    u64::from_le_bytes(v[338..346].try_into().unwrap()).to_string(),
                );
                m.broadcast_wave.insert(
                    "version".into(),
                    u16::from_le_bytes(v[346..348].try_into().unwrap()).to_string(),
                );
            } else if &h[..4] == b"LIST" && size >= 4 {
                let mut kind = [0; 4];
                f.read_exact(&mut kind)?;
                if &kind == b"INFO" {
                    chunks(f, next, true, m)?;
                }
            }
            f.seek(SeekFrom::Start(next + (size % 2)))?;
        }
        Ok(())
    }
    chunks(&mut f, end, false, meta)
}

/// Probe the local audio stream and recognized container or stream tags without rendering PCM.
pub fn read_audio_file_metadata(
    path: &Path,
) -> Result<(AudioFileProperties, AudioFileMetadata), String> {
    probe(path, true)
}

fn probe(
    path: &Path,
    allow_recovery: bool,
) -> Result<(AudioFileProperties, AudioFileMetadata), String> {
    let name = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    unsafe {
        let mut ctx = ptr::null_mut();
        // The library only grants access to the selected local audio file.
        let mut options = ptr::null_mut();
        av_dict_set(
            &mut options,
            c"protocol_whitelist".as_ptr(),
            c"file".as_ptr(),
            0,
        );
        av_dict_set(
            &mut options,
            c"format_whitelist".as_ptr(),
            c"wav,aiff,caf,flac,mp3,aac,ogg,mov,mp4,m4a,3gp,3g2,mj2".as_ptr(),
            0,
        );
        let opened = avformat_open_input(&mut ctx, name.as_ptr(), ptr::null_mut(), &mut options);
        av_dict_free(&mut options);
        if opened < 0 {
            if allow_recovery && let Ok(Some(copy)) = crate::wave_recovery::readable_copy(path) {
                return probe(copy.path(), false);
            }
            return Err("Cannot open audio container".into());
        }
        struct Input(*mut AVFormatContext);
        impl Drop for Input {
            fn drop(&mut self) {
                unsafe { avformat_close_input(&mut self.0) }
            }
        }
        let _input = Input(ctx);
        if avformat_find_stream_info(ctx, ptr::null_mut()) < 0 {
            return Err("Cannot read stream properties".into());
        }
        let i = av_find_best_stream(
            ctx,
            AVMediaType::AVMEDIA_TYPE_AUDIO,
            -1,
            -1,
            ptr::null_mut(),
            0,
        );
        if i < 0 {
            return Err("No audio stream".into());
        }
        let stream = &**(*ctx).streams.add(i as usize);
        let par = &*stream.codecpar;
        let props = AudioFileProperties {
            container: CStr::from_ptr((*(*ctx).iformat).name)
                .to_string_lossy()
                .into_owned(),
            sample_rate_hz: par.sample_rate,
            channels: par.ch_layout.nb_channels,
            duration_seconds: ((*ctx).duration >= 0)
                .then(|| (*ctx).duration as f64 / AV_TIME_BASE as f64),
        };
        let mut meta = AudioFileMetadata::default();
        for dict in [(*ctx).metadata, stream.metadata] {
            let mut e = ptr::null();
            loop {
                e = av_dict_iterate(dict, e);
                if e.is_null() {
                    break;
                }
                if let Some(k) = tag_key(&CStr::from_ptr((*e).key).to_string_lossy()) {
                    let v = CStr::from_ptr((*e).value).to_string_lossy();
                    let v: String = v.trim().chars().take(4096).collect();
                    if !v.is_empty() {
                        meta.tags.entry(k.into()).or_insert(v);
                    }
                }
            }
        }
        if props.container == "wav" {
            wave_fields(path, &mut meta).map_err(|e| e.to_string())?;
        }
        if props.container == "caf" {
            apple::read_caf(path, &mut meta.apple).map_err(|e| e.to_string())?;
        }
        Ok((props, meta))
    }
}
