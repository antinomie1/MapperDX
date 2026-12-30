//! 零落盘流式管道视频导出管线（GPU/CPU 离屏渲染 -> 有界通道 -> 动态链接 `libav*` 或外部 FFmpeg 二进制）。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender, bounded};
use mapperdx_audio::{
    AudioTrack, SfxBank, build_sfx_events, mix_offline_pcm, write_wav_stereo_16,
};
use mapperdx_muri::MuriReport;
use mapperdx_player::{
    BackgroundImage, CpuChartRenderer, OffscreenGpuTarget, PlayerConfig, PreparedChart, SkinAtlas,
    evaluate_scene, load_rgba_image,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::encoder::{
    AccelPreference, DetectedEncoder, FfmpegBackend, VideoCodec, probe_binary_ffmpeg,
    select_encoder_candidates,
};

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("未检测到可用的 FFmpeg 动态库或可执行程序 ({0})")]
    FfmpegMissing(String),
    #[error("未找到满足条件的视频编码器: codec={0:?}, accel={1:?}")]
    NoSuitableEncoder(VideoCodec, AccelPreference),
    #[error("导出已被用户取消")]
    Cancelled,
    #[error("音频混音写出失败: {0}")]
    Audio(String),
    #[error("FFmpeg 编码失败 ({encoder}): {stderr}")]
    FfmpegFailed { encoder: String, stderr: String },
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
}

/// 视频导出画面比例预设（支持 `1:1 / 4:3 / 16:9 / 9:16`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VideoAspectRatio {
    /// 1:1 正方形（经典街机盘面构图：720×720 / 1080×1080 / 1440×1440）
    Square1x1,
    /// 4:3 传统横屏（960×720 / 1440×1080 / 1920×1440）
    Classic4x3,
    /// 16:9 标准宽屏（1280×720 / 1920×1080 / 2560×1440）
    Wide16x9,
    /// 9:16 竖屏短视频（720×1280 / 1080×1920 / 1440×2560）
    Vertical9x16,
}

/// 视频导出清晰度档位（720p / 1080p / 1440p）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VideoQualityTier {
    P720,
    P1080,
    P1440,
}

impl VideoQualityTier {
    pub const ALL: [Self; 3] = [Self::P720, Self::P1080, Self::P1440];

    pub fn label(self) -> &'static str {
        match self {
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P1440 => "1440p",
        }
    }

    pub fn short_edge(self) -> u32 {
        match self {
            Self::P720 => 720,
            Self::P1080 => 1080,
            Self::P1440 => 1440,
        }
    }

    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "720" | "720p" => Some(Self::P720),
            "1080" | "1080p" => Some(Self::P1080),
            "1440" | "1440p" | "2k" => Some(Self::P1440),
            _ => None,
        }
    }
}

impl VideoAspectRatio {
    pub const ALL: [Self; 4] = [
        Self::Square1x1,
        Self::Classic4x3,
        Self::Wide16x9,
        Self::Vertical9x16,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Square1x1 => "1:1",
            Self::Classic4x3 => "4:3",
            Self::Wide16x9 => "16:9",
            Self::Vertical9x16 => "9:16",
        }
    }

    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "1:1" | "1x1" | "square" => Some(Self::Square1x1),
            "4:3" | "4x3" => Some(Self::Classic4x3),
            "16:9" | "16x9" | "wide" => Some(Self::Wide16x9),
            "9:16" | "9x16" | "vertical" | "portrait" => Some(Self::Vertical9x16),
            _ => None,
        }
    }

    /// 按清晰度档位换算精确偶数像素尺寸。
    pub fn resolution_for(self, tier: VideoQualityTier) -> (u32, u32) {
        let base = tier.short_edge();
        match self {
            Self::Square1x1 => (base, base),
            Self::Classic4x3 => ((base * 4 / 3) & !1, base),
            Self::Wide16x9 => ((base * 16 / 9) & !1, base),
            Self::Vertical9x16 => (base, (base * 16 / 9) & !1),
        }
    }

    /// 从任意 `(width, height)` 推断最匹配的比例与清晰度档位。
    pub fn infer_from_dimensions(width: u32, height: u32) -> (Self, VideoQualityTier) {
        let ratio = (width.max(1) as f64) / (height.max(1) as f64);
        let aspect = if (ratio - 1.0).abs() < 0.12 {
            Self::Square1x1
        } else if (ratio - 4.0 / 3.0).abs() < 0.18 {
            Self::Classic4x3
        } else if ratio < 0.85 {
            Self::Vertical9x16
        } else {
            Self::Wide16x9
        };
        let short = width.min(height);
        let tier = if short <= 840 {
            VideoQualityTier::P720
        } else if short <= 1260 {
            VideoQualityTier::P1080
        } else {
            VideoQualityTier::P1440
        };
        (aspect, tier)
    }
}

/// 帧渲染后端策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderBackendPreference {
    /// 优先使用 `wgpu` GPU 离屏渲染，无 GPU 时自动回退 CPU 软件光栅
    AutoGpuThenCpu,
    /// 强制仅使用 GPU 渲染
    GpuOnly,
    /// 强制使用 CPU 软件渲染
    CpuOnly,
}

/// 视频导出参数配置。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoExportConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: VideoCodec,
    pub accel: AccelPreference,
    pub render_backend: RenderBackendPreference,
    /// 画质参数（CRF/QP，推荐 16..=28，越小画质越高）
    pub crf: u32,
    /// 可选目标码率（kbps，若为 Some 则优先采用码率控制）
    pub bitrate_kbps: Option<u32>,
    /// 导出起始时间（秒）
    pub start_sec: f64,
    /// 导出结束时间（秒，None 则导出至谱面末尾 + 1.2s）
    pub end_sec: Option<f64>,
    pub bgm_volume: f32,
    pub sfx_volume: f32,
    /// 是否对背景 PV 视频尝试硬件解码
    pub hw_decode_pv: bool,
    pub pv_video_path: Option<PathBuf>,
    /// 可选静态背景图路径（如 `bg.jpg` / `bg.png`，无 PV 时生效）
    #[serde(default)]
    pub bg_image_path: Option<PathBuf>,
    pub output_path: PathBuf,
    /// FFmpeg 后端策略（默认优先动态链接，同时保留外部二进制支持）
    #[serde(default)]
    pub ffmpeg_backend: FfmpegBackend,
    pub ffmpeg_bin: String,
}

impl Default for VideoExportConfig {
    fn default() -> Self {
        Self {
            width: 1080,
            height: 1080,
            fps: 60,
            codec: VideoCodec::H264,
            accel: AccelPreference::AutoHardwareThenSoftware,
            render_backend: RenderBackendPreference::AutoGpuThenCpu,
            crf: 20,
            bitrate_kbps: None,
            start_sec: 0.0,
            end_sec: None,
            bgm_volume: 0.30,
            sfx_volume: 0.30,
            hw_decode_pv: true,
            pv_video_path: None,
            bg_image_path: None,
            output_path: PathBuf::from("output.mp4"),
            ffmpeg_backend: FfmpegBackend::Auto,
            ffmpeg_bin: "ffmpeg".to_owned(),
        }
    }
}

/// 导出实时进度回调负载。
#[derive(Debug, Clone)]
pub struct ExportProgress {
    pub rendered_frames: u64,
    pub total_frames: u64,
    pub fps_throughput: f64,
    pub elapsed_sec: f64,
    pub encoder_name: String,
    pub is_hardware_encode: bool,
    pub stage: String,
}

/// 导出成功摘要。
#[derive(Debug, Clone)]
pub struct ExportResult {
    pub output_path: PathBuf,
    pub total_frames: u64,
    pub elapsed_sec: f64,
    pub encoder_name: String,
    pub used_hardware_encode: bool,
    pub used_gpu_render: bool,
    pub used_linked_ffmpeg: bool,
}

struct TempFileGuard(PathBuf);
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 执行完整的谱面视频导出（默认动态链接 `libav*`，保留外部 `ffmpeg` 二进制回退）。
#[allow(clippy::too_many_arguments)]
pub fn export_chart_video(
    prepared: Arc<PreparedChart>,
    player_cfg: PlayerConfig,
    muri: Option<Arc<MuriReport>>,
    bgm: Option<&AudioTrack>,
    sfx_bank: &SfxBank,
    export_cfg: &VideoExportConfig,
    cancel: Arc<AtomicBool>,
    mut on_progress: impl FnMut(ExportProgress),
) -> Result<ExportResult, ExportError> {
    // 宽高强制为偶数（H.264/H.265/YUV420P 必需）
    let width = (export_cfg.width.clamp(256, 3840) / 2) * 2;
    let height = (export_cfg.height.clamp(256, 3840) / 2) * 2;
    let fps = export_cfg.fps.clamp(15, 120);

    let start_sec = export_cfg.start_sec.max(0.0);
    let end_sec = export_cfg
        .end_sec
        .unwrap_or_else(|| (prepared.chart.duration_sec + 1.2).max(start_sec + 1.0))
        .max(start_sec + 0.2);
    let duration_sec = end_sec - start_sec;
    let total_frames = ((duration_sec * fps as f64).ceil() as u64).max(1);

    // 1. 按需离线混音（动态链接模式下直接留存内存，零临时文件落盘）
    let mixed_audio = if export_cfg.codec != VideoCodec::Gif {
        on_progress(ExportProgress {
            rendered_frames: 0,
            total_frames,
            fps_throughput: 0.0,
            elapsed_sec: 0.0,
            encoder_name: String::new(),
            is_hardware_encode: false,
            stage: "正在离线混音 BGM 与打击音...".to_owned(),
        });
        let sfx_events = build_sfx_events(&prepared.chart);
        Some(mix_offline_pcm(
            bgm,
            &sfx_events,
            sfx_bank,
            start_sec,
            end_sec,
            export_cfg.bgm_volume,
            export_cfg.sfx_volume,
        ))
    } else {
        None
    };

    let mut last_err: Option<ExportError> = None;

    // 2. 构建后端尝试顺序：默认优先动态链接 libav*；GIF 在 Auto 模式下若有二进制则优先走 palettegen/paletteuse
    let try_linked_first = match export_cfg.ffmpeg_backend {
        FfmpegBackend::Linked => true,
        FfmpegBackend::Binary => false,
        FfmpegBackend::Auto => true,
    };
    let prefer_binary_for_gif = export_cfg.ffmpeg_backend == FfmpegBackend::Auto
        && export_cfg.codec == VideoCodec::Gif;

    if prefer_binary_for_gif
        && let Some(res) = try_binary_backend(
            &prepared,
            &player_cfg,
            muri.as_ref(),
            export_cfg,
            mixed_audio.as_ref(),
            width,
            height,
            fps,
            start_sec,
            total_frames,
            &cancel,
            &mut on_progress,
            &mut last_err,
        )
    {
        return Ok(res);
    }

    #[cfg(feature = "ffmpeg-lib")]
    if try_linked_first {
        if cancel.load(Ordering::Relaxed) {
            return Err(ExportError::Cancelled);
        }
        let linked_probe = crate::ffmpeg_lib::probe_linked_ffmpeg();
        let candidates =
            select_encoder_candidates(&linked_probe, export_cfg.codec, export_cfg.accel);
        let vaapi_node = linked_probe.vaapi_render_node.as_deref();

        for enc in &candidates {
            if cancel.load(Ordering::Relaxed) {
                return Err(ExportError::Cancelled);
            }
            match run_linked_encode_attempt(
                &prepared,
                &player_cfg,
                muri.as_ref(),
                export_cfg,
                enc,
                vaapi_node,
                mixed_audio.as_ref(),
                width,
                height,
                fps,
                start_sec,
                total_frames,
                &cancel,
                &mut on_progress,
            ) {
                Ok(result) => return Ok(result),
                Err(ExportError::Cancelled) => return Err(ExportError::Cancelled),
                Err(err) => {
                    log::warn!(
                        "动态链接编码器 {} 失败，尝试回退: {}",
                        enc.ffmpeg_name,
                        err
                    );
                    last_err = Some(err);
                }
            }
        }
        if export_cfg.ffmpeg_backend == FfmpegBackend::Linked {
            return Err(last_err.unwrap_or(ExportError::NoSuitableEncoder(
                export_cfg.codec,
                export_cfg.accel,
            )));
        }
    }

    #[cfg(not(feature = "ffmpeg-lib"))]
    if export_cfg.ffmpeg_backend == FfmpegBackend::Linked {
        return Err(ExportError::FfmpegMissing("当前构建未启用动态链接 FFmpeg (libav*)".to_owned()));
    }

    // 3. 外部 ffmpeg 二进制子进程后端（Binary 模式或 Auto 回退）
    if (!prefer_binary_for_gif || !try_linked_first)
        && let Some(res) = try_binary_backend(
            &prepared,
            &player_cfg,
            muri.as_ref(),
            export_cfg,
            mixed_audio.as_ref(),
            width,
            height,
            fps,
            start_sec,
            total_frames,
            &cancel,
            &mut on_progress,
            &mut last_err,
        )
    {
        return Ok(res);
    }

    Err(last_err.unwrap_or_else(|| {
        ExportError::FfmpegMissing(export_cfg.ffmpeg_bin.clone())
    }))
}

#[allow(clippy::too_many_arguments)]
fn try_binary_backend(
    prepared: &Arc<PreparedChart>,
    player_cfg: &PlayerConfig,
    muri: Option<&Arc<MuriReport>>,
    export_cfg: &VideoExportConfig,
    mixed_audio: Option<&AudioTrack>,
    width: u32,
    height: u32,
    fps: u32,
    start_sec: f64,
    total_frames: u64,
    cancel: &Arc<AtomicBool>,
    on_progress: &mut impl FnMut(ExportProgress),
    last_err: &mut Option<ExportError>,
) -> Option<ExportResult> {
    let probe = probe_binary_ffmpeg(&export_cfg.ffmpeg_bin);
    if !probe.binary_available {
        if last_err.is_none() {
            *last_err = Some(ExportError::FfmpegMissing(export_cfg.ffmpeg_bin.clone()));
        }
        return None;
    }
    let candidates = select_encoder_candidates(&probe, export_cfg.codec, export_cfg.accel);
    if candidates.is_empty() {
        *last_err = Some(ExportError::NoSuitableEncoder(
            export_cfg.codec,
            export_cfg.accel,
        ));
        return None;
    }

    let temp_wav_guard = if let Some(mixed) = mixed_audio {
        let wav_path = std::env::temp_dir().join(format!(
            "mapperdx_mix_{}_{}.wav",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        if let Err(e) = write_wav_stereo_16(&wav_path, mixed) {
            *last_err = Some(ExportError::Audio(e.to_string()));
            return None;
        }
        Some(TempFileGuard(wav_path))
    } else {
        None
    };

    let wav_path_opt = temp_wav_guard.as_ref().map(|g| g.0.as_path());
    let vaapi_node = probe.vaapi_render_node.as_deref();

    for enc in &candidates {
        if cancel.load(Ordering::Relaxed) {
            *last_err = Some(ExportError::Cancelled);
            return None;
        }
        let vaapi_modes: &[bool] = if enc.requires_vaapi_upload {
            &[true, false]
        } else {
            &[false]
        };
        for &vaapi_gpu_csc in vaapi_modes {
            if cancel.load(Ordering::Relaxed) {
                *last_err = Some(ExportError::Cancelled);
                return None;
            }
            match run_binary_encode_attempt(
                prepared,
                player_cfg,
                muri,
                export_cfg,
                enc,
                vaapi_node,
                vaapi_gpu_csc,
                wav_path_opt,
                width,
                height,
                fps,
                start_sec,
                total_frames,
                cancel,
                on_progress,
            ) {
                Ok(result) => return Some(result),
                Err(ExportError::Cancelled) => {
                    *last_err = Some(ExportError::Cancelled);
                    return None;
                }
                Err(err) => {
                    log::warn!(
                        "二进制编码器 {} (vaapi_gpu_csc={}) 失败，尝试回退: {}",
                        enc.ffmpeg_name,
                        vaapi_gpu_csc,
                        err
                    );
                    *last_err = Some(err);
                }
            }
        }
    }
    None
}

/// 共用离屏帧生产者线程：有界 6 帧缓冲复用池 + GPU 3 槽异步回读 + 背景 PV 解码 + CPU 回退。
#[allow(clippy::too_many_arguments)]
fn spawn_frame_producer(
    prepared: &Arc<PreparedChart>,
    player_cfg: &PlayerConfig,
    muri: Option<&Arc<MuriReport>>,
    export_cfg: &VideoExportConfig,
    width: u32,
    height: u32,
    fps: u32,
    start_sec: f64,
    total_frames: u64,
    cancel: &Arc<AtomicBool>,
    prefer_linked_pv: bool,
) -> (Receiver<Vec<u8>>, Sender<Vec<u8>>, JoinHandle<bool>) {
    const POOL_CAP: usize = 6;
    let (tx, rx) = bounded::<Vec<u8>>(POOL_CAP);
    let (free_tx, free_rx) = bounded::<Vec<u8>>(POOL_CAP);
    let frame_bytes = (width * height * 4) as usize;
    for _ in 0..POOL_CAP {
        let _ = free_tx.send(vec![0u8; frame_bytes]);
    }
    let prepared_t = Arc::clone(prepared);
    let player_cfg_t = player_cfg.clone();
    let muri_t = muri.cloned();
    let cancel_t = Arc::clone(cancel);
    let backend_pref = export_cfg.render_backend;
    let ffmpeg_bin_t = export_cfg.ffmpeg_bin.clone();
    let hw_decode_pv = export_cfg.hw_decode_pv;
    let pv_path_t = export_cfg.pv_video_path.clone();
    let bg_path_t = export_cfg.bg_image_path.clone();

    let handle = std::thread::spawn(move || -> bool {
        let mut gpu = match backend_pref {
            RenderBackendPreference::CpuOnly => None,
            RenderBackendPreference::AutoGpuThenCpu | RenderBackendPreference::GpuOnly => {
                OffscreenGpuTarget::try_new(
                    width,
                    height,
                    player_cfg_t.skin_preset,
                    player_cfg_t.custom_skin_dir.as_deref(),
                )
            }
        };
        let used_gpu = gpu.is_some();
        let cpu = if used_gpu {
            None
        } else {
            let atlas = SkinAtlas::load_cached(
                player_cfg_t.skin_preset,
                player_cfg_t.custom_skin_dir.as_deref(),
            );
            Some(CpuChartRenderer::new(atlas))
        };

        let mut pv_decoder = pv_path_t
            .as_deref()
            .filter(|p| p.is_file())
            .and_then(|p| {
                PvFrameDecoder::spawn(
                    &ffmpeg_bin_t,
                    p,
                    start_sec,
                    fps,
                    width,
                    height,
                    hw_decode_pv,
                    prefer_linked_pv,
                )
            });
        let static_bg = if pv_decoder.is_none() {
            bg_path_t
                .as_deref()
                .filter(|p| p.is_file())
                .and_then(|p| load_rgba_image(p).ok())
        } else {
            None
        };
        if let Some(target) = gpu.as_mut() {
            let chart_dir = bg_path_t
                .as_deref()
                .or(pv_path_t.as_deref())
                .and_then(|p| p.parent());
            target.set_chart_dir(chart_dir);
            if let Some(bg) = static_bg.as_ref() {
                target.set_background(Some(bg));
            }
        }

        if let Some(target) = gpu.as_mut() {
            let depth = target.pipeline_depth();
            let mut pipe_closed = false;
            for f in 0..total_frames {
                if cancel_t.load(Ordering::Relaxed) {
                    break;
                }
                if let Some(dec) = pv_decoder.as_mut()
                    && let Some(bg_img) = dec.next_frame()
                {
                    target.set_background(Some(&bg_img));
                    dec.recycle(bg_img);
                }
                let t = start_sec + (f as f64 / fps as f64);
                let scene = evaluate_scene(&prepared_t, t, &player_cfg_t, muri_t.as_deref(), None);
                target.submit_frame(&scene);

                if target.in_flight_count() >= depth {
                    let mut rgba = free_rx
                        .recv()
                        .unwrap_or_else(|_| Vec::with_capacity(frame_bytes));
                    if target.pop_ready_frame(&mut rgba) && tx.send(rgba).is_err() {
                        pipe_closed = true;
                        break;
                    }
                }
            }
            if !pipe_closed && !cancel_t.load(Ordering::Relaxed) {
                while target.in_flight_count() > 0 {
                    let mut rgba = free_rx
                        .recv()
                        .unwrap_or_else(|_| Vec::with_capacity(frame_bytes));
                    if !target.pop_ready_frame(&mut rgba) || tx.send(rgba).is_err() {
                        break;
                    }
                }
            } else {
                let mut discard = Vec::new();
                while target.in_flight_count() > 0 {
                    let _ = target.pop_ready_frame(&mut discard);
                }
            }
        } else if let Some(cpu_r) = cpu.as_ref() {
            for f in 0..total_frames {
                if cancel_t.load(Ordering::Relaxed) {
                    break;
                }
                let t = start_sec + (f as f64 / fps as f64);
                let scene = evaluate_scene(&prepared_t, t, &player_cfg_t, muri_t.as_deref(), None);
                let mut rgba = free_rx
                    .recv()
                    .unwrap_or_else(|_| Vec::with_capacity(frame_bytes));
                cpu_r.render_to_rgba(width, height, &scene, &mut rgba);
                if tx.send(rgba).is_err() {
                    break;
                }
            }
        }
        used_gpu
    });

    (rx, free_tx, handle)
}

#[cfg(feature = "ffmpeg-lib")]
#[allow(clippy::too_many_arguments)]
fn run_linked_encode_attempt(
    prepared: &Arc<PreparedChart>,
    player_cfg: &PlayerConfig,
    muri: Option<&Arc<MuriReport>>,
    export_cfg: &VideoExportConfig,
    enc: &DetectedEncoder,
    vaapi_node: Option<&str>,
    mixed_audio: Option<&AudioTrack>,
    width: u32,
    height: u32,
    fps: u32,
    start_sec: f64,
    total_frames: u64,
    cancel: &Arc<AtomicBool>,
    on_progress: &mut impl FnMut(ExportProgress),
) -> Result<ExportResult, ExportError> {
    let start_instant = Instant::now();
    let (auto_target_kbps, auto_maxrate_kbps) =
        recommended_bitrate_kbps(width, height, fps, export_cfg.crf, enc.codec);
    let (target_kbps, maxrate_kbps) = if let Some(kbps) = export_cfg.bitrate_kbps {
        let k = kbps.clamp(500, 100_000);
        (k, (k.saturating_mul(3) / 2).max(k + 1_000))
    } else {
        (auto_target_kbps, auto_maxrate_kbps)
    };
    let audio_sr = mixed_audio.map_or(44_100, |t| t.sample_rate);
    let mut encoder = crate::ffmpeg_lib::LinkedEncoder::open(
        &export_cfg.output_path,
        width,
        height,
        fps,
        enc,
        export_cfg.crf,
        target_kbps,
        maxrate_kbps,
        export_cfg.bitrate_kbps.is_some(),
        vaapi_node,
        mixed_audio.is_some(),
        audio_sr,
    )
    .map_err(|stderr| ExportError::FfmpegFailed {
        encoder: enc.ffmpeg_name.clone(),
        stderr,
    })?;

    let (rx, free_tx, render_handle) = spawn_frame_producer(
        prepared,
        player_cfg,
        muri,
        export_cfg,
        width,
        height,
        fps,
        start_sec,
        total_frames,
        cancel,
        true,
    );

    let mut written_frames = 0u64;
    let mut enc_err: Option<String> = None;
    for rgba in rx {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if let Err(e) = encoder.write_video_frame(&rgba) {
            enc_err = Some(e);
            break;
        }
        let _ = free_tx.try_send(rgba);
        written_frames += 1;
        if written_frames == 1
            || written_frames.is_multiple_of(10)
            || written_frames == total_frames
        {
            let elapsed = start_instant.elapsed().as_secs_f64().max(1e-4);
            on_progress(ExportProgress {
                rendered_frames: written_frames,
                total_frames,
                fps_throughput: written_frames as f64 / elapsed,
                elapsed_sec: elapsed,
                encoder_name: format!("{} [{} · libav]", enc.ffmpeg_name, enc.backend_label),
                is_hardware_encode: enc.is_hardware,
                stage: "正在渲染并编码视频帧...".to_owned(),
            });
        }
    }

    let used_gpu_render = render_handle.join().unwrap_or(false);
    if cancel.load(Ordering::Relaxed) {
        return Err(ExportError::Cancelled);
    }
    if let Some(stderr) = enc_err {
        return Err(ExportError::FfmpegFailed {
            encoder: enc.ffmpeg_name.clone(),
            stderr,
        });
    }
    if let Some(audio) = mixed_audio {
        encoder
            .write_audio_all(&audio.samples)
            .map_err(|stderr| ExportError::FfmpegFailed {
                encoder: enc.ffmpeg_name.clone(),
                stderr,
            })?;
    }
    encoder.finish().map_err(|stderr| ExportError::FfmpegFailed {
        encoder: enc.ffmpeg_name.clone(),
        stderr,
    })?;

    Ok(ExportResult {
        output_path: export_cfg.output_path.clone(),
        total_frames: written_frames,
        elapsed_sec: start_instant.elapsed().as_secs_f64(),
        encoder_name: enc.ffmpeg_name.clone(),
        used_hardware_encode: enc.is_hardware,
        used_gpu_render,
        used_linked_ffmpeg: true,
    })
}

#[allow(clippy::too_many_arguments)]
fn run_binary_encode_attempt(
    prepared: &Arc<PreparedChart>,
    player_cfg: &PlayerConfig,
    muri: Option<&Arc<MuriReport>>,
    export_cfg: &VideoExportConfig,
    enc: &DetectedEncoder,
    vaapi_node: Option<&str>,
    vaapi_gpu_csc: bool,
    wav_path: Option<&Path>,
    width: u32,
    height: u32,
    fps: u32,
    start_sec: f64,
    total_frames: u64,
    cancel: &Arc<AtomicBool>,
    on_progress: &mut impl FnMut(ExportProgress),
) -> Result<ExportResult, ExportError> {
    let start_instant = Instant::now();
    let args = build_ffmpeg_args(
        export_cfg,
        enc,
        vaapi_node,
        vaapi_gpu_csc,
        wav_path,
        width,
        height,
        fps,
    );

    let mut child = Command::new(&export_cfg.ffmpeg_bin)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| ExportError::Io(std::io::Error::other("无法获取 FFmpeg stdin 管道")))?;

    let (rx, free_tx, render_handle) = spawn_frame_producer(
        prepared,
        player_cfg,
        muri,
        export_cfg,
        width,
        height,
        fps,
        start_sec,
        total_frames,
        cancel,
        false,
    );

    let mut written_frames = 0u64;
    let mut pipe_broken = false;
    for rgba in rx {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            break;
        }
        if stdin.write_all(&rgba).is_err() {
            pipe_broken = true;
            break;
        }
        let _ = free_tx.try_send(rgba);
        written_frames += 1;
        if written_frames == 1
            || written_frames.is_multiple_of(10)
            || written_frames == total_frames
        {
            let elapsed = start_instant.elapsed().as_secs_f64().max(1e-4);
            on_progress(ExportProgress {
                rendered_frames: written_frames,
                total_frames,
                fps_throughput: written_frames as f64 / elapsed,
                elapsed_sec: elapsed,
                encoder_name: format!("{} [{} · cli]", enc.ffmpeg_name, enc.backend_label),
                is_hardware_encode: enc.is_hardware,
                stage: "正在渲染并编码视频帧...".to_owned(),
            });
        }
    }
    drop(stdin);

    let used_gpu_render = render_handle.join().unwrap_or(false);
    let output = child.wait_with_output()?;

    if cancel.load(Ordering::Relaxed) {
        return Err(ExportError::Cancelled);
    }

    if pipe_broken || !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        return Err(ExportError::FfmpegFailed {
            encoder: enc.ffmpeg_name.clone(),
            stderr,
        });
    }

    Ok(ExportResult {
        output_path: export_cfg.output_path.clone(),
        total_frames: written_frames,
        elapsed_sec: start_instant.elapsed().as_secs_f64(),
        encoder_name: enc.ffmpeg_name.clone(),
        used_hardware_encode: enc.is_hardware,
        used_gpu_render,
        used_linked_ffmpeg: false,
    })
}

/// 后台异步预读 PV 解码器：优先动态链接 `libav*`，回退外部 `ffmpeg` 二进制。
struct PvFrameDecoder {
    rx: Receiver<BackgroundImage>,
    free_tx: Sender<BackgroundImage>,
    stop: Arc<AtomicBool>,
    reader_handle: Option<JoinHandle<()>>,
}

impl PvFrameDecoder {
    fn compute_pv_dimensions(stage_w: u32, stage_h: u32) -> (u32, u32) {
        let max_long = 1440.0_f64;
        let sw = stage_w.max(256) as f64;
        let sh = stage_h.max(256) as f64;
        let long = sw.max(sh);
        let scale = if long > max_long { max_long / long } else { 1.0 };
        let pw = (((sw * scale).round() as u32).max(256) & !1).max(2);
        let ph = (((sh * scale).round() as u32).max(256) & !1).max(2);
        (pw, ph)
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn(
        ffmpeg_bin: &str,
        pv_path: &Path,
        start_sec: f64,
        fps: u32,
        stage_w: u32,
        stage_h: u32,
        hw_decode: bool,
        prefer_linked: bool,
    ) -> Option<Self> {
        let (pw, ph) = Self::compute_pv_dimensions(stage_w, stage_h);

        #[cfg(feature = "ffmpeg-lib")]
        if prefer_linked
            && let Some(mut linked) =
                crate::ffmpeg_lib::LinkedPvDecoder::open(pv_path, start_sec, fps, pw, ph, hw_decode)
        {
            let (tx, rx) = bounded::<BackgroundImage>(4);
            let (free_tx, free_rx) = bounded::<BackgroundImage>(4);
            let frame_bytes = (pw * ph * 4) as usize;
            for _ in 0..4 {
                let _ = free_tx.send(BackgroundImage {
                    width: pw,
                    height: ph,
                    rgba: vec![0u8; frame_bytes],
                });
            }
            let stop = Arc::new(AtomicBool::new(false));
            let stop_t = Arc::clone(&stop);
            let reader_handle = std::thread::spawn(move || {
                while !stop_t.load(Ordering::Relaxed) {
                    let Ok(mut img) = free_rx.recv() else {
                        break;
                    };
                    if stop_t.load(Ordering::Relaxed) || !linked.next_frame(&mut img.rgba) {
                        break;
                    }
                    if tx.send(img).is_err() {
                        break;
                    }
                }
            });
            return Some(Self {
                rx,
                free_tx,
                stop,
                reader_handle: Some(reader_handle),
            });
        }
        let _ = prefer_linked;

        let filter_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 6);
        let mut spawned: Option<Child> = None;
        for try_hw in [hw_decode, false] {
            if !hw_decode && try_hw {
                continue;
            }
            let mut args: Vec<String> = vec![
                "-hide_banner".into(),
                "-loglevel".into(),
                "error".into(),
                "-threads".into(),
                "0".into(),
                "-filter_threads".into(),
                filter_threads.to_string(),
            ];
            if try_hw {
                args.extend(["-hwaccel".into(), "auto".into()]);
            }
            if start_sec > 0.001 {
                args.extend(["-ss".into(), format!("{start_sec:.6}")]);
            }
            args.extend([
                "-i".into(),
                pv_path.to_string_lossy().into_owned(),
                "-vf".into(),
                format!(
                    "fps={fps},scale={pw}:{ph}:force_original_aspect_ratio=increase,crop={pw}:{ph},format=rgba"
                ),
                "-f".into(),
                "rawvideo".into(),
                "-pix_fmt".into(),
                "rgba".into(),
                "pipe:1".into(),
            ]);
            if let Ok(child) = Command::new(ffmpeg_bin)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                spawned = Some(child);
                break;
            }
        }
        let mut child = spawned?;
        let mut stdout = child.stdout.take()?;

        let (tx, rx) = bounded::<BackgroundImage>(4);
        let (free_tx, free_rx) = bounded::<BackgroundImage>(4);
        let frame_bytes = (pw * ph * 4) as usize;
        for _ in 0..4 {
            let _ = free_tx.send(BackgroundImage {
                width: pw,
                height: ph,
                rgba: vec![0u8; frame_bytes],
            });
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);

        let reader_handle = std::thread::spawn(move || {
            while !stop_t.load(Ordering::Relaxed) {
                let Ok(mut img) = free_rx.recv() else {
                    break;
                };
                if stop_t.load(Ordering::Relaxed) {
                    break;
                }
                if stdout.read_exact(&mut img.rgba).is_err() {
                    break;
                }
                if tx.send(img).is_err() {
                    break;
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        });

        Some(Self {
            rx,
            free_tx,
            stop,
            reader_handle: Some(reader_handle),
        })
    }

    fn next_frame(&mut self) -> Option<BackgroundImage> {
        self.rx.recv().ok()
    }

    fn recycle(&self, img: BackgroundImage) {
        let _ = self.free_tx.try_send(img);
    }
}

impl Drop for PvFrameDecoder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        while self.rx.try_recv().is_ok() {}
        if let Some(h) = self.reader_handle.take() {
            let _ = self.free_tx.try_send(BackgroundImage {
                width: 0,
                height: 0,
                rgba: Vec::new(),
            });
            let _ = h.join();
        }
    }
}

/// 按分辨率、帧率、画质参数 (CRF) 与编码格式计算合理的目标码率与 VBV 峰值上限（kbps）。
fn recommended_bitrate_kbps(
    width: u32,
    height: u32,
    fps: u32,
    crf: u32,
    codec: VideoCodec,
) -> (u32, u32) {
    let pps = (width as f64) * (height as f64) * (fps as f64);
    let ref_pps = 1920.0 * 1080.0 * 60.0;
    let res_scale = (pps / ref_pps).max(0.05).powf(0.82);
    let crf_clamped = crf.clamp(10, 36) as f64;
    let quality_scale = 2.0_f64.powf((20.0 - crf_clamped) / 6.0);
    let codec_factor = match codec {
        VideoCodec::H264 => 1.0,
        VideoCodec::H265 => 0.72,
        VideoCodec::Vp9 => 0.70,
        VideoCodec::Av1 => 0.62,
        VideoCodec::Gif => 1.0,
    };
    let target = (10_000.0 * res_scale * quality_scale * codec_factor).round() as u32;
    let target = target.clamp(1_500, 48_000);
    let maxrate = ((target as f64 * 1.6).round() as u32).clamp(2_500, 68_000);
    (target, maxrate)
}

#[allow(clippy::too_many_arguments)]
fn build_ffmpeg_args(
    cfg: &VideoExportConfig,
    enc: &DetectedEncoder,
    vaapi_node: Option<&str>,
    vaapi_gpu_csc: bool,
    wav_path: Option<&Path>,
    width: u32,
    height: u32,
    fps: u32,
) -> Vec<String> {
    let filter_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8);
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-threads".into(),
        "0".into(),
        "-filter_threads".into(),
        filter_threads.to_string(),
    ];

    if enc.requires_vaapi_upload
        && let Some(node) = vaapi_node
    {
        args.extend(["-vaapi_device".into(), node.to_owned()]);
    }

    args.extend([
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgba".into(),
        "-s".into(),
        format!("{width}x{height}"),
        "-r".into(),
        fps.to_string(),
        "-i".into(),
        "pipe:0".into(),
    ]);

    let mut audio_input_idx = None;
    if let Some(wav) = wav_path {
        audio_input_idx = Some(1);
        args.extend(["-i".into(), wav.to_string_lossy().into_owned()]);
    }

    args.extend(["-map".into(), "0:v:0".into()]);
    if let Some(aidx) = audio_input_idx {
        args.extend(["-map".into(), format!("{aidx}:a:0")]);
    }

    let (auto_target_kbps, auto_maxrate_kbps) =
        recommended_bitrate_kbps(width, height, fps, cfg.crf, enc.codec);
    let (target_kbps, maxrate_kbps) = if let Some(kbps) = cfg.bitrate_kbps {
        let k = kbps.clamp(500, 100_000);
        (k, (k.saturating_mul(3) / 2).max(k + 1_000))
    } else {
        (auto_target_kbps, auto_maxrate_kbps)
    };
    let bufsize_kbps = maxrate_kbps.saturating_mul(2);
    let gop = (fps * 2).max(30);

    args.extend(["-c:v".into(), enc.ffmpeg_name.clone()]);
    if enc.requires_vaapi_upload {
        let vf = if vaapi_gpu_csc {
            "hwupload,scale_vaapi=format=nv12:out_color_matrix=bt709:out_range=tv"
        } else {
            "format=nv12,hwupload"
        };
        args.extend([
            "-vf".into(),
            vf.into(),
            "-rc_mode".into(),
            "VBR".into(),
            "-b:v".into(),
            format!("{target_kbps}k"),
            "-maxrate".into(),
            format!("{maxrate_kbps}k"),
            "-bufsize".into(),
            format!("{bufsize_kbps}k"),
            "-g".into(),
            gop.to_string(),
            "-bf".into(),
            "0".into(),
        ]);
    } else if enc.codec == VideoCodec::Gif {
        args.extend([
            "-vf".into(),
            "split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse".into(),
        ]);
    } else {
        args.extend(["-pix_fmt".into(), "yuv420p".into(), "-g".into(), gop.to_string()]);
        if cfg.bitrate_kbps.is_some() {
            args.extend([
                "-b:v".into(),
                format!("{target_kbps}k"),
                "-maxrate".into(),
                format!("{maxrate_kbps}k"),
                "-bufsize".into(),
                format!("{bufsize_kbps}k"),
            ]);
            if enc.ffmpeg_name == "libx264" || enc.ffmpeg_name == "libx265" {
                args.extend(["-preset".into(), "fast".into()]);
            } else if enc.ffmpeg_name.contains("nvenc") {
                args.extend([
                    "-rc".into(),
                    "vbr".into(),
                    "-preset".into(),
                    "p4".into(),
                    "-bf".into(),
                    "0".into(),
                ]);
            }
        } else if !enc.is_hardware {
            let crf = cfg.crf.clamp(12, 42);
            if enc.ffmpeg_name == "libx264" || enc.ffmpeg_name == "libx265" {
                args.extend([
                    "-crf".into(),
                    crf.to_string(),
                    "-preset".into(),
                    "fast".into(),
                    "-maxrate".into(),
                    format!("{maxrate_kbps}k"),
                    "-bufsize".into(),
                    format!("{bufsize_kbps}k"),
                ]);
            } else if enc.ffmpeg_name == "libvpx-vp9" {
                args.extend([
                    "-crf".into(),
                    crf.to_string(),
                    "-b:v".into(),
                    "0".into(),
                    "-maxrate".into(),
                    format!("{maxrate_kbps}k"),
                    "-deadline".into(),
                    "good".into(),
                    "-cpu-used".into(),
                    "4".into(),
                    "-row-mt".into(),
                    "1".into(),
                ]);
            } else if enc.ffmpeg_name == "libsvtav1" {
                args.extend([
                    "-crf".into(),
                    crf.saturating_add(6).clamp(18, 50).to_string(),
                    "-preset".into(),
                    "7".into(),
                ]);
            } else if enc.ffmpeg_name == "libaom-av1" {
                args.extend([
                    "-crf".into(),
                    crf.saturating_add(6).clamp(18, 50).to_string(),
                    "-b:v".into(),
                    "0".into(),
                    "-cpu-used".into(),
                    "6".into(),
                    "-row-mt".into(),
                    "1".into(),
                ]);
            }
        } else if enc.ffmpeg_name.contains("nvenc") {
            args.extend([
                "-rc".into(),
                "vbr".into(),
                "-cq".into(),
                cfg.crf.clamp(12, 40).to_string(),
                "-b:v".into(),
                "0".into(),
                "-maxrate".into(),
                format!("{maxrate_kbps}k"),
                "-bufsize".into(),
                format!("{bufsize_kbps}k"),
                "-preset".into(),
                "p4".into(),
                "-bf".into(),
                "0".into(),
            ]);
        } else if enc.ffmpeg_name.contains("qsv") {
            args.extend([
                "-global_quality".into(),
                cfg.crf.clamp(14, 40).to_string(),
                "-maxrate".into(),
                format!("{maxrate_kbps}k"),
                "-bufsize".into(),
                format!("{bufsize_kbps}k"),
            ]);
        } else if enc.ffmpeg_name.contains("amf") {
            args.extend([
                "-rc".into(),
                "vbr_peak".into(),
                "-b:v".into(),
                format!("{target_kbps}k"),
                "-maxrate".into(),
                format!("{maxrate_kbps}k"),
            ]);
        } else if enc.ffmpeg_name.contains("videotoolbox") {
            args.extend([
                "-q:v".into(),
                (100u32.saturating_sub(cfg.crf * 2)).clamp(30, 85).to_string(),
                "-maxrate".into(),
                format!("{maxrate_kbps}k"),
            ]);
        } else {
            args.extend([
                "-b:v".into(),
                format!("{target_kbps}k"),
                "-maxrate".into(),
                format!("{maxrate_kbps}k"),
                "-bufsize".into(),
                format!("{bufsize_kbps}k"),
            ]);
        }
    }

    if audio_input_idx.is_some() {
        if enc.codec == VideoCodec::Vp9 {
            args.extend(["-c:a".into(), "libopus".into(), "-b:a".into(), "192k".into()]);
        } else {
            args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
        }
        args.push("-shortest".into());
    }

    if matches!(enc.codec, VideoCodec::H264 | VideoCodec::H265 | VideoCodec::Av1) {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }

    args.push(cfg.output_path.to_string_lossy().into_owned());
    args
}
