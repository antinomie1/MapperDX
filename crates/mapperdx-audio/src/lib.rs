//! `mapperdx-audio`：零专有依赖的跨平台纯 Rust 音频与波形引擎。
//!
//! - `decode`：基于 `symphonia` 解码 MP3/OGG/WAV/FLAC
//! - `sfx`：真实街机 WAV 打击音加载 + 用户目录覆盖 + 离线高精度混音导出 WAV
//! - `waveform`：高密度峰值与 RMS 波形包络提取
//! - `playback`：基于 `cpal` 的低延迟音频播放与实时打击音混音（无声卡环境自动降级为虚拟时钟）

pub mod decode;
pub mod playback;
pub mod sfx;
pub mod waveform;

pub use decode::{AudioError, AudioTrack, decode_audio_file, write_wav_stereo_16};
pub use playback::{AudioClock, AudioEngine, AudioSettings};
pub use sfx::{
    SfxBank, SfxEvent, SfxKind, build_sfx_events, measure_k_weighted_rms_stereo, mix_offline_pcm,
};
pub use waveform::{WaveformData, compute_waveform};
