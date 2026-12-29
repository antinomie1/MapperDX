//! `mapperdx-export`：跨平台高性能视频生成模块。
//!
//! 特点：
//! - 自动探测当前平台（Linux/macOS/Windows）可用的硬件编码器（NVENC/VAAPI/VideoToolbox/QSV/AMF/Vulkan）
//!   与软件编码器（libx264/libx265/libvpx-vp9/libsvtav1/gif），硬件初始化失败自动无缝降级软编
//! - 支持 PV 背景视频硬件解码（`-hwaccel auto`）与软件解码回退
//! - 零临时图片落盘：渲染线程通过有界内存通道将 RGBA 帧直接推入 FFmpeg 管道，并混入离线高精度 BGM+打击音轨

pub mod encoder;
pub mod pipeline;

pub use encoder::{
    AccelPreference, DetectedEncoder, EncoderProbeResult, VideoCodec, probe_ffmpeg,
    select_encoder_candidates,
};
pub use pipeline::{
    ExportError, ExportProgress, ExportResult, RenderBackendPreference, VideoAspectRatio,
    VideoExportConfig, VideoQualityTier, export_chart_video,
};
