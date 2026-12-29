//! 跨平台 FFmpeg 硬编/软编与硬解能力探测（支持动态链接 `libav*` 与外部 `ffmpeg` 二进制）。

use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

/// FFmpeg 调用后端策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FfmpegBackend {
    /// 默认优先动态链接 FFmpeg (`libav*`)，不可用或失败时回退外部 `ffmpeg` 二进制
    #[default]
    Auto,
    /// 仅使用动态链接 FFmpeg (`libav*`)
    Linked,
    /// 仅使用外部 `ffmpeg` 二进制子进程
    Binary,
}

impl FfmpegBackend {
    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "linked" | "lib" | "dylib" | "shared" => Some(Self::Linked),
            "binary" | "bin" | "cli" | "exe" => Some(Self::Binary),
            _ => None,
        }
    }
}

/// 目标视频编码格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VideoCodec {
    H264,
    H265,
    Vp9,
    Av1,
    Gif,
}

impl VideoCodec {
    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264 (MP4)",
            Self::H265 => "H.265 / HEVC (MP4)",
            Self::Vp9 => "VP9 (WebM)",
            Self::Av1 => "AV1 (MKV/MP4)",
            Self::Gif => "GIF 动图",
        }
    }

    pub fn default_extension(self) -> &'static str {
        match self {
            Self::H264 | Self::H265 | Self::Av1 => "mp4",
            Self::Vp9 => "webm",
            Self::Gif => "gif",
        }
    }
}

/// 编解码加速策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccelPreference {
    /// 优先硬件加速，若不可用或运行失败自动回退软件编码
    AutoHardwareThenSoftware,
    /// 仅允许硬件编码
    HardwareOnly,
    /// 强制使用软件编码（追求最高兼容性与精确 CRF 控码率）
    SoftwareOnly,
}

/// 单个探测到的编码器描述。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedEncoder {
    pub ffmpeg_name: String,
    pub codec: VideoCodec,
    pub is_hardware: bool,
    pub backend_label: String,
    pub requires_vaapi_upload: bool,
}

/// FFmpeg 环境探测结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncoderProbeResult {
    pub ffmpeg_available: bool,
    #[serde(default)]
    pub linked_available: bool,
    #[serde(default)]
    pub binary_available: bool,
    #[serde(default)]
    pub backend: String,
    pub hwaccels: Vec<String>,
    pub encoders: Vec<DetectedEncoder>,
    pub vaapi_render_node: Option<String>,
}

pub(crate) fn detect_vaapi_render_node() -> Option<String> {
    for candidate in ["/dev/dri/renderD128", "/dev/dri/renderD129"] {
        if Path::new(candidate).exists() {
            return Some(candidate.to_owned());
        }
    }
    None
}

pub(crate) fn collect_encoders_from(
    has_vaapi_node: bool,
    has_enc: impl Fn(&str) -> bool,
) -> Vec<DetectedEncoder> {
    let mut encoders = Vec::new();

    // 按优先级枚举跨平台硬件编码器
    let hw_table: &[(&str, VideoCodec, &str, bool)] = &[
        ("h264_nvenc", VideoCodec::H264, "NVIDIA NVENC", false),
        ("h264_videotoolbox", VideoCodec::H264, "Apple VideoToolbox", false),
        ("h264_qsv", VideoCodec::H264, "Intel QSV", false),
        ("h264_amf", VideoCodec::H264, "AMD AMF", false),
        ("h264_vaapi", VideoCodec::H264, "VAAPI", true),
        ("hevc_nvenc", VideoCodec::H265, "NVIDIA NVENC", false),
        ("hevc_videotoolbox", VideoCodec::H265, "Apple VideoToolbox", false),
        ("hevc_qsv", VideoCodec::H265, "Intel QSV", false),
        ("hevc_amf", VideoCodec::H265, "AMD AMF", false),
        ("hevc_vaapi", VideoCodec::H265, "VAAPI", true),
        ("av1_nvenc", VideoCodec::Av1, "NVIDIA NVENC", false),
        ("av1_vaapi", VideoCodec::Av1, "VAAPI", true),
        ("vp9_vaapi", VideoCodec::Vp9, "VAAPI", true),
    ];

    for &(name, codec, label, needs_vaapi) in hw_table {
        if needs_vaapi && !has_vaapi_node {
            continue;
        }
        if has_enc(name) {
            encoders.push(DetectedEncoder {
                ffmpeg_name: name.to_owned(),
                codec,
                is_hardware: true,
                backend_label: label.to_owned(),
                requires_vaapi_upload: needs_vaapi,
            });
        }
    }

    // 跨平台软件编码器
    let sw_table: &[(&str, VideoCodec, &str)] = &[
        ("libx264", VideoCodec::H264, "Software (x264)"),
        ("libx265", VideoCodec::H265, "Software (x265)"),
        ("libvpx-vp9", VideoCodec::Vp9, "Software (libvpx-vp9)"),
        ("libsvtav1", VideoCodec::Av1, "Software (SVT-AV1)"),
        ("libaom-av1", VideoCodec::Av1, "Software (libaom)"),
        ("gif", VideoCodec::Gif, "Software (GIF)"),
    ];
    for &(name, codec, label) in sw_table {
        if has_enc(name) {
            encoders.push(DetectedEncoder {
                ffmpeg_name: name.to_owned(),
                codec,
                is_hardware: false,
                backend_label: label.to_owned(),
                requires_vaapi_upload: false,
            });
        }
    }

    encoders
}

/// 探测外部 `ffmpeg` 二进制可用的硬件与软件编解码器。
pub fn probe_binary_ffmpeg(ffmpeg_bin: &str) -> EncoderProbeResult {
    let mut res = EncoderProbeResult {
        backend: "binary".to_owned(),
        ..Default::default()
    };

    let Ok(enc_out) = Command::new(ffmpeg_bin)
        .args(["-hide_banner", "-encoders"])
        .output()
    else {
        return res;
    };
    if !enc_out.status.success() {
        return res;
    }
    res.ffmpeg_available = true;
    res.binary_available = true;

    let enc_text = String::from_utf8_lossy(&enc_out.stdout);
    if let Ok(hw_out) = Command::new(ffmpeg_bin)
        .args(["-hide_banner", "-hwaccels"])
        .output()
        && hw_out.status.success()
    {
        let hw_text = String::from_utf8_lossy(&hw_out.stdout);
        for line in hw_text.lines().skip(1) {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.ends_with(':') {
                res.hwaccels.push(trimmed.to_owned());
            }
        }
    }

    res.vaapi_render_node = detect_vaapi_render_node();
    res.encoders = collect_encoders_from(res.vaapi_render_node.is_some(), |name| {
        enc_text
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(name))
    });
    res
}

/// 默认探测（优先动态链接 `libav*`，并同步记录外部 `ffmpeg` 二进制是否可用）。
pub fn probe_ffmpeg(ffmpeg_bin: &str) -> EncoderProbeResult {
    probe_ffmpeg_with_backend(ffmpeg_bin, FfmpegBackend::Auto)
}

/// 按指定后端策略探测 FFmpeg 环境能力。
pub fn probe_ffmpeg_with_backend(ffmpeg_bin: &str, backend: FfmpegBackend) -> EncoderProbeResult {
    #[cfg(feature = "ffmpeg-lib")]
    let linked = crate::ffmpeg_lib::probe_linked_ffmpeg();
    #[cfg(not(feature = "ffmpeg-lib"))]
    let linked = EncoderProbeResult::default();

    let binary = probe_binary_ffmpeg(ffmpeg_bin);

    match backend {
        FfmpegBackend::Linked => {
            if linked.linked_available {
                let mut res = linked;
                res.binary_available = binary.binary_available;
                res
            } else {
                EncoderProbeResult {
                    ffmpeg_available: false,
                    linked_available: false,
                    binary_available: binary.binary_available,
                    backend: "linked".to_owned(),
                    ..Default::default()
                }
            }
        }
        FfmpegBackend::Binary => {
            let mut res = binary;
            res.linked_available = linked.linked_available;
            res
        }
        FfmpegBackend::Auto => {
            if linked.linked_available {
                let mut res = linked;
                res.binary_available = binary.binary_available;
                res
            } else {
                binary
            }
        }
    }
}

/// 根据编码格式与加速偏好筛选候选编码器队列（按尝试顺序排列）。
pub fn select_encoder_candidates(
    probe: &EncoderProbeResult,
    codec: VideoCodec,
    pref: AccelPreference,
) -> Vec<DetectedEncoder> {
    let mut hw: Vec<DetectedEncoder> = probe
        .encoders
        .iter()
        .filter(|e| e.codec == codec && e.is_hardware)
        .cloned()
        .collect();
    let mut sw: Vec<DetectedEncoder> = probe
        .encoders
        .iter()
        .filter(|e| e.codec == codec && !e.is_hardware)
        .cloned()
        .collect();

    match pref {
        AccelPreference::AutoHardwareThenSoftware => {
            hw.append(&mut sw);
            hw
        }
        AccelPreference::HardwareOnly => hw,
        AccelPreference::SoftwareOnly => sw,
    }
}
