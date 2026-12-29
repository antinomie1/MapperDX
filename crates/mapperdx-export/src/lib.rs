//! `mapperdx-export`：跨平台高性能视频生成模块。
//!
//! 特点：
//! - 默认动态链接系统 FFmpeg (`libavformat`/`libavcodec`/`libswscale`/`libswresample`/`libavutil`)，
//!   同时保留外部 `ffmpeg` 二进制子进程后端支持
//! - 自动探测当前平台（Linux/macOS/Windows）可用的硬件编码器（NVENC/VAAPI/VideoToolbox/QSV/AMF）
//!   与软件编码器（libx264/libx265/libvpx-vp9/libsvtav1/libaom-av1/gif），硬件初始化失败自动降级软编
//! - 支持 PV 背景视频硬件解码与软件解码回退
//! - 零临时图片落盘；动态链接模式下连音频混音也不落盘，直接内存重采样交错封装

pub mod encoder;
#[cfg(feature = "ffmpeg-lib")]
mod ffmpeg_lib;
pub mod pipeline;

pub use encoder::{
    AccelPreference, DetectedEncoder, EncoderProbeResult, FfmpegBackend, VideoCodec,
    probe_ffmpeg, probe_ffmpeg_with_backend, select_encoder_candidates,
};
pub use pipeline::{
    ExportError, ExportProgress, ExportResult, RenderBackendPreference, VideoAspectRatio,
    VideoExportConfig, VideoQualityTier, export_chart_video,
};
