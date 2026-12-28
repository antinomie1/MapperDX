//! `mapperdx-audio`：零专有依赖的跨平台纯 Rust 音频与频谱引擎。
//!
//! - `decode`：基于 `symphonia` 解码 MP3/OGG/WAV/FLAC
//! - `sfx`：原创 MIT 程序化打击音合成 + 外部音效目录覆盖 + 离线高精度混音导出 WAV
//! - `spectrogram`：基于 `rustfft` 的 STFT 频谱图与波形峰值提取
//! - `playback`：基于 `cpal` 的低延迟音频播放与实时打击音混音（无声卡环境自动降级为虚拟时钟）

pub mod decode;
pub mod playback;
pub mod sfx;
pub mod spectrogram;

pub use decode::{AudioError, AudioTrack, decode_audio_file, write_wav_stereo_16};
pub use playback::{AudioClock, AudioEngine, AudioSettings};
pub use sfx::{SfxBank, SfxEvent, SfxKind, build_sfx_events, mix_offline_pcm};
pub use spectrogram::{SpectrogramData, compute_spectrogram};
