//! `mapperdx-web-editor`：将完整 MapperDX 编辑器（全部 `crates/mapperdx-app/ui/` TSX + Simai 高亮器 + 180 TPS 无理分析 + `nsh-gpu` 实时 1:1 WebGPU 谱面播放器）编译为单个 WebAssembly 模块运行于浏览器。

#[cfg(target_arch = "wasm32")]
pub use nsh_platform_web::*;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
#[cfg(target_arch = "wasm32")]
use std::time::Duration;

use mapperdx_muri::{MuriAlertLevel, MuriConfig, MuriReport, analyze_muri};
use mapperdx_player::{
    BackgroundImage, CpuChartRenderer, PlayerConfig, PreparedChart, SkinAtlas, SkinPreset,
    WgpuChartRenderer, decode_rgba_image, evaluate_scene, register_hud_font_bytes,
};
use mapperdx_simai::{
    Chart, ChartBookmark, ChartStats, DiagnosticSeverity, Difficulty, MaidataDocument, MirrorAxis,
    NoteKind, ParseOptions, auto_complete_durations, build_sfx_events, compute_stats,
    cursor_to_time, extract_bookmarks, mirror_chart_text, normalize_chart_text,
    normalize_fullwidth, parse_chart, reset_to_lane_one, rotate_chart_text,
    selection_beat_summary, strip_alpha_syntax, time_to_cursor,
};
#[cfg(target_arch = "wasm32")]
use nsh_base::editor::{
    EditorHighlighter, EditorLanguage, EditorText, EditorTextEdit, EditorToken, EditorTokens,
    register_highlighter, register_language,
};
#[cfg(target_arch = "wasm32")]
use nsh_core::element::Registry as UiRegistry;
#[cfg(target_arch = "wasm32")]
use nsh_core::time::Instant;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

const BUNDLED_APP_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/app.js"));
const MAX_LOGS: usize = 160;

// ---------------------------------------------------------------------------
// Simai / Alpha 增量语法高亮器（使用 nsh_core::time::Instant，100% WASM 安全）
// ---------------------------------------------------------------------------

#[cfg(target_arch = "wasm32")]
mod simai_hl {
    use super::*;

    static SIMAI_LANG: EditorLanguage = EditorLanguage::new("Simai")
        .aliases(&["simai", "maidata"])
        .extensions(&["simai", "txt"])
        .line_comment("||");

    pub(crate) fn register_simai_language() {
        register_language(&SIMAI_LANG);
        register_highlighter("simai", || Box::new(SimaiHighlighter::default()));
    }

    #[derive(Default)]
    struct SimaiHighlighter {
        frontier: usize,
    }

    impl EditorHighlighter for SimaiHighlighter {
        fn edited(&mut self, edit: &EditorTextEdit) {
            self.frontier = self.frontier.min(edit.first_line);
        }

        fn highlight(
            &mut self,
            text: &EditorText,
            last_line: usize,
            budget: Duration,
            tokens: &mut EditorTokens,
        ) -> bool {
            let total_lines = text.rope().len_lines();
            let target = last_line.min(total_lines.saturating_sub(1));
            let start = Instant::now();
            let mut buf = String::new();

            while self.frontier <= target && self.frontier < total_lines {
                let line_idx = self.frontier;
                let byte_off = text.rope().line_to_byte(line_idx);
                text.read_line(byte_off, &mut buf);
                let line_str = buf.trim_end_matches('\n');
                tokens.line(line_idx, tokenize_simai_line(line_str));
                self.frontier += 1;
                if start.elapsed() >= budget {
                    break;
                }
            }
            self.frontier > target || self.frontier >= total_lines
        }

        fn frontier(&self) -> usize {
            self.frontier
        }

        fn guess(
            &mut self,
            text: &EditorText,
            first_line: usize,
            mut offset: usize,
            last_line: usize,
            tokens: &mut EditorTokens,
        ) -> bool {
            let mut buf = String::new();
            for line_idx in first_line..=last_line {
                if !text.read_line(offset, &mut buf) && buf.is_empty() {
                    break;
                }
                offset += buf.len();
                let line_str = buf.trim_end_matches('\n');
                tokens.line(line_idx, tokenize_simai_line(line_str));
            }
            true
        }
    }

    fn tokenize_simai_line(line: &str) -> Vec<(std::ops::Range<usize>, EditorToken)> {
        let mut out = Vec::new();
        let bytes = line.as_bytes();
        let mut i = 0;

        while i < bytes.len() {
            let b = bytes[i];
            if b == b'|' && i + 1 < bytes.len() && bytes[i + 1] == b'|' {
                out.push((i..bytes.len(), EditorToken::Comment));
                break;
            }
            if b == b'|' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                let end = line[i + 2..]
                    .find("*|")
                    .map(|r| i + 2 + r + 2)
                    .unwrap_or(bytes.len());
                out.push((i..end, EditorToken::Comment));
                i = end;
                continue;
            }
            if b == b'(' {
                let end = line[i + 1..]
                    .find(')')
                    .map(|r| i + 1 + r + 1)
                    .unwrap_or(bytes.len());
                out.push((i..end, EditorToken::Keyword));
                i = end;
                continue;
            }
            if b == b'{' {
                let end = line[i + 1..]
                    .find('}')
                    .map(|r| i + 1 + r + 1)
                    .unwrap_or(bytes.len());
                out.push((i..end, EditorToken::Keyword));
                i = end;
                continue;
            }
            if b == b'[' {
                let end = line[i + 1..]
                    .find(']')
                    .map(|r| i + 1 + r + 1)
                    .unwrap_or(bytes.len());
                out.push((i..end, EditorToken::Number));
                i = end;
                continue;
            }
            if b == b'<' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_alphabetic() {
                let end = line[i + 1..]
                    .find('>')
                    .map(|r| i + 1 + r + 1)
                    .unwrap_or(bytes.len());
                out.push((i..end, EditorToken::Attr));
                i = end;
                continue;
            }
            if b == b'@' {
                let mut end = i + 1;
                while end < bytes.len() && !bytes[end].is_ascii_whitespace() && bytes[end] != b',' {
                    end += 1;
                }
                out.push((i..end, EditorToken::Title));
                i = end;
                continue;
            }
            if matches!(b, b'b' | b'x' | b'f' | b'm') {
                out.push((i..i + 1, EditorToken::Built));
                i += 1;
                continue;
            }
            if matches!(b, b'A' | b'B' | b'C' | b'D' | b'E' | b'X') {
                let mut end = i + 1;
                if end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                out.push((i..end, EditorToken::String));
                i = end;
                continue;
            }
            if matches!(
                b,
                b'-' | b'^' | b'<' | b'>' | b'v' | b'V' | b'p' | b'q' | b's' | b'z' | b'w' | b'*' | b'/'
            ) {
                out.push((i..i + 1, EditorToken::Keyword));
                i += 1;
                continue;
            }

            let ch = line[i..].chars().next().unwrap();
            i += ch.len_utf8();
        }
        out
    }
}

// ---------------------------------------------------------------------------
// 兼容 WebGPU + WebGL2 的浏览器 <canvas> 实时谱面渲染器（挂载于 nativeComponent）
// ---------------------------------------------------------------------------

struct WebRenderShared {
    prepared: Arc<PreparedChart>,
    player_config: PlayerConfig,
    muri_report: Option<Arc<MuriReport>>,
    atlas: Arc<SkinAtlas>,
    atlas_rev: u64,
    bg_image: Option<(u64, Arc<BackgroundImage>)>,
    custom_images: Vec<(String, Vec<u8>)>,
    custom_rev: u64,
    is_playing: bool,
    playhead_sec: f64,
    dirty_frames: AtomicU8,
}

impl WebRenderShared {
    fn wake(&self) {
        self.dirty_frames.store(2, Ordering::Release);
    }
}

/// 挂载到 `nsh` `nativeComponent("mapperdx/player")` `<canvas>` 上的 WebGPU / WebGL2 实时渲染实例。
#[wasm_bindgen]
pub struct WebCanvasPlayer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_config: wgpu::SurfaceConfiguration,
    renderer: WgpuChartRenderer,
    shared: Arc<Mutex<WebRenderShared>>,
    uploaded_atlas_rev: u64,
    uploaded_bg_id: u64,
    uploaded_custom_rev: u64,
}

#[cfg(target_arch = "wasm32")]
async fn init_web_canvas_wgpu(
    canvas: HtmlCanvasElement,
    width: u32,
    height: u32,
) -> Result<(wgpu::Surface<'static>, wgpu::Device, wgpu::Queue, wgpu::SurfaceConfiguration), JsValue> {
    let instance = wgpu::util::new_instance_with_webgpu_detection(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    })
    .await;

    let surface = instance
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
        .map_err(|e| JsValue::from_str(&format!("创建 Canvas Surface 失败: {e}")))?;

    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })
        .await
        .map_err(|e| JsValue::from_str(&format!("未找到可用 WebGPU / WebGL2 适配器: {e}")))?;

    let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("mapperdx-web-editor-device"),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            ..Default::default()
        })
        .await
        .map_err(|e| JsValue::from_str(&format!("请求 GPU 设备失败: {e}")))?;

    let caps = surface.get_capabilities(&adapter);
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| !f.is_srgb())
        .or_else(|| caps.formats.first().copied())
        .unwrap_or(wgpu::TextureFormat::Rgba8Unorm);

    let surface_config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        color_space: wgpu::SurfaceColorSpace::Auto,
        width: width.max(16),
        height: height.max(16),
        present_mode: wgpu::PresentMode::AutoVsync,
        desired_maximum_frame_latency: 2,
        alpha_mode: caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto),
        view_formats: vec![],
    };
    surface.configure(&device, &surface_config);
    Ok((surface, device, queue, surface_config))
}

#[wasm_bindgen]
impl WebCanvasPlayer {
    #[cfg(target_arch = "wasm32")]
    pub async fn create(canvas: HtmlCanvasElement) -> Result<WebCanvasPlayer, JsValue> {
        let width = canvas.width().max(16);
        let height = canvas.height().max(16);
        let (surface, device, queue, surface_config) =
            init_web_canvas_wgpu(canvas, width, height).await?;
        let format = surface_config.format;

        let shared = Arc::clone(&global_state().lock().render_shared);
        let (atlas, atlas_rev) = {
            let sh = shared.lock();
            sh.wake();
            (Arc::clone(&sh.atlas), sh.atlas_rev)
        };
        let renderer = WgpuChartRenderer::new(&device, &queue, format, atlas);

        Ok(Self {
            surface,
            device,
            queue,
            surface_config,
            renderer,
            shared,
            uploaded_atlas_rev: atlas_rev,
            uploaded_bg_id: 0,
            uploaded_custom_rev: 0,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn create(_canvas: HtmlCanvasElement) -> Result<WebCanvasPlayer, JsValue> {
        Err(JsValue::from_str("WebCanvasPlayer 仅运行在 wasm32 浏览器环境"))
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(16);
        let h = height.max(16);
        if self.surface_config.width == w && self.surface_config.height == h {
            return;
        }
        self.surface_config.width = w;
        self.surface_config.height = h;
        self.surface.configure(&self.device, &self.surface_config);
        self.shared.lock().wake();
    }

    /// 仅当播放中或画面脏标记非零时执行渲染，闲置零 GPU 消耗。
    pub fn render_if_needed(&mut self) -> Result<(), JsValue> {
        let (
            prepared,
            cfg,
            muri,
            atlas,
            atlas_rev,
            bg_img,
            custom_imgs,
            custom_rev,
            playhead_sec,
        ) = {
            let st = self.shared.lock();
            let cur_dirty = st.dirty_frames.load(Ordering::Acquire);
            if !st.is_playing
                && cur_dirty == 0
                && st.atlas_rev == self.uploaded_atlas_rev
                && st.custom_rev == self.uploaded_custom_rev
                && st.bg_image.as_ref().map(|(id, _)| *id).unwrap_or(0) == self.uploaded_bg_id
            {
                return Ok(());
            }
            if cur_dirty > 0 {
                st.dirty_frames.store(cur_dirty - 1, Ordering::Release);
            }
            let pending_custom = if st.custom_rev != self.uploaded_custom_rev {
                Some(st.custom_images.clone())
            } else {
                None
            };
            (
                Arc::clone(&st.prepared),
                st.player_config.clone(),
                st.muri_report.clone(),
                Arc::clone(&st.atlas),
                st.atlas_rev,
                st.bg_image.clone(),
                pending_custom,
                st.custom_rev,
                st.playhead_sec,
            )
        };

        if atlas_rev != self.uploaded_atlas_rev {
            self.renderer.set_atlas(&self.device, &self.queue, atlas);
            self.uploaded_atlas_rev = atlas_rev;
        }
        let target_bg_id = bg_img.as_ref().map(|(id, _)| *id).unwrap_or(0);
        if target_bg_id != self.uploaded_bg_id {
            self.renderer.set_background(
                &self.device,
                &self.queue,
                bg_img.as_ref().map(|(_, b)| b.as_ref()),
            );
            self.uploaded_bg_id = target_bg_id;
        }
        if let Some(imgs) = custom_imgs {
            self.renderer.clear_custom_images();
            for (rel, bytes) in &imgs {
                self.renderer
                    .register_custom_image_bytes(&self.device, &self.queue, rel, bytes);
            }
            self.uploaded_custom_rev = custom_rev;
        }

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                self.surface.configure(&self.device, &self.surface_config);
                f
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.surface_config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(JsValue::from_str("获取 Canvas 渲染帧失败"));
            }
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mapperdx-web-editor-encoder"),
            });
        let scene = evaluate_scene(&prepared, playhead_sec, &cfg, muri.as_deref(), None);
        self.renderer.render(
            &self.device,
            &self.queue,
            &mut encoder,
            &view,
            self.surface_config.width,
            self.surface_config.height,
            &scene,
        );
        self.queue.submit(Some(encoder.finish()));
        self.queue.present(frame);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 完整 Web 编辑器后端状态（1:1 对齐 crates/mapperdx-app/ui/store.ts 协议）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogEntryDto {
    id: u64,
    level: &'static str,
    tag: String,
    message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DifficultySummaryDto {
    slot: usize,
    label: &'static str,
    level: String,
    designer: String,
    has_chart: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MetadataDto {
    title: String,
    artist: String,
    designer: String,
    whole_bpm: String,
    first_offset_sec: String,
    active_level: String,
    active_designer: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DiagnosticDto {
    line: u32,
    col: u32,
    len: u32,
    time_sec: f64,
    severity: &'static str,
    source: &'static str,
    message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MuriItemDto {
    time_sec: f64,
    line: u32,
    col: u32,
    level: &'static str,
    kind: &'static str,
    detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MuriSummaryDto {
    muri_count: usize,
    warning_count: usize,
    overlap: usize,
    tap_on_slide: usize,
    slide_head_tap: usize,
    slide_too_fast: usize,
    multi_touch: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MuriReportDto {
    summary: MuriSummaryDto,
    items: Vec<MuriItemDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TimelineMetaDto {
    bpm_points: Vec<[f64; 2]>,
    note_ticks: Vec<[f32; 2]>,
    first_offset_sec: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChartSnapshotDto {
    active_difficulty: usize,
    difficulties: Vec<DifficultySummaryDto>,
    metadata: MetadataDto,
    stats: ChartStats,
    diagnostics: Vec<DiagnosticDto>,
    muri: MuriReportDto,
    bookmarks: Vec<ChartBookmark>,
    timeline: TimelineMetaDto,
    duration_sec: f64,
    dirty: bool,
}

fn default_settings_json() -> Value {
    json!({
        "theme_id": "dark",
        "locale": "zh-CN",
        "enable_alpha_syntax": false,
        "auto_muri_analysis": true,
        "editor_font_size": 18.0,
        "editor_soft_wrap": false,
        "swap_layout": false,
        "library_dir": null,
        "recent_paths": [],
        "custom_sfx_dir": null,
        "player": serde_json::to_value(PlayerConfig::default()).unwrap_or(json!({})),
        "audio": {
            "bgm_volume": 0.8,
            "sfx_volume": 0.75,
            "offset_ms": 0.0,
            "playback_rate": 1.0,
            "muted": false
        },
        "muri": serde_json::to_value(MuriConfig::default()).unwrap_or(json!({})),
        "export": {
            "width": 1080,
            "height": 1080,
            "fps": 60,
            "codec": "H264",
            "accel": "AutoHardwareThenSoftware",
            "render_backend": "AutoGpuThenCpu",
            "crf": 20,
            "bitrate_kbps": null,
            "start_sec": 0.0,
            "end_sec": null,
            "bgm_volume": 0.85,
            "sfx_volume": 0.75,
            "hw_decode_pv": true,
            "pv_video_path": null,
            "bg_image_path": null,
            "output_path": "output.mp4",
            "ffmpeg_backend": "Auto",
            "ffmpeg_bin": "ffmpeg"
        }
    })
}

fn build_timeline_meta(chart: &Chart) -> TimelineMetaDto {
    let mut bpm_points = Vec::with_capacity(chart.bpm_changes.len().max(1));
    for bc in &chart.bpm_changes {
        bpm_points.push([bc.time_sec, bc.bpm]);
    }
    if bpm_points.is_empty() {
        bpm_points.push([chart.first_offset_sec, 120.0]);
    }
    let mut note_ticks = Vec::with_capacity(chart.notes.len());
    for n in &chart.notes {
        let kind_id: f32 = if n.is_break {
            4.0
        } else {
            match n.kind {
                NoteKind::Tap => 0.0,
                NoteKind::Hold => 1.0,
                NoteKind::Slide => 2.0,
                NoteKind::Touch | NoteKind::TouchHold => 3.0,
                NoteKind::NoiseZone => 3.0,
            }
        };
        note_ticks.push([n.time_sec as f32, kind_id]);
    }
    TimelineMetaDto {
        bpm_points,
        note_ticks,
        first_offset_sec: chart.first_offset_sec,
    }
}

fn line_col_to_byte(text: &str, line_0: u32, col_0: u32) -> usize {
    let mut byte_off = 0usize;
    for (idx, line) in text.split('\n').enumerate() {
        if idx == line_0 as usize {
            let col_bytes = line
                .char_indices()
                .nth(col_0 as usize)
                .map(|(b, _)| b)
                .unwrap_or(line.len());
            return byte_off + col_bytes;
        }
        byte_off += line.len() + 1;
    }
    text.len()
}

fn muri_kind_str(kind: mapperdx_muri::MuriKind) -> &'static str {
    match kind {
        mapperdx_muri::MuriKind::Overlap => "overlap",
        mapperdx_muri::MuriKind::TapOnSlide => "tapOnSlide",
        mapperdx_muri::MuriKind::SlideHeadTap => "slideHeadTap",
        mapperdx_muri::MuriKind::SlideTooFast => "slideTooFast",
        mapperdx_muri::MuriKind::MultiTouch => "multiTouch",
    }
}

struct WebEditorState {
    document: MaidataDocument,
    maidata_name: Option<String>,
    bgm_name: Option<String>,
    cover_name: Option<String>,
    dirty: bool,
    active_difficulty: Difficulty,
    chart_text: String,
    prepared: Arc<PreparedChart>,
    syntax_diags: Vec<mapperdx_simai::Diagnostic>,
    diagnostics: Vec<DiagnosticDto>,
    stats: ChartStats,
    bookmarks: Vec<ChartBookmark>,
    timeline: TimelineMetaDto,
    muri_report: Arc<MuriReport>,
    settings: Value,
    player_config: PlayerConfig,
    muri_config: MuriConfig,
    alpha_syntax: bool,
    auto_muri: bool,
    duration_sec: f64,
    audio_duration_sec: f64,
    playhead_sec: f64,
    is_playing: bool,
    loop_range: Option<(f64, f64)>,
    logs: Vec<LogEntryDto>,
    next_log_id: u64,
    bg_counter: AtomicU64,
    render_shared: Arc<Mutex<WebRenderShared>>,
}

impl WebEditorState {
    fn new() -> Self {
        let doc = MaidataDocument::default();
        let diff = Difficulty::Master;
        let parsed = parse_chart("", ParseOptions::default());
        let stats = compute_stats(&parsed.chart, 1.0);
        let bookmarks = extract_bookmarks("", &parsed.chart);
        let timeline = build_timeline_meta(&parsed.chart);
        let prepared = Arc::new(PreparedChart::new(parsed.chart));
        let empty_atlas = Arc::new(SkinAtlas::from_memory(SkinPreset::Dx, &HashMap::new()));
        let player_config = PlayerConfig::default();

        let render_shared = Arc::new(Mutex::new(WebRenderShared {
            prepared: Arc::clone(&prepared),
            player_config: player_config.clone(),
            muri_report: Some(Arc::new(MuriReport::default())),
            atlas: empty_atlas,
            atlas_rev: 0,
            bg_image: None,
            custom_images: Vec::new(),
            custom_rev: 0,
            is_playing: false,
            playhead_sec: 0.0,
            dirty_frames: AtomicU8::new(2),
        }));

        Self {
            document: doc,
            maidata_name: None,
            bgm_name: None,
            cover_name: None,
            dirty: false,
            active_difficulty: diff,
            chart_text: String::new(),
            prepared,
            syntax_diags: Vec::new(),
            diagnostics: Vec::new(),
            stats,
            bookmarks,
            timeline,
            muri_report: Arc::new(MuriReport::default()),
            settings: default_settings_json(),
            player_config,
            muri_config: MuriConfig::default(),
            alpha_syntax: false,
            auto_muri: true,
            duration_sec: 4.0,
            audio_duration_sec: 0.0,
            playhead_sec: 0.0,
            is_playing: false,
            loop_range: None,
            logs: Vec::new(),
            next_log_id: 1,
            bg_counter: AtomicU64::new(1),
            render_shared,
        }
    }

    fn push_log(&mut self, level: &'static str, tag: &str, message: impl Into<String>) -> LogEntryDto {
        let entry = LogEntryDto {
            id: self.next_log_id,
            level,
            tag: tag.to_owned(),
            message: message.into(),
        };
        self.next_log_id += 1;
        self.logs.push(entry.clone());
        if self.logs.len() > MAX_LOGS {
            let drain = self.logs.len() - MAX_LOGS;
            self.logs.drain(0..drain);
        }
        entry
    }

    fn sync_diagnostics(&mut self) {
        let mut out =
            Vec::with_capacity(self.syntax_diags.len() + self.muri_report.diagnostics.len());
        for d in &self.syntax_diags {
            let line0 = (d.span.line as u32).saturating_sub(1);
            let col0 = (d.span.col as u32).saturating_sub(1);
            let time_sec = cursor_to_time(&self.prepared.chart, d.span.byte_start);
            out.push(DiagnosticDto {
                line: line0,
                col: col0,
                len: 1,
                time_sec,
                severity: match d.severity {
                    DiagnosticSeverity::Error => "error",
                    DiagnosticSeverity::Warning => "warning",
                    DiagnosticSeverity::Info => "info",
                },
                source: "simai",
                message: d.message.clone(),
            });
        }
        for m in &self.muri_report.diagnostics {
            out.push(DiagnosticDto {
                line: (m.span.line as u32).saturating_sub(1),
                col: (m.span.col as u32).saturating_sub(1),
                len: 2,
                time_sec: m.time_sec,
                severity: match m.level {
                    MuriAlertLevel::Muri => "error",
                    MuriAlertLevel::Warning => "warning",
                },
                source: "muri",
                message: m.detail.clone(),
            });
        }
        self.diagnostics = out;
    }

    fn rebuild_chart(&mut self, run_muri: bool) {
        self.rebuild_chart_inner(run_muri, false);
    }

    fn rebuild_chart_auto_alpha(&mut self, run_muri: bool) -> bool {
        self.rebuild_chart_inner(run_muri, true)
    }

    fn rebuild_chart_inner(&mut self, run_muri: bool, auto_enable_alpha: bool) -> bool {
        self.document.slot_mut(self.active_difficulty).chart_text = self.chart_text.clone();
        let mut parsed = parse_chart(
            &self.chart_text,
            ParseOptions {
                enable_alpha: self.alpha_syntax,
                first_offset_sec: self.document.first_offset_sec,
                default_bpm: self.document.whole_bpm.unwrap_or(120.0),
            },
        );
        let mut auto_enabled = false;
        if auto_enable_alpha && !self.alpha_syntax && parsed.detected_alpha {
            self.alpha_syntax = true;
            self.player_config.enable_alpha_effects = true;
            self.settings["enable_alpha_syntax"] = json!(true);
            if let Some(player) = self.settings.get_mut("player").and_then(Value::as_object_mut) {
                player.insert("enable_alpha_effects".to_owned(), json!(true));
            }
            parsed = parse_chart(
                &self.chart_text,
                ParseOptions {
                    enable_alpha: true,
                    first_offset_sec: self.document.first_offset_sec,
                    default_bpm: self.document.whole_bpm.unwrap_or(120.0),
                },
            );
            self.push_log("info", "ALPHA", "检测到 Alpha 语法，已自动开启 Alpha 模式");
            auto_enabled = true;
        }
        self.syntax_diags = parsed.diagnostics;
        self.stats = compute_stats(&parsed.chart, 1.0);
        self.bookmarks = extract_bookmarks(&self.chart_text, &parsed.chart);
        self.timeline = build_timeline_meta(&parsed.chart);
        self.duration_sec = parsed.chart.duration_sec.max(self.audio_duration_sec).max(4.0);

        if run_muri {
            self.muri_report = Arc::new(analyze_muri(&parsed.chart, &self.muri_config));
        } else {
            self.muri_report = Arc::new(MuriReport::default());
        }

        let prepared = Arc::new(PreparedChart::new(parsed.chart));
        self.prepared = Arc::clone(&prepared);
        self.sync_diagnostics();

        let mut cfg = self.player_config.clone();
        cfg.enable_alpha_effects = self.alpha_syntax;
        let mut sh = self.render_shared.lock();
        sh.prepared = prepared;
        sh.player_config = cfg;
        sh.muri_report = Some(Arc::clone(&self.muri_report));
        sh.wake();
        auto_enabled
    }

    fn snapshot(&self) -> ChartSnapshotDto {
        let difficulties = (1usize..=7)
            .map(|slot| {
                let d = Difficulty::from_slot(slot).unwrap_or(Difficulty::Master);
                let s = self.document.slot(d);
                DifficultySummaryDto {
                    slot,
                    label: d.label(),
                    level: s.level.clone(),
                    designer: s.designer.clone(),
                    has_chart: !s.chart_text.trim().is_empty(),
                }
            })
            .collect();
        let active_slot = self.document.slot(self.active_difficulty);
        let metadata = MetadataDto {
            title: self.document.title.clone(),
            artist: self.document.artist.clone(),
            designer: self.document.designer.clone(),
            whole_bpm: self
                .document
                .whole_bpm
                .map(|b| format!("{b}"))
                .unwrap_or_default(),
            first_offset_sec: format!("{}", self.document.first_offset_sec),
            active_level: active_slot.level.clone(),
            active_designer: active_slot.designer.clone(),
        };
        let muri = MuriReportDto {
            summary: MuriSummaryDto {
                muri_count: self.muri_report.summary.muri_count,
                warning_count: self.muri_report.summary.warning_count,
                overlap: self.muri_report.summary.overlap,
                tap_on_slide: self.muri_report.summary.tap_on_slide,
                slide_head_tap: self.muri_report.summary.slide_head_tap,
                slide_too_fast: self.muri_report.summary.slide_too_fast,
                multi_touch: self.muri_report.summary.multi_touch,
            },
            items: self
                .muri_report
                .diagnostics
                .iter()
                .map(|m| MuriItemDto {
                    time_sec: m.time_sec,
                    line: m.span.line as u32,
                    col: m.span.col as u32,
                    level: match m.level {
                        MuriAlertLevel::Muri => "muri",
                        MuriAlertLevel::Warning => "warning",
                    },
                    kind: muri_kind_str(m.kind),
                    detail: m.detail.clone(),
                })
                .collect(),
        };
        ChartSnapshotDto {
            active_difficulty: self.active_difficulty.slot(),
            difficulties,
            metadata,
            stats: self.stats.clone(),
            diagnostics: self.diagnostics.clone(),
            muri,
            bookmarks: self.bookmarks.clone(),
            timeline: self.timeline.clone(),
            duration_sec: self.duration_sec,
            dirty: self.dirty,
        }
    }

    fn reset_media_state(&mut self) {
        self.bgm_name = None;
        self.cover_name = None;
        self.audio_duration_sec = 0.0;
        self.duration_sec = self.prepared.chart.duration_sec.max(4.0);
        let mut sh = self.render_shared.lock();
        sh.bg_image = None;
        sh.custom_images.clear();
        sh.custom_rev += 1;
        sh.wake();
    }

    fn init_payload(&self) -> Value {
        json!({
            "settings": self.settings,
            "chartText": self.chart_text,
            "snapshot": self.snapshot(),
            "waveform": Value::Null,
            "playheadSec": self.playhead_sec,
            "isPlaying": self.is_playing,
            "loopRange": self.loop_range.map(|(a, b)| json!([a, b])),
            "maidataPath": self.maidata_name,
            "bgmPath": self.bgm_name,
            "coverPath": self.cover_name,
            "encoderProbe": {
                "ffmpeg_available": false,
                "linked_available": false,
                "binary_available": false,
                "backend": "web",
                "hwaccels": [],
                "encoders": []
            },
            "exportStatus": { "state": "idle" },
            "logs": self.logs
        })
    }

    fn handle_rpc(&mut self, method: &str, args: &Value) -> Value {
        match method {
            "app.init" => self.init_payload(),
            "chart.update" => {
                self.chart_text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                self.dirty = true;
                self.rebuild_chart(self.auto_muri);
                serde_json::to_value(self.snapshot()).unwrap_or(json!({}))
            }
            "chart.setDifficulty" => {
                let slot = args.get("slot").and_then(Value::as_u64).unwrap_or(5) as usize;
                self.active_difficulty = Difficulty::from_slot(slot).unwrap_or(Difficulty::Master);
                self.chart_text = self.document.slot(self.active_difficulty).chart_text.clone();
                let auto_enabled = self.rebuild_chart_auto_alpha(self.auto_muri);
                json!({
                    "chartText": self.chart_text,
                    "snapshot": self.snapshot(),
                    "settings": if auto_enabled { self.settings.clone() } else { Value::Null }
                })
            }
            "chart.addDifficulty" => {
                let slot = args.get("slot").and_then(Value::as_u64).unwrap_or(5) as usize;
                self.active_difficulty = Difficulty::from_slot(slot).unwrap_or(Difficulty::Master);
                let default_bpm = self.document.whole_bpm.unwrap_or(120.0);
                let s = self.document.slot_mut(self.active_difficulty);
                if s.chart_text.trim().is_empty() {
                    s.chart_text = format!("({default_bpm})\n{{4}}\n,\nE\n");
                }
                self.chart_text = s.chart_text.clone();
                self.dirty = true;
                self.rebuild_chart(self.auto_muri);
                let log = self.push_log("info", "DIFF", format!("新建难度 {}", self.active_difficulty.label()));
                json!({
                    "chartText": self.chart_text,
                    "snapshot": self.snapshot(),
                    "log": log
                })
            }
            "chart.deleteDifficulty" => {
                let slot = args.get("slot").and_then(Value::as_u64).unwrap_or(5) as usize;
                let d = Difficulty::from_slot(slot).unwrap_or(self.active_difficulty);
                self.document.slot_mut(d).chart_text.clear();
                self.document.slot_mut(d).level.clear();
                if d == self.active_difficulty {
                    self.chart_text.clear();
                }
                self.dirty = true;
                self.rebuild_chart(self.auto_muri);
                let log = self.push_log("info", "DIFF", format!("已清空难度 {}", d.label()));
                json!({
                    "chartText": self.chart_text,
                    "snapshot": self.snapshot(),
                    "log": log
                })
            }
            "chart.transform" => {
                let op = args.get("op").and_then(Value::as_str).unwrap_or("");
                let apply_op = |src: &str| -> String {
                    match op {
                        "mirror" => {
                            let axis = match args.get("axis").and_then(Value::as_str).unwrap_or("h")
                            {
                                "v" => MirrorAxis::Vertical,
                                "both" => MirrorAxis::Rotate180,
                                _ => MirrorAxis::Horizontal,
                            };
                            mirror_chart_text(src, axis)
                        }
                        "rotate" => {
                            let steps =
                                args.get("steps").and_then(Value::as_i64).unwrap_or(1) as i32;
                            rotate_chart_text(src, steps)
                        }
                        "resetLane1" => reset_to_lane_one(src),
                        "format" => normalize_chart_text(src),
                        "fullwidth" => normalize_fullwidth(src),
                        "autoDuration" => auto_complete_durations(src),
                        "stripAlpha" => strip_alpha_syntax(src),
                        _ => src.to_owned(),
                    }
                };
                if let Some(sel) = args.get("selectionText").and_then(Value::as_str) {
                    return json!({ "transformedSelection": apply_op(sel) });
                }
                self.chart_text = apply_op(&self.chart_text);
                self.dirty = true;
                self.rebuild_chart(self.auto_muri);
                let log = self.push_log("info", "EDIT", format!("已执行变换: {op}"));
                json!({
                    "chartText": self.chart_text,
                    "snapshot": self.snapshot(),
                    "log": log
                })
            }
            "chart.appendSnippet" => {
                let snippet = args.get("snippet").and_then(Value::as_str).unwrap_or("");
                if !self.chart_text.ends_with('\n') && !self.chart_text.is_empty() {
                    self.chart_text.push('\n');
                }
                self.chart_text.push_str(snippet);
                self.dirty = true;
                self.rebuild_chart(self.auto_muri);
                json!({
                    "chartText": self.chart_text,
                    "snapshot": self.snapshot()
                })
            }
            "chart.selectionBeats" => {
                let text = args.get("text").and_then(Value::as_str).unwrap_or("");
                let (commas, beats) = selection_beat_summary(text, 4.0);
                json!({ "commas": commas, "beats": beats })
            }
            "chart.timeToCursor" => {
                let sec = args.get("sec").and_then(Value::as_f64).unwrap_or(0.0);
                if let Some((_, line)) = time_to_cursor(&self.prepared.chart, sec) {
                    json!({ "line": line.saturating_sub(1), "col": 0 })
                } else {
                    json!({ "line": 0, "col": 0 })
                }
            }
            "meta.update" => {
                if let Some(v) = args.get("title").and_then(Value::as_str) {
                    self.document.title = v.to_owned();
                }
                if let Some(v) = args.get("artist").and_then(Value::as_str) {
                    self.document.artist = v.to_owned();
                }
                if let Some(v) = args.get("designer").and_then(Value::as_str) {
                    self.document.designer = v.to_owned();
                }
                if let Some(v) = args.get("wholeBpm").and_then(Value::as_str) {
                    self.document.whole_bpm = v.trim().parse::<f64>().ok();
                }
                if let Some(v) = args.get("firstOffsetSec").and_then(Value::as_str)
                    && let Ok(off) = v.trim().parse::<f64>()
                {
                    self.document.first_offset_sec = off;
                }
                if let Some(v) = args.get("activeLevel").and_then(Value::as_str) {
                    self.document.slot_mut(self.active_difficulty).level = v.to_owned();
                }
                if let Some(v) = args.get("activeDesigner").and_then(Value::as_str) {
                    self.document.slot_mut(self.active_difficulty).designer = v.to_owned();
                }
                self.dirty = true;
                self.rebuild_chart(self.auto_muri);
                serde_json::to_value(self.snapshot()).unwrap_or(json!({}))
            }
            "cursor.update" => {
                let line0 = args.get("line").and_then(Value::as_u64).unwrap_or(0) as u32;
                let col0 = args.get("col").and_then(Value::as_u64).unwrap_or(0) as u32;
                let byte_off = line_col_to_byte(&self.chart_text, line0, col0);
                let time_sec = cursor_to_time(&self.prepared.chart, byte_off);
                json!({ "line": line0 + 1, "col": col0 + 1, "timeSec": time_sec })
            }
            "muri.run" => {
                self.rebuild_chart(true);
                let log = self.push_log(
                    "info",
                    "MURI",
                    format!(
                        "无理检测完成：{} 无理 / {} 警告",
                        self.muri_report.summary.muri_count,
                        self.muri_report.summary.warning_count
                    ),
                );
                json!({
                    "snapshot": self.snapshot(),
                    "log": log
                })
            }
            "settings.patch" => {
                let next = args.get("settings").cloned().unwrap_or_else(|| self.settings.clone());
                let prev_alpha = self.alpha_syntax;
                let prev_auto_muri = self.auto_muri;
                let prev_muri_config = self.muri_config.clone();
                self.alpha_syntax = next
                    .get("enable_alpha_syntax")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.auto_muri = next
                    .get("auto_muri_analysis")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                if let Some(pv) = next.get("player")
                    && let Ok(pc) = serde_json::from_value::<PlayerConfig>(pv.clone())
                {
                    self.player_config = pc;
                }
                if let Some(mv) = next.get("muri")
                    && let Ok(mc) = serde_json::from_value::<MuriConfig>(mv.clone())
                {
                    self.muri_config = mc;
                }
                self.settings = next;
                let need_rebuild = prev_alpha != self.alpha_syntax
                    || prev_auto_muri != self.auto_muri
                    || prev_muri_config != self.muri_config;
                if need_rebuild {
                    self.rebuild_chart(self.auto_muri);
                    json!({ "settings": self.settings, "snapshot": self.snapshot() })
                } else {
                    let mut cfg = self.player_config.clone();
                    cfg.enable_alpha_effects = self.alpha_syntax;
                    let mut sh = self.render_shared.lock();
                    sh.player_config = cfg;
                    sh.wake();
                    json!({ "settings": self.settings, "snapshot": Value::Null })
                }
            }
            "playback.toggle" => {
                self.is_playing = !self.is_playing;
                if self.is_playing && self.playhead_sec >= self.duration_sec - 0.02 {
                    self.playhead_sec = 0.0;
                }
                let mut sh = self.render_shared.lock();
                sh.is_playing = self.is_playing;
                sh.playhead_sec = self.playhead_sec;
                sh.wake();
                json!({ "isPlaying": self.is_playing, "playheadSec": self.playhead_sec })
            }
            "playback.stop" => {
                self.is_playing = false;
                self.playhead_sec = 0.0;
                let mut sh = self.render_shared.lock();
                sh.is_playing = false;
                sh.playhead_sec = 0.0;
                sh.wake();
                json!({ "isPlaying": false, "playheadSec": 0.0 })
            }
            "playback.seek" => {
                let sec = args.get("sec").and_then(Value::as_f64).unwrap_or(0.0);
                self.playhead_sec = sec.clamp(0.0, self.duration_sec);
                let mut sh = self.render_shared.lock();
                sh.playhead_sec = self.playhead_sec;
                sh.wake();
                json!({ "playheadSec": self.playhead_sec })
            }
            "playback.stepBeat" => {
                let delta = args.get("deltaBeats").and_then(Value::as_f64).unwrap_or(1.0);
                let bpm = self.document.whole_bpm.unwrap_or(120.0).clamp(20.0, 999.0);
                let step = (60.0 / bpm) * delta;
                self.playhead_sec = (self.playhead_sec + step).clamp(0.0, self.duration_sec);
                let mut sh = self.render_shared.lock();
                sh.playhead_sec = self.playhead_sec;
                sh.wake();
                json!({ "playheadSec": self.playhead_sec })
            }
            "playback.setLoop" => {
                self.loop_range = args.get("range").and_then(|v| {
                    let arr = v.as_array()?;
                    Some((arr.first()?.as_f64()?, arr.get(1)?.as_f64()?))
                });
                json!({ "ok": true })
            }
            "file.new" => {
                self.document = MaidataDocument::default();
                self.active_difficulty = Difficulty::Master;
                self.chart_text.clear();
                self.maidata_name = None;
                self.dirty = false;
                self.is_playing = false;
                self.playhead_sec = 0.0;
                self.loop_range = None;
                self.reset_media_state();
                {
                    let mut sh = self.render_shared.lock();
                    sh.is_playing = false;
                    sh.playhead_sec = 0.0;
                    sh.wake();
                }
                self.rebuild_chart(self.auto_muri);
                self.init_payload()
            }
            "web.loadMaidata" => {
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("maidata.txt");
                let text = args.get("text").and_then(Value::as_str).unwrap_or("");
                let reset_media = args
                    .get("resetMedia")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.document = MaidataDocument::parse(text);
                self.active_difficulty = self.document.first_non_empty_difficulty();
                self.chart_text = self.document.slot(self.active_difficulty).chart_text.clone();
                self.maidata_name = Some(name.to_owned());
                self.dirty = false;
                self.is_playing = false;
                self.playhead_sec = 0.0;
                self.loop_range = None;
                if reset_media {
                    self.reset_media_state();
                }
                {
                    let mut sh = self.render_shared.lock();
                    sh.is_playing = false;
                    sh.playhead_sec = 0.0;
                    sh.wake();
                }
                self.rebuild_chart_auto_alpha(self.auto_muri);
                self.push_log("info", "FILE", format!("已加载谱面 {name}"));
                self.init_payload()
            }
            "web.setMediaMeta" => {
                if args.get("clearBgm").and_then(Value::as_bool).unwrap_or(false) {
                    self.bgm_name = None;
                    self.audio_duration_sec = 0.0;
                }
                if let Some(name) = args.get("bgmName").and_then(Value::as_str) {
                    self.bgm_name = Some(name.to_owned());
                }
                if let Some(dur) = args.get("audioDurationSec").and_then(Value::as_f64)
                    && dur > 0.1
                {
                    self.audio_duration_sec = dur;
                }
                if args
                    .get("clearCover")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    self.cover_name = None;
                    let mut sh = self.render_shared.lock();
                    sh.bg_image = None;
                    sh.wake();
                }
                if let Some(name) = args.get("coverName").and_then(Value::as_str) {
                    self.cover_name = Some(name.to_owned());
                }
                self.duration_sec = self
                    .prepared
                    .chart
                    .duration_sec
                    .max(self.audio_duration_sec)
                    .max(4.0);
                json!({ "durationSec": self.duration_sec })
            }
            "web.markSaved" => {
                self.dirty = false;
                let log = self.push_log("info", "SAVE", "已导出 maidata.txt");
                json!({ "dirty": false, "log": log })
            }
            "library.scan" => {
                json!({ "dir": Value::Null, "items": [] })
            }
            _ => json!({ "ok": false, "error": format!("Web 端暂不支持此本地命令: {method}") }),
        }
    }

    fn sfx_events_json(&self) -> String {
        let events: Vec<(f64, &'static str, f32)> = build_sfx_events(&self.prepared.chart)
            .into_iter()
            .map(|ev| (ev.time_sec, ev.kind.web_key(), ev.gain))
            .collect();
        serde_json::to_string(&events).unwrap_or_else(|_| "[]".to_owned())
    }
}

static GLOBAL_STATE: OnceLock<Mutex<WebEditorState>> = OnceLock::new();

fn global_state() -> &'static Mutex<WebEditorState> {
    GLOBAL_STATE.get_or_init(|| Mutex::new(WebEditorState::new()))
}

#[cfg(target_arch = "wasm32")]
fn build_web_ui_sets() -> Vec<UiRegistry> {
    let base = nsh_base::registry_of([
        nsh_base::parts::core as nsh_base::parts::Part,
        nsh_base::parts::menu,
        nsh_base::parts::editor,
        nsh_base::parts::resizable,
    ]);
    let mut app = UiRegistry::ui_set("mapperdx");
    app.setup(simai_hl::register_simai_language);
    vec![base, app]
}

/// `nsh.js` 在 WASM 模块实例化后自动调用，注册 `nsh/base` 分片、Simai 高亮器与 `mapperdx/player` WebGPU 渲染器。
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn nsh_app_init() {
    nsh_platform_web::set_ui_sets(build_web_ui_sets());
}

// ---------------------------------------------------------------------------
// 暴露给 examples/web-editor/host.js 的 wasm-bindgen 桥接接口
// ---------------------------------------------------------------------------

#[wasm_bindgen]
#[derive(Default)]
pub struct WebAssetBundle {
    files: HashMap<String, Vec<u8>>,
}

#[wasm_bindgen]
impl WebAssetBundle {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, rel_path: String, bytes: &[u8]) {
        self.files.insert(rel_path, bytes.to_vec());
    }
}

#[wasm_bindgen]
pub fn web_editor_app_js() -> String {
    BUNDLED_APP_JS.to_owned()
}

#[wasm_bindgen]
pub fn web_editor_required_assets(skin: &str) -> Vec<String> {
    let preset = if skin.eq_ignore_ascii_case("sd") {
        SkinPreset::Sd
    } else {
        SkinPreset::Dx
    };
    SkinAtlas::required_asset_paths(preset)
}

#[wasm_bindgen]
pub fn web_editor_required_sfx() -> Vec<String> {
    [
        "SFX/answer.wav",
        "SFX/tap_perfect.wav",
        "SFX/tap_ex.wav",
        "SFX/break.wav",
        "SFX/slide.wav",
        "SFX/break_slide.wav",
        "SFX/touch.wav",
        "SFX/touch_hanabi.wav",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

#[wasm_bindgen]
pub fn web_editor_register_font(bytes: &[u8]) {
    register_hud_font_bytes(bytes.to_vec());
}

#[wasm_bindgen]
pub fn web_editor_set_skin(skin: &str, bundle: &WebAssetBundle) {
    let preset = if skin.eq_ignore_ascii_case("sd") {
        SkinPreset::Sd
    } else {
        SkinPreset::Dx
    };
    let atlas = Arc::new(SkinAtlas::from_memory(preset, &bundle.files));
    let st = global_state().lock();
    let mut sh = st.render_shared.lock();
    sh.atlas = atlas;
    sh.atlas_rev += 1;
    sh.wake();
}

#[wasm_bindgen]
pub fn web_editor_set_cover(bytes: &[u8]) -> Result<(), JsValue> {
    let bg = Arc::new(decode_rgba_image(bytes).map_err(|e| JsValue::from_str(&e))?);
    let st = global_state().lock();
    let id = st.bg_counter.fetch_add(1, Ordering::Relaxed);
    let mut sh = st.render_shared.lock();
    sh.bg_image = Some((id, bg));
    sh.wake();
    Ok(())
}

#[wasm_bindgen]
pub fn web_editor_register_custom_image(rel_path: &str, bytes: &[u8]) {
    let st = global_state().lock();
    let mut sh = st.render_shared.lock();
    sh.custom_images
        .push((rel_path.to_owned(), bytes.to_vec()));
    sh.custom_rev += 1;
    sh.wake();
}

#[wasm_bindgen]
pub fn web_editor_clear_custom_images() {
    let st = global_state().lock();
    let mut sh = st.render_shared.lock();
    sh.custom_images.clear();
    sh.custom_rev += 1;
    sh.wake();
}

#[wasm_bindgen]
pub fn web_editor_set_clock(sec: f64, playing: bool) {
    let mut st = global_state().lock();
    st.playhead_sec = sec.clamp(0.0, st.duration_sec);
    st.is_playing = playing;
    let mut sh = st.render_shared.lock();
    sh.playhead_sec = st.playhead_sec;
    sh.is_playing = playing;
    sh.wake();
}

#[wasm_bindgen]
pub fn web_editor_rpc(method: &str, args_json: &str) -> String {
    let args: Value = serde_json::from_str(args_json).unwrap_or(json!({}));
    let resp = global_state().lock().handle_rpc(method, &args);
    serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_owned())
}

#[wasm_bindgen]
pub fn web_editor_sfx_events() -> String {
    global_state().lock().sfx_events_json()
}

#[wasm_bindgen]
pub fn web_editor_serialize_maidata() -> String {
    let mut st = global_state().lock();
    let active = st.active_difficulty;
    let text = st.chart_text.clone();
    st.document.slot_mut(active).chart_text = text;
    st.document.serialize()
}

#[wasm_bindgen]
pub fn web_editor_export_plain_text() -> String {
    let st = global_state().lock();
    strip_alpha_syntax(&st.chart_text)
}

#[wasm_bindgen]
pub struct WebVideoExporter {
    gpu: Option<WebVideoGpu>,
    cpu: Option<CpuChartRenderer>,
    prepared: Arc<PreparedChart>,
    cfg: PlayerConfig,
    muri: Option<Arc<MuriReport>>,
    width: u32,
    height: u32,
    rgba_buf: Vec<u8>,
}

struct WebVideoGpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_config: wgpu::SurfaceConfiguration,
    renderer: WgpuChartRenderer,
}

#[wasm_bindgen]
impl WebVideoExporter {
    #[cfg(target_arch = "wasm32")]
    pub async fn create_gpu(
        canvas: HtmlCanvasElement,
        width: u32,
        height: u32,
    ) -> Result<WebVideoExporter, JsValue> {
        let w = (width.clamp(256, 3840) / 2) * 2;
        let h = (height.clamp(256, 3840) / 2) * 2;
        canvas.set_width(w);
        canvas.set_height(h);

        let (surface, device, queue, surface_config) = init_web_canvas_wgpu(canvas, w, h).await?;
        let format = surface_config.format;

        let (prepared, cfg, muri, atlas, bg_img, custom_imgs) = {
            let st = global_state().lock();
            let sh = st.render_shared.lock();
            (
                Arc::clone(&sh.prepared),
                sh.player_config.clone(),
                if sh.player_config.show_muri_overlay {
                    sh.muri_report.clone()
                } else {
                    None
                },
                Arc::clone(&sh.atlas),
                sh.bg_image.as_ref().map(|(_, b)| Arc::clone(b)),
                sh.custom_images.clone(),
            )
        };

        let mut renderer = WgpuChartRenderer::new(&device, &queue, format, atlas);
        if let Some(bg) = bg_img.as_deref() {
            renderer.set_background(&device, &queue, Some(bg));
        }
        for (rel, bytes) in &custom_imgs {
            renderer.register_custom_image_bytes(&device, &queue, rel, bytes);
        }

        Ok(Self {
            gpu: Some(WebVideoGpu {
                surface,
                device,
                queue,
                surface_config,
                renderer,
            }),
            cpu: None,
            prepared,
            cfg,
            muri,
            width: w,
            height: h,
            rgba_buf: Vec::new(),
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn create_gpu(
        _canvas: HtmlCanvasElement,
        _width: u32,
        _height: u32,
    ) -> Result<WebVideoExporter, JsValue> {
        Err(JsValue::from_str("WebVideoExporter GPU 模式仅运行在 wasm32 浏览器环境"))
    }

    pub fn create_cpu(width: u32, height: u32) -> WebVideoExporter {
        let w = (width.clamp(256, 3840) / 2) * 2;
        let h = (height.clamp(256, 3840) / 2) * 2;
        let (prepared, cfg, muri, atlas) = {
            let st = global_state().lock();
            let sh = st.render_shared.lock();
            (
                Arc::clone(&sh.prepared),
                sh.player_config.clone(),
                if sh.player_config.show_muri_overlay {
                    sh.muri_report.clone()
                } else {
                    None
                },
                Arc::clone(&sh.atlas),
            )
        };
        Self {
            gpu: None,
            cpu: Some(CpuChartRenderer::new(atlas)),
            prepared,
            cfg,
            muri,
            width: w,
            height: h,
            rgba_buf: Vec::with_capacity((w * h * 4) as usize),
        }
    }

    pub fn is_gpu(&self) -> bool {
        self.gpu.is_some()
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn set_background_rgba(&mut self, width: u32, height: u32, rgba: &[u8]) {
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if expected == 0 || rgba.len() < expected {
            return;
        }
        if let Some(gpu) = self.gpu.as_mut() {
            let img = BackgroundImage {
                width,
                height,
                rgba: rgba[..expected].to_vec(),
            };
            gpu.renderer
                .set_background(&gpu.device, &gpu.queue, Some(&img));
        }
    }

    pub fn render_frame(&mut self, time_sec: f64) -> Result<(), JsValue> {
        let Some(gpu) = self.gpu.as_mut() else {
            return Err(JsValue::from_str("当前导出器为 CPU 模式，请调用 render_frame_rgba"));
        };
        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                gpu.surface.configure(&gpu.device, &gpu.surface_config);
                f
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                gpu.surface.configure(&gpu.device, &gpu.surface_config);
                match gpu.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(f)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
                    _ => return Err(JsValue::from_str("重建导出 Canvas Surface 失败")),
                }
            }
            _ => return Err(JsValue::from_str("无法获取导出 Canvas 纹理帧")),
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mapperdx-web-export-encoder"),
            });
        let scene = evaluate_scene(
            &self.prepared,
            time_sec,
            &self.cfg,
            self.muri.as_deref(),
            None,
        );
        gpu.renderer.render(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &view,
            gpu.surface_config.width,
            gpu.surface_config.height,
            &scene,
        );
        gpu.queue.submit(Some(encoder.finish()));
        gpu.queue.present(frame);
        Ok(())
    }

    pub fn render_frame_rgba(&mut self, time_sec: f64) -> Vec<u8> {
        let scene = evaluate_scene(
            &self.prepared,
            time_sec,
            &self.cfg,
            self.muri.as_deref(),
            None,
        );
        if let Some(cpu) = self.cpu.as_ref() {
            cpu.render_to_rgba(self.width, self.height, &scene, &mut self.rgba_buf);
            return self.rgba_buf.clone();
        }
        Vec::new()
    }
}

#[wasm_bindgen]
pub fn web_editor_render_cover_png(width: u32, height: u32, time_sec: f64) -> Result<Vec<u8>, JsValue> {
    let (prepared, cfg, atlas) = {
        let st = global_state().lock();
        let sh = st.render_shared.lock();
        (
            Arc::clone(&sh.prepared),
            sh.player_config.clone(),
            Arc::clone(&sh.atlas),
        )
    };
    let w = width.clamp(256, 1920);
    let h = height.clamp(256, 1920);
    let scene = evaluate_scene(&prepared, time_sec, &cfg, None, None);
    let cpu = CpuChartRenderer::new(atlas);
    let mut rgba = Vec::new();
    cpu.render_to_rgba(w, h, &scene, &mut rgba);

    let mut out = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut out);
    let img = image::RgbaImage::from_raw(w, h, rgba)
        .ok_or_else(|| JsValue::from_str("生成图像缓冲失败"))?;
    img.write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| JsValue::from_str(&format!("编码 PNG 失败: {e}")))?;
    Ok(out)
}

/// 零依赖纯 Rust Store-mode ZIP 打包（用于浏览器端打包 maidata.txt + 音频 + 封面下载）。
#[wasm_bindgen]
pub fn web_editor_make_zip(names: Vec<String>, payload_sizes: Vec<u32>, concatenated: &[u8]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    let mut zip = Vec::with_capacity(concatenated.len() + names.len() * 128 + 64);
    let mut central = Vec::new();
    let mut offset = 0usize;
    let mut count = 0u16;

    for (name, size) in names.iter().zip(payload_sizes.iter()) {
        let len = *size as usize;
        if offset + len > concatenated.len() {
            break;
        }
        let data = &concatenated[offset..offset + len];
        offset += len;

        let local_off = zip.len() as u32;
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let sz = data.len() as u32;

        // Local file header
        zip.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        zip.extend_from_slice(&20u16.to_le_bytes()); // version needed
        zip.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        zip.extend_from_slice(&0u16.to_le_bytes()); // method: store
        zip.extend_from_slice(&0u16.to_le_bytes()); // mod time
        zip.extend_from_slice(&0u16.to_le_bytes()); // mod date
        zip.extend_from_slice(&crc.to_le_bytes());
        zip.extend_from_slice(&sz.to_le_bytes());
        zip.extend_from_slice(&sz.to_le_bytes());
        zip.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes()); // extra len
        zip.extend_from_slice(name_bytes);
        zip.extend_from_slice(data);

        // Central directory header
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&sz.to_le_bytes());
        central.extend_from_slice(&sz.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_off.to_le_bytes());
        central.extend_from_slice(name_bytes);
        count = count.saturating_add(1);
    }

    let cd_off = zip.len() as u32;
    let cd_size = central.len() as u32;
    zip.extend_from_slice(&central);

    // End of central directory
    zip.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&count.to_le_bytes());
    zip.extend_from_slice(&count.to_le_bytes());
    zip.extend_from_slice(&cd_size.to_le_bytes());
    zip.extend_from_slice(&cd_off.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip
}
