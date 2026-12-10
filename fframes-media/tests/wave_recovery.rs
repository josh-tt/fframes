#![cfg(not(target_arch = "wasm32"))]
use fframes_media::{
    audio_decoder::{AudioDecoder, ChannelMode},
    audio_file_metadata::read_audio_file_metadata,
};
use std::{fs, io::Write};
fn chunk(tag: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
    let mut result = tag.to_vec();
    result.extend((bytes.len() as u32).to_le_bytes());
    result.extend(bytes);
    if bytes.len() % 2 == 1 {
        result.push(0);
    }
    result
}

#[test]
fn short_list_keeps_pcm_and_valid_info_on_either_side() {
    let mut pcm = Vec::new();
    for i in 0..4096i16 {
        pcm.extend(i.to_le_bytes());
    }
    let make = |broken: bool| {
        let mut body = b"WAVE".to_vec();
        body.extend(chunk(
            b"fmt ",
            &[1, 0, 1, 0, 0x44, 0xac, 0, 0, 0x88, 0x58, 1, 0, 2, 0, 16, 0],
        ));
        if broken {
            body.extend(chunk(b"LIST", &[1]));
        }
        body.extend(chunk(b"data", &pcm));
        if broken {
            body.extend(chunk(b"LIST", &[]));
        }
        let mut info = b"INFO".to_vec();
        info.extend(chunk(b"INAM", b"Test clap\0"));
        body.extend(chunk(b"LIST", &info));
        let mut f = tempfile::Builder::new().suffix(".wav").tempfile().unwrap();
        f.write_all(&chunk(b"RIFF", &body)).unwrap();
        f
    };
    let read = |p: &std::path::Path| {
        AudioDecoder::new_with_channels(p, None, ChannelMode::KeepStereo)
            .unwrap()
            .decode_all_channels()
            .unwrap()
    };
    let clean = make(false);
    let broken = make(true);
    // A valid fmt/data pair followed by metadata outside the old RIFF extent.
    let appended = make(true);
    let mut bytes = fs::read(appended.path()).unwrap();
    let limit = bytes.windows(4).rposition(|w| w == b"LIST").unwrap();
    let earlier = bytes[..limit]
        .windows(4)
        .rposition(|w| w == b"LIST")
        .unwrap();
    bytes[4..8].copy_from_slice(&((earlier - 8) as u32).to_le_bytes());
    // Make the first short LIST harmless so only the appended one needs recovery.
    let first = bytes.windows(4).position(|w| w == b"LIST").unwrap();
    bytes[first..first + 4].copy_from_slice(b"JUNK");
    fs::write(appended.path(), &bytes).unwrap();
    assert_eq!(read(appended.path()), read(clean.path()));
    let before = fs::read(broken.path()).unwrap();
    let (props, meta) = read_audio_file_metadata(broken.path()).unwrap();
    assert_eq!(props.sample_rate_hz, 44100);
    assert_eq!(meta.tags["title"], "Test clap");
    let expected = read(clean.path());
    assert_eq!(expected.1[0].len(), 4096);
    assert_eq!(read(broken.path()), expected);
    assert_eq!(fs::read(broken.path()).unwrap(), before);
}

#[test]
fn streaming_24_bit_pcm_ignores_only_a_counted_zero_pad() {
    let mut pcm = Vec::new();
    for i in 0..18375i32 {
        pcm.extend_from_slice(&(i * 193).to_le_bytes()[..3]);
    }
    let make = |extra: Option<u8>| {
        let mut body = b"WAVE".to_vec();
        body.extend(chunk(
            b"fmt ",
            &[1, 0, 1, 0, 68, 172, 0, 0, 204, 4, 2, 0, 3, 0, 24, 0],
        ));
        let mut data = pcm.clone();
        data.extend(extra);
        body.extend(chunk(b"data", &data));
        body.extend(chunk(b"JUNK", b"trailing metadata"));
        let mut f = tempfile::Builder::new().suffix(".wav").tempfile().unwrap();
        f.write_all(&chunk(b"RIFF", &body)).unwrap();
        f
    };
    let read = |p: &std::path::Path| {
        let mut samples = Vec::new();
        AudioDecoder::new(p, None)?.visit_channels(|ch| {
            samples.extend_from_slice(&ch[0]);
            true
        })?;
        Ok::<_, fframes_media::FFramesMediaError>(samples)
    };
    let clean = read(make(None).path()).unwrap();
    assert_eq!(clean.len(), 18375);
    assert_eq!(read(make(Some(0)).path()).unwrap(), clean);
    assert!(read(make(Some(99)).path()).is_err());
}
