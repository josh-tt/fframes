use crate::FFramesMediaError;
use crate::error::Result;
use ffmpeg_sys_fframes::*;
use std::ffi::CString;
use std::path::Path;
use std::ptr;

/// How the decoder maps the file's channels to the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelMode {
    /// Everything is downmixed to one channel.
    Mono,
    /// Mono stays mono, stereo stays stereo, anything larger is downmixed to stereo.
    KeepStereo,
}

pub struct AudioDecoder {
    _recovered_input: Option<tempfile::NamedTempFile>,
    pcm_layout: Option<(std::path::PathBuf, u16)>,
    pcm_pad: Option<i64>,
    out_channels: usize,
    fmt_context: *mut AVFormatContext,
    decoding_ctx: *mut AVCodecContext,
    swr_ctx: *mut SwrContext,
    avpkt: *mut AVPacket,
    frame: *mut AVFrame,
    stream_idx: i32,
    out_sample_rate: u32,
}

impl AudioDecoder {
    pub fn new(filename: impl AsRef<Path>, sample_rate: Option<u32>) -> Result<Self> {
        Self::new_with_channels(filename, sample_rate, ChannelMode::Mono)
    }

    pub fn new_with_channels(
        filename: impl AsRef<Path>,
        sample_rate: Option<u32>,
        channel_mode: ChannelMode,
    ) -> Result<Self> {
        Self::open(filename.as_ref(), sample_rate, channel_mode, None)
    }

    fn open(
        path: &Path,
        sample_rate: Option<u32>,
        channel_mode: ChannelMode,
        recovered: Option<tempfile::NamedTempFile>,
    ) -> Result<Self> {
        unsafe {
            av_log_set_level(AV_LOG_FATAL);

            let filename = std::ffi::CString::new(path.to_string_lossy().as_ref())?;

            let mut fmt_context = avformat_alloc_context();
            if fmt_context.is_null() {
                return Err(FFramesMediaError::AudioDecodingError(
                    "Could not allocate format context".to_string(),
                ));
            }

            let ret = avformat_open_input(
                &raw mut fmt_context,
                filename.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
            );

            if ret < 0 {
                avformat_free_context(fmt_context);
                if recovered.is_none()
                    && let Ok(Some(copy)) = crate::wave_recovery::readable_copy(path)
                {
                    let input = copy.path().to_owned();
                    return Self::open(&input, sample_rate, channel_mode, Some(copy));
                }
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Could not open file".to_string(),
                )));
            }

            let ret = avformat_find_stream_info(fmt_context, ptr::null_mut());
            if ret < 0 {
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Could not find stream info".to_string(),
                )));
            }

            let stream_idx = av_find_best_stream(
                fmt_context,
                AVMediaType::AVMEDIA_TYPE_AUDIO,
                -1,
                -1,
                ptr::null_mut(),
                0,
            );

            if stream_idx < 0 {
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    stream_idx,
                    "Could not find fitting audio stream in the media file".to_string(),
                )));
            }

            let streams = std::slice::from_raw_parts_mut(
                (*fmt_context).streams,
                (*fmt_context).nb_streams as usize,
            );
            let audio_stream = *streams[stream_idx as usize];
            let codec_id = (*audio_stream.codecpar).codec_id;

            let codec = avcodec_find_decoder(codec_id);
            if codec.is_null() {
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::AudioDecodingError(
                    "Could not find encoder".to_string(),
                ));
            }

            let mut decoding_ctx = avcodec_alloc_context3(codec);
            if decoding_ctx.is_null() {
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::AudioDecodingError(
                    "Error while parsing".to_string(),
                ));
            }

            avcodec_parameters_to_context(decoding_ctx, audio_stream.codecpar);
            let ret = avcodec_open2(decoding_ctx, codec, ptr::null_mut());
            if ret < 0 {
                avcodec_free_context(&raw mut decoding_ctx);
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Could not open codec".to_string(),
                )));
            }

            let out_sample_rate = sample_rate.unwrap_or((*decoding_ctx).sample_rate as u32);

            let swr_ctx = swr_alloc();
            av_opt_set_int(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("in_sample_rate")?.as_ptr(),
                i64::from((*decoding_ctx).sample_rate),
                0,
            );
            av_opt_set_int(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("out_sample_rate")?.as_ptr(),
                i64::from(out_sample_rate),
                0,
            );

            // Some containers leave the layout unspecified, swr needs a real one.
            let mut in_layout = (*decoding_ctx).ch_layout;
            if in_layout.order == AVChannelOrder::AV_CHANNEL_ORDER_UNSPEC {
                av_channel_layout_default(&raw mut in_layout, in_layout.nb_channels.max(1));
            }

            let out_channels = match channel_mode {
                ChannelMode::KeepStereo if in_layout.nb_channels >= 2 => 2,
                _ => 1,
            };

            av_opt_set_chlayout(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("in_chlayout")?.as_ptr(),
                &raw const in_layout,
                0,
            );

            av_opt_set_chlayout(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("out_chlayout")?.as_ptr(),
                if out_channels == 2 {
                    &STEREO_CH_LAYOUT
                } else {
                    &MONO_CH_LAYOUT
                },
                0,
            );

            av_opt_set_sample_fmt(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("in_sample_fmt")?.as_ptr(),
                (*decoding_ctx).sample_fmt,
                0,
            );
            av_opt_set_sample_fmt(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("out_sample_fmt")?.as_ptr(),
                AVSampleFormat::AV_SAMPLE_FMT_FLTP,
                0,
            );

            let ret = swr_init(swr_ctx);
            if ret < 0 {
                avcodec_free_context(&raw mut decoding_ctx);
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Failed to initialize the resampler context".to_string(),
                )));
            }

            let mut avpkt = av_packet_alloc();
            if avpkt.is_null() {
                avcodec_free_context(&raw mut decoding_ctx);
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::AudioDecodingError(
                    "Could not allocate packet".to_string(),
                ));
            }

            let frame = av_frame_alloc();
            if frame.is_null() {
                av_packet_free(&raw mut avpkt);
                avcodec_free_context(&raw mut decoding_ctx);
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::AudioDecodingError(
                    "Could not allocate frame".to_string(),
                ));
            }

            Ok(Self {
                pcm_layout: if codec_id == AVCodecID::AV_CODEC_ID_PCM_S24LE {
                    u16::try_from((*decoding_ctx).block_align)
                        .ok()
                        .filter(|&align| align > 1)
                        .map(|align| (path.to_owned(), align))
                } else {
                    None
                },
                pcm_pad: None,
                _recovered_input: recovered,
                out_channels,
                fmt_context,
                decoding_ctx,
                swr_ctx,
                avpkt,
                frame,
                stream_idx,
                out_sample_rate,
            })
        }
    }

    /// Appends `max_samples` of swr output to every channel buffer. `input` is null to drain.
    unsafe fn convert_into(
        &mut self,
        channels: &mut [Vec<f32>],
        max_samples: i32,
        input: *mut *const u8,
        input_samples: i32,
    ) -> Result<()> {
        unsafe {
            let lengths: Vec<usize> = channels.iter().map(Vec::len).collect();
            let mut planes: Vec<*mut u8> = channels
                .iter_mut()
                .zip(&lengths)
                .map(|(channel, len)| {
                    channel.reserve(max_samples.max(0) as usize);
                    channel.as_mut_ptr().add(*len).cast::<u8>()
                })
                .collect();

            let ret = swr_convert(
                self.swr_ctx,
                planes.as_mut_ptr(),
                max_samples,
                input,
                input_samples,
            );
            if ret < 0 {
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Error while resampling".to_string(),
                )));
            }

            for (channel, len) in channels.iter_mut().zip(lengths) {
                channel.set_len(len + ret as usize);
            }

            Ok(())
        }
    }

    unsafe fn decode_packet(&mut self, channels: &mut [Vec<f32>]) -> Result<()> {
        unsafe {
            let mut ret;

            let packet = &mut *self.avpkt;
            // Inspect the RIFF chunks only if the demuxer delivers a partial
            // PCM frame. Well-formed files need no second open or seek.
            if packet.size > 0
                && packet.pos >= 0
                && self
                    .pcm_layout
                    .as_ref()
                    .is_some_and(|(_, align)| packet.size % i32::from(*align) != 0)
                && let Some((path, align)) = self.pcm_layout.take()
            {
                self.pcm_pad = crate::wave_recovery::pcm_pad_position(&path, align);
            }
            if packet.size > 0
                && packet.pos >= 0
                && self.pcm_pad.is_some_and(|pad| {
                    packet.pos.checked_add(i64::from(packet.size) - 1) == Some(pad)
                })
            {
                packet.size -= 1;
                if packet.size == 0 {
                    return Ok(());
                }
            }
            ret = avcodec_send_packet(self.decoding_ctx, self.avpkt);
            if ret < 0 {
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Error submitting packet to decoder".to_string(),
                )));
            }

            while ret >= 0 {
                ret = avcodec_receive_frame(self.decoding_ctx, self.frame);

                match ret {
                    AVERROR_EOF => {
                        return Ok(());
                    }
                    ret if ret == FFMPEG_AVERROR(EAGAIN) => {
                        return Ok(());
                    }
                    ret if ret < 0 => {
                        return Err(FFramesMediaError::LibAVAudioDecodingError((
                            ret,
                            "Error during decoding".to_string(),
                        )));
                    }
                    _ => (),
                }

                let nb_samples = av_rescale_rnd(
                    swr_get_delay(self.swr_ctx, (*self.decoding_ctx).sample_rate.into())
                        + i64::from((*self.frame).nb_samples),
                    i64::from(self.out_sample_rate),
                    (*self.decoding_ctx).sample_rate.into(),
                    AVRounding::AV_ROUND_UP,
                );

                self.convert_into(
                    channels,
                    nb_samples as i32,
                    (*self.frame).extended_data.cast::<*const u8>(),
                    (*self.frame).nb_samples,
                )?;
            }

            Ok(())
        }
    }

    /// Decode an interval in output sample frames. Decoding from the beginning preserves
    /// codec delay and resampler phase. Only the interval and one packet are retained.
    pub fn decode_interval(&mut self, range: std::ops::Range<usize>) -> Result<Vec<Vec<f32>>> {
        let mut output = vec![Vec::new(); self.out_channels];
        let mut pos = 0usize;
        self.visit_channels(|chunk| {
            let n = chunk[0].len();
            let a = range.start.saturating_sub(pos).min(n);
            let b = (range.end - pos).min(n);
            if a < b {
                for (out, ch) in output.iter_mut().zip(chunk) {
                    out.extend_from_slice(&ch[a..b])
                }
            }
            pos += n;
            pos < range.end
        })?;
        Ok(output)
    }

    /// Visit decoded packets in order without retaining the entire file. Return false to stop.
    pub fn visit_channels(&mut self, mut visit: impl FnMut(&[Vec<f32>]) -> bool) -> Result<()> {
        let mut chunk = vec![Vec::new(); self.out_channels];
        loop {
            for ch in &mut chunk {
                ch.clear();
            }
            let eof = unsafe {
                if av_read_frame(self.fmt_context, self.avpkt) < 0 {
                    self.decode_packet(&mut chunk)?;
                    av_frame_unref(self.frame);
                    let delay = swr_get_delay(self.swr_ctx, self.out_sample_rate.into());
                    if delay > 0 {
                        self.convert_into(&mut chunk, delay as i32, ptr::null_mut(), 0)?
                    }
                    true
                } else {
                    let result = if (*self.avpkt).stream_index == self.stream_idx {
                        self.decode_packet(&mut chunk)
                    } else {
                        Ok(())
                    };
                    av_packet_unref(self.avpkt);
                    result?;
                    false
                }
            };
            if !visit(&chunk) || eof {
                break;
            }
        }
        Ok(())
    }

    /// Decodes the whole file into one mono channel (see `ChannelMode`).
    pub fn decode_all_samples(&mut self) -> Result<(u32, Vec<f32>)> {
        let (sample_rate, mut channels) = self.decode_all_channels()?;
        Ok((sample_rate, channels.swap_remove(0)))
    }

    /// Decodes the whole file, one buffer per output channel.
    pub fn decode_all_channels(&mut self) -> Result<(u32, Vec<Vec<f32>>)> {
        unsafe {
            let mut samples = vec![Vec::new(); self.out_channels];

            while av_read_frame(self.fmt_context, self.avpkt) >= 0 {
                if (*self.avpkt).stream_index == self.stream_idx
                    && self.decode_packet(&mut samples).is_err()
                {
                    // Trailing garbage (ID3 tags, truncated downloads) is
                    // common; keep what decoded so far instead of failing
                    // the whole file.
                    av_packet_unref(self.avpkt);
                    break;
                }

                av_packet_unref(self.avpkt);
            }

            // Flush the decoder
            self.decode_packet(&mut samples)?;
            av_frame_unref(self.frame);

            // Drain samples the resampler still buffers.
            let delay = swr_get_delay(self.swr_ctx, i64::from(self.out_sample_rate));
            if delay > 0 {
                self.convert_into(&mut samples, delay as i32, std::ptr::null_mut(), 0)?;
            }

            Ok((self.out_sample_rate, samples))
        }
    }
}

impl Drop for AudioDecoder {
    fn drop(&mut self) {
        unsafe {
            if !self.decoding_ctx.is_null() {
                avcodec_free_context(&raw mut self.decoding_ctx);
            }
            if !self.fmt_context.is_null() {
                avformat_close_input(&raw mut self.fmt_context);
            }
            if !self.avpkt.is_null() {
                av_packet_free(&raw mut self.avpkt);
            }
            if !self.frame.is_null() {
                av_frame_free(&raw mut self.frame);
            }
            if !self.swr_ctx.is_null() {
                swr_free(&raw mut self.swr_ctx);
            }
        }
    }
}

#[inline(always)]
#[allow(non_snake_case)]
pub const fn FFMPEG_AVERROR(e: std::os::raw::c_int) -> std::os::raw::c_int {
    -e
}

const STEREO_CH_LAYOUT: AVChannelLayout = AVChannelLayout {
    order: AVChannelOrder::AV_CHANNEL_ORDER_NATIVE,
    nb_channels: 2,
    u: AVChannelLayout__bindgen_ty_1 {
        mask: AV_CH_LAYOUT_STEREO,
    },
    opaque: std::ptr::null_mut(),
};

const MONO_CH_LAYOUT: AVChannelLayout = AVChannelLayout {
    order: AVChannelOrder::AV_CHANNEL_ORDER_NATIVE,
    nb_channels: 1,
    u: AVChannelLayout__bindgen_ty_1 {
        mask: AV_CH_LAYOUT_MONO,
    },
    opaque: std::ptr::null_mut(),
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_audio_decoding_mp3() {
        let mut decoder = AudioDecoder::new(PathBuf::from("test_audio/audio.mp3"), None).unwrap();
        let result = decoder.decode_all_samples();
        assert_eq!(result.unwrap().1.len(), 926_100);
    }

    #[test]
    fn test_audio_decoding_flac() {
        let mut decoder = AudioDecoder::new(PathBuf::from("test_audio/audio.flac"), None).unwrap();
        let result = decoder.decode_all_samples();
        assert_eq!(result.unwrap().1.len(), 926_100);
    }

    #[test]
    fn test_audio_decoding_wav() {
        let mut decoder = AudioDecoder::new(PathBuf::from("test_audio/audio.wav"), None).unwrap();
        let result = decoder.decode_all_samples();
        assert_eq!(result.unwrap().1.len(), 926_100);
    }

    #[test]
    fn test_audio_decoding_aac() {
        let mut decoder = AudioDecoder::new(PathBuf::from("test_audio/audio.aac"), None).unwrap();
        let result = decoder.decode_all_samples();
        assert_eq!(result.unwrap().1.len(), 927_744);
    }

    #[test]
    fn keeps_stereo_channels() {
        let mut decoder = AudioDecoder::new_with_channels(
            PathBuf::from("test_audio/audio.wav"),
            None,
            ChannelMode::KeepStereo,
        )
        .unwrap();
        let (_, channels) = decoder.decode_all_channels().unwrap();
        let mut mono = AudioDecoder::new(PathBuf::from("test_audio/audio.wav"), None).unwrap();
        let (_, mono) = mono.decode_all_samples().unwrap();

        assert_eq!(channels.len(), 2, "the test files are stereo");
        assert!(channels.iter().all(|c| c.len() == mono.len()));
    }
}
