//! 零落盘流式管道视频导出管线（GPU/CPU 离屏渲染 -> 有界通道 -> FFmpeg 硬件/软件编码）。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crossbeam_channel::bounded;
use mapperdx_audio::{
    AudioTrack, SfxBank, build_sfx_events, mix_offline_pcm, write_wav_stereo_16,
};
use mapperdx_muri::MuriReport;
use mapperdx_player::{
    CpuChartRenderer, OffscreenGpuTarget, PlayerConfig, PreparedChart, SkinAtlas, evaluate_scene,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::encoder::{
    AccelPreference, DetectedEncoder, VideoCodec, probe_ffmpeg, select_encoder_candidates,
};

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("未在系统路径中找到可用的 FFmpeg 可执行程序 ({0})")]
    FfmpegMissing(String),
    #[error("未找到满足条件的视频编码器: codec={0:?}, accel={1:?}")]
    NoSuitableEncoder(VideoCodec, AccelPreference),
    #[error("导出已被用户取消")]
    Cancelled,
    #[error("音频混音写出失败: {0}")]
    Audio(String),
    #[error("FFmpeg 编码进程失败 ({encoder}): {stderr}")]
    FfmpegFailed { encoder: String, stderr: String },
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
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
    /// 导出结束时间（秒，None 则导出至谱面末尾 + 1.5s）
    pub end_sec: Option<f64>,
    pub bgm_volume: f32,
    pub sfx_volume: f32,
    /// 是否对背景 PV 视频尝试硬件解码
    pub hw_decode_pv: bool,
    pub pv_video_path: Option<PathBuf>,
    pub output_path: PathBuf,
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
            bgm_volume: 0.85,
            sfx_volume: 0.75,
            hw_decode_pv: true,
            pv_video_path: None,
            output_path: PathBuf::from("output.mp4"),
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
}

struct TempFileGuard(PathBuf);
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 执行完整的谱面视频导出（自动处理硬编/软编回退、离线音频混音与多线程零落盘管道）。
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
    let probe = probe_ffmpeg(&export_cfg.ffmpeg_bin);
    if !probe.ffmpeg_available {
        return Err(ExportError::FfmpegMissing(export_cfg.ffmpeg_bin.clone()));
    }

    let candidates = select_encoder_candidates(&probe, export_cfg.codec, export_cfg.accel);
    if candidates.is_empty() {
        return Err(ExportError::NoSuitableEncoder(
            export_cfg.codec,
            export_cfg.accel,
        ));
    }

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

    // 1. 离线混音生成高精度立体声 WAV（GIF 跳过）
    let mut temp_wav_guard: Option<TempFileGuard> = None;
    if export_cfg.codec != VideoCodec::Gif {
        on_progress(ExportProgress {
            rendered_frames: 0,
            total_frames,
            fps_throughput: 0.0,
            elapsed_sec: 0.0,
            encoder_name: candidates[0].ffmpeg_name.clone(),
            is_hardware_encode: candidates[0].is_hardware,
            stage: "正在离线混音 BGM 与打击音...".to_owned(),
        });
        let sfx_events = build_sfx_events(&prepared.chart);
        let mixed = mix_offline_pcm(
            bgm,
            &sfx_events,
            sfx_bank,
            start_sec,
            end_sec,
            export_cfg.bgm_volume,
            export_cfg.sfx_volume,
        );
        let wav_path = std::env::temp_dir().join(format!(
            "mapperdx_mix_{}_{}.wav",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        write_wav_stereo_16(&wav_path, &mixed).map_err(|e| ExportError::Audio(e.to_string()))?;
        temp_wav_guard = Some(TempFileGuard(wav_path));
    }

    let wav_path_opt = temp_wav_guard.as_ref().map(|g| g.0.as_path());
    let vaapi_node = probe.vaapi_render_node.as_deref();

    // 2. 按候选优先级逐个尝试（硬件编码初始化失败时自动回退下一个或软件编码器）
    let mut last_err: Option<ExportError> = None;
    for enc in &candidates {
        if cancel.load(Ordering::Relaxed) {
            return Err(ExportError::Cancelled);
        }
        match run_single_encode_attempt(
            &prepared,
            &player_cfg,
            muri.as_ref(),
            export_cfg,
            enc,
            vaapi_node,
            wav_path_opt,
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
                log::warn!("编码器 {} 失败，尝试下一个候选: {}", enc.ffmpeg_name, err);
                last_err = Some(err);
            }
        }
    }

    Err(last_err.unwrap_or(ExportError::NoSuitableEncoder(
        export_cfg.codec,
        export_cfg.accel,
    )))
}

#[allow(clippy::too_many_arguments)]
fn run_single_encode_attempt(
    prepared: &Arc<PreparedChart>,
    player_cfg: &PlayerConfig,
    muri: Option<&Arc<MuriReport>>,
    export_cfg: &VideoExportConfig,
    enc: &DetectedEncoder,
    vaapi_node: Option<&str>,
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
    let args = build_ffmpeg_args(export_cfg, enc, vaapi_node, wav_path, width, height, fps);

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

    // 启动渲染生产者线程（有界容量 4 帧，严格控制内存占用）
    let (tx, rx) = bounded::<Vec<u8>>(4);
    let prepared_t = Arc::clone(prepared);
    let player_cfg_t = player_cfg.clone();
    let muri_t = muri.cloned();
    let cancel_t = Arc::clone(cancel);
    let backend_pref = export_cfg.render_backend;

    let render_handle = std::thread::spawn(move || -> bool {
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
            let atlas = SkinAtlas::load(
                player_cfg_t.skin_preset,
                player_cfg_t.custom_skin_dir.as_deref(),
            );
            Some(CpuChartRenderer::new(atlas))
        };
        let frame_bytes = (width * height * 4) as usize;

        for f in 0..total_frames {
            if cancel_t.load(Ordering::Relaxed) {
                break;
            }
            let t = start_sec + (f as f64 / fps as f64);
            let scene = evaluate_scene(&prepared_t, t, &player_cfg_t, muri_t.as_deref(), None);
            let mut rgba = Vec::with_capacity(frame_bytes);
            if let Some(target) = gpu.as_mut() {
                target.render_to_rgba(&scene, &mut rgba);
            } else if let Some(cpu_r) = cpu.as_ref() {
                cpu_r.render_to_rgba(width, height, &scene, &mut rgba);
            }
            if tx.send(rgba).is_err() {
                break;
            }
        }
        used_gpu
    });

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
        written_frames += 1;
        if written_frames == 1 || written_frames.is_multiple_of(10) || written_frames == total_frames {
            let elapsed = start_instant.elapsed().as_secs_f64().max(1e-4);
            on_progress(ExportProgress {
                rendered_frames: written_frames,
                total_frames,
                fps_throughput: written_frames as f64 / elapsed,
                elapsed_sec: elapsed,
                encoder_name: format!("{} [{}]", enc.ffmpeg_name, enc.backend_label),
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
    })
}

fn build_ffmpeg_args(
    cfg: &VideoExportConfig,
    enc: &DetectedEncoder,
    vaapi_node: Option<&str>,
    wav_path: Option<&Path>,
    width: u32,
    height: u32,
    fps: u32,
) -> Vec<String> {
    let mut args: Vec<String> = vec!["-y".into(), "-hide_banner".into(), "-loglevel".into(), "error".into()];

    if enc.requires_vaapi_upload
        && let Some(node) = vaapi_node
    {
        args.extend(["-vaapi_device".into(), node.to_owned()]);
    }

    // 输入 0：原始 RGBA 帧流（来自 MapperDX 渲染管线）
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

    // 可选音频输入 1（混合后的 WAV）
    let mut audio_input_idx = None;
    if let Some(wav) = wav_path {
        audio_input_idx = Some(1);
        args.extend(["-i".into(), wav.to_string_lossy().into_owned()]);
    }

    // 可选背景 PV 输入（支持硬解 `-hwaccel auto` 或软解）
    let has_pv = cfg
        .pv_video_path
        .as_ref()
        .is_some_and(|p| p.is_file());
    if has_pv && let Some(pv) = &cfg.pv_video_path {
        if cfg.hw_decode_pv {
            args.extend(["-hwaccel".into(), "auto".into()]);
        }
        args.extend(["-i".into(), pv.to_string_lossy().into_owned()]);
    }

    // 显式映射音视频轨
    args.extend(["-map".into(), "0:v:0".into()]);
    if let Some(aidx) = audio_input_idx {
        args.extend(["-map".into(), format!("{aidx}:a:0")]);
    }

    // 视频编码器与像素格式参数
    args.extend(["-c:v".into(), enc.ffmpeg_name.clone()]);
    if enc.requires_vaapi_upload {
        args.extend(["-vf".into(), "format=nv12,hwupload".into()]);
        if let Some(kbps) = cfg.bitrate_kbps {
            args.extend(["-b:v".into(), format!("{kbps}k")]);
        } else {
            args.extend(["-qp".into(), cfg.crf.clamp(12, 40).to_string()]);
        }
    } else if enc.codec == VideoCodec::Gif {
        args.extend([
            "-vf".into(),
            "split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse".into(),
        ]);
    } else {
        args.extend(["-pix_fmt".into(), "yuv420p".into()]);
        if let Some(kbps) = cfg.bitrate_kbps {
            args.extend(["-b:v".into(), format!("{kbps}k")]);
        } else if !enc.is_hardware {
            args.extend(["-crf".into(), cfg.crf.clamp(12, 42).to_string()]);
            if enc.ffmpeg_name == "libx264" || enc.ffmpeg_name == "libx265" {
                args.extend(["-preset".into(), "medium".into()]);
            }
        } else if enc.ffmpeg_name.contains("nvenc") {
            args.extend(["-cq".into(), cfg.crf.clamp(12, 40).to_string(), "-preset".into(), "p4".into()]);
        } else if enc.ffmpeg_name.contains("videotoolbox") {
            args.extend(["-q:v".into(), (100u32.saturating_sub(cfg.crf * 2)).clamp(30, 85).to_string()]);
        }
    }

    // 音频编码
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
