//! 基于 `symphonia` 的多格式音频解码与标准 WAV 写出。

use std::fs::File;
use std::io::Write;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use thiserror::Error;

/// 标准内部处理采样率。
pub const DEFAULT_SAMPLE_RATE: u32 = 44_100;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("无法打开音频文件: {0}")]
    Io(#[from] std::io::Error),
    #[error("音频格式探测或解码失败: {0}")]
    Decode(String),
}

/// 归一化立体声浮点 PCM 音轨（交错 `[L, R, L, R, ...]`，值域 `[-1.0, 1.0]`）。
#[derive(Debug, Clone)]
pub struct AudioTrack {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

impl AudioTrack {
    pub fn silence(sample_rate: u32, duration_sec: f64) -> Self {
        let frames = (duration_sec.max(0.0) * sample_rate as f64).ceil() as usize;
        Self {
            sample_rate,
            samples: vec![0.0; frames * 2],
        }
    }

    pub fn frame_count(&self) -> usize {
        self.samples.len() / 2
    }

    pub fn duration_sec(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frame_count() as f64 / self.sample_rate as f64
        }
    }

    /// BGM 峰值归一化增益：`min(4.0, 1.0 / max(peak, 1e-4))`。
    pub fn peak_norm_gain(&self) -> f32 {
        let peak = self
            .samples
            .iter()
            .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
        if peak <= 1e-6 {
            1.0
        } else {
            (1.0 / peak.max(1e-4)).min(4.0)
        }
    }

    /// 线性插值重采样到目标采样率。
    pub fn resample(&self, target_rate: u32) -> Self {
        if self.sample_rate == target_rate || self.samples.is_empty() || self.sample_rate == 0 {
            return self.clone();
        }
        let src_frames = self.frame_count();
        let ratio = target_rate as f64 / self.sample_rate as f64;
        let dst_frames = ((src_frames as f64) * ratio).round() as usize;
        let mut out = Vec::with_capacity(dst_frames * 2);

        for i in 0..dst_frames {
            let src_pos = (i as f64) / ratio;
            let idx0 = (src_pos.floor() as usize).min(src_frames.saturating_sub(1));
            let idx1 = (idx0 + 1).min(src_frames.saturating_sub(1));
            let frac = (src_pos - idx0 as f64) as f32;
            let l0 = self.samples[idx0 * 2];
            let r0 = self.samples[idx0 * 2 + 1];
            let l1 = self.samples[idx1 * 2];
            let r1 = self.samples[idx1 * 2 + 1];
            out.push(l0 + (l1 - l0) * frac);
            out.push(r0 + (r1 - r0) * frac);
        }

        Self {
            sample_rate: target_rate,
            samples: out,
        }
    }
}

/// 解码本地音频文件（支持 MP3 / OGG Vorbis / WAV / FLAC）为交错立体声 f32 PCM。
pub fn decode_audio_file(path: &Path) -> Result<AudioTrack, AudioError> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| AudioError::Decode(e.to_string()))?;

    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| AudioError::Decode("未找到有效音频轨".to_owned()))?;
    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .unwrap_or(DEFAULT_SAMPLE_RATE);
    let est_samples = track
        .codec_params
        .n_frames
        .map(|n| (n as usize).saturating_mul(2).min(64 * 1024 * 1024))
        .unwrap_or(sample_rate as usize * 2 * 120);

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| AudioError::Decode(e.to_string()))?;

    let mut stereo_samples = Vec::with_capacity(est_samples);
    let mut sample_buf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => return Err(AudioError::Decode(e.to_string())),
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(AudioError::Decode(e.to_string())),
        };

        let spec = *decoded.spec();
        let ch_count = spec.channels.count().max(1);
        let frames = decoded.frames();

        let buf = sample_buf.get_or_insert_with(|| SampleBuffer::<f32>::new(frames as u64, spec));
        if buf.capacity() < frames * ch_count {
            *buf = SampleBuffer::<f32>::new(frames as u64, spec);
        }
        buf.copy_interleaved_ref(decoded);
        let raw = buf.samples();

        stereo_samples.reserve(frames * 2);
        if ch_count == 1 {
            for &s in raw {
                stereo_samples.push(s);
                stereo_samples.push(s);
            }
        } else {
            for frame in raw.chunks_exact(ch_count) {
                stereo_samples.push(frame[0]);
                stereo_samples.push(frame[1]);
            }
        }
    }

    Ok(AudioTrack {
        sample_rate,
        samples: stereo_samples,
    })
}

/// 将交错立体声 f32 PCM 写入 16-bit PCM WAV 文件（用于视频导出音频轨或音效导出）。
pub fn write_wav_stereo_16(path: &Path, track: &AudioTrack) -> Result<(), AudioError> {
    let mut file = File::create(path)?;
    let num_samples = track.samples.len();
    let data_bytes = (num_samples * 2) as u32;
    let riff_size = 36 + data_bytes;
    let byte_rate = track.sample_rate * 2 * 2;

    file.write_all(b"RIFF")?;
    file.write_all(&riff_size.to_le_bytes())?;
    file.write_all(b"WAVE")?;
    file.write_all(b"fmt ")?;
    file.write_all(&16u32.to_le_bytes())?; // PCM fmt chunk size
    file.write_all(&1u16.to_le_bytes())?; // PCM format
    file.write_all(&2u16.to_le_bytes())?; // Stereo
    file.write_all(&track.sample_rate.to_le_bytes())?;
    file.write_all(&byte_rate.to_le_bytes())?;
    file.write_all(&4u16.to_le_bytes())?; // Block align
    file.write_all(&16u16.to_le_bytes())?; // Bits per sample
    file.write_all(b"data")?;
    file.write_all(&data_bytes.to_le_bytes())?;

    let mut chunk_buf = Vec::with_capacity(8192);
    for &s in &track.samples {
        let clamped = s.clamp(-1.0, 1.0);
        let q = (clamped * 32767.0).round() as i16;
        chunk_buf.extend_from_slice(&q.to_le_bytes());
        if chunk_buf.len() >= 8192 {
            file.write_all(&chunk_buf)?;
            chunk_buf.clear();
        }
    }
    if !chunk_buf.is_empty() {
        file.write_all(&chunk_buf)?;
    }
    Ok(())
}
