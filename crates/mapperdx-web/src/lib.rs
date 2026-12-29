//! `mapperdx-web`：`mapperdx-player` 的精简 WASM 网页绑定（支持 WebGPU 与 WebGL2 `<canvas>` 实时渲染）。

use std::collections::HashMap;
use std::sync::Arc;

use mapperdx_player::{
    CenterDisplayMode, PlayerConfig, PreparedChart, SkinAtlas, SkinPreset, WgpuChartRenderer,
    decode_rgba_image, evaluate_scene, register_hud_font_bytes,
};
use mapperdx_simai::{
    Difficulty, MaidataDocument, NoteKind, ParseOptions, compute_stats, parse_chart,
};
use serde::Serialize;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

fn parse_skin_preset(name: &str) -> SkinPreset {
    if name.eq_ignore_ascii_case("sd") {
        SkinPreset::Sd
    } else {
        SkinPreset::Dx
    }
}

fn parse_center_mode(name: &str) -> CenterDisplayMode {
    match name.to_ascii_lowercase().as_str() {
        "combo" => CenterDisplayMode::Combo,
        "achievement" | "acc" => CenterDisplayMode::Achievement,
        "dx" | "dxscore" => CenterDisplayMode::DxScore,
        _ => CenterDisplayMode::Off,
    }
}

/// 返回指定皮肤预设（`"dx"` / `"sd"`）所需 `assets/` 相对路径清单，供前端按需 `fetch`。
#[wasm_bindgen]
pub fn required_assets(skin: &str) -> Vec<String> {
    SkinAtlas::required_asset_paths(parse_skin_preset(skin))
}

/// 返回内置街机打击音效（`assets/SFX/`）清单，供网页端自动预加载。
#[wasm_bindgen]
pub fn required_sfx_assets() -> Vec<String> {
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

/// 注册从网页 `fetch` 得到的 HUD / 字幕字体字节（如 `assets/fonts/XiaolaiMono-Regular.subset.ttf`）。
#[wasm_bindgen]
pub fn register_hud_font(bytes: &[u8]) {
    register_hud_font_bytes(bytes.to_vec());
}

/// 前端打包皮肤与特效 PNG 字节的轻量容器（键为相对 `assets/` 的路径，如 `"skin/dx/tap.png"`）。
#[wasm_bindgen]
#[derive(Default)]
pub struct AssetBundle {
    files: HashMap<String, Vec<u8>>,
}

#[wasm_bindgen]
impl AssetBundle {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// 写入一条编码后的 PNG 字节记录。
    pub fn add(&mut self, rel_path: String, bytes: &[u8]) {
        self.files.insert(rel_path, bytes.to_vec());
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

#[derive(Serialize)]
struct WebDifficultyInfo {
    slot: u8,
    label: &'static str,
    level: String,
    #[serde(rename = "hasChart")]
    has_chart: bool,
}

#[derive(Serialize)]
struct WebChartInfo {
    title: String,
    artist: String,
    #[serde(rename = "activeDifficulty")]
    active_difficulty: u8,
    #[serde(rename = "durationSec")]
    duration_sec: f64,
    #[serde(rename = "totalNotes")]
    total_notes: u32,
    difficulties: Vec<WebDifficultyInfo>,
}

/// 绑定到浏览器 `<canvas>` 的实时 GPU 谱面播放器。
#[wasm_bindgen]
pub struct WebChartPlayer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_config: wgpu::SurfaceConfiguration,
    renderer: WgpuChartRenderer,
    doc: MaidataDocument,
    active_diff: u8,
    alpha_syntax: bool,
    prepared: Arc<PreparedChart>,
    config: PlayerConfig,
    duration_sec: f64,
    total_notes: u32,
}

impl WebChartPlayer {
    fn rebuild_chart(&mut self) {
        let diff = Difficulty::from_slot(self.active_diff as usize).unwrap_or(Difficulty::Master);
        let raw = &self.doc.slot(diff).chart_text;
        let opts = ParseOptions {
            first_offset_sec: self.doc.first_offset_sec,
            default_bpm: self.doc.whole_bpm.unwrap_or(120.0),
            enable_alpha: self.alpha_syntax,
        };
        let parsed = parse_chart(raw, opts);
        let stats = compute_stats(&parsed.chart, 2.0);
        self.duration_sec = stats.duration_sec.max(4.0);
        self.total_notes = stats.total_notes;
        self.prepared = Arc::new(PreparedChart::new(parsed.chart));
    }

    fn chart_info(&self) -> WebChartInfo {
        let difficulties = (1u8..=7)
            .map(|slot| {
                let d = Difficulty::from_slot(slot as usize).unwrap_or(Difficulty::Master);
                let s = self.doc.slot(d);
                WebDifficultyInfo {
                    slot,
                    label: d.label(),
                    level: s.level.clone(),
                    has_chart: !s.chart_text.trim().is_empty(),
                }
            })
            .collect();
        WebChartInfo {
            title: self.doc.title.clone(),
            artist: self.doc.artist.clone(),
            active_difficulty: self.active_diff,
            duration_sec: self.duration_sec,
            total_notes: self.total_notes,
            difficulties,
        }
    }
}

#[wasm_bindgen]
impl WebChartPlayer {
    /// 异步初始化 WebGPU / WebGL2 上下文并挂载到指定 `<canvas>`。
    #[cfg(target_arch = "wasm32")]
    pub async fn create(
        canvas: HtmlCanvasElement,
        skin: &str,
        assets: &AssetBundle,
    ) -> Result<WebChartPlayer, JsValue> {
        let width = canvas.width().max(16);
        let height = canvas.height().max(16);
        let preset = parse_skin_preset(skin);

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
                label: Some("mapperdx-web-device"),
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
            width,
            height,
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

        let atlas = Arc::new(SkinAtlas::from_memory(preset, &assets.files));
        let renderer = WgpuChartRenderer::new(&device, &queue, format, atlas);

        let config = PlayerConfig {
            skin_preset: preset,
            ..Default::default()
        };
        let doc = MaidataDocument::default();
        let empty = parse_chart("", ParseOptions::default());
        let mut player = Self {
            surface,
            device,
            queue,
            surface_config,
            renderer,
            doc,
            active_diff: 5,
            alpha_syntax: false,
            prepared: Arc::new(PreparedChart::new(empty.chart)),
            config,
            duration_sec: 4.0,
            total_notes: 0,
        };
        player.rebuild_chart();
        Ok(player)
    }

    /// 非 WASM 目标上的编译占位实现，确保工作区全目标 `check` / `clippy` 正常通过。
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn create(
        _canvas: HtmlCanvasElement,
        _skin: &str,
        _assets: &AssetBundle,
    ) -> Result<WebChartPlayer, JsValue> {
        Err(JsValue::from_str(
            "WebChartPlayer 仅可在 wasm32-unknown-unknown 浏览器环境中实例化",
        ))
    }

    /// 解析 `maidata.txt` 全文并自动选中首个非空难度槽位，返回 JSON 元数据快照。
    pub fn load_maidata(&mut self, text: &str) -> String {
        self.doc = MaidataDocument::parse(text);
        self.active_diff = self.doc.first_non_empty_difficulty().slot() as u8;
        self.rebuild_chart();
        serde_json::to_string(&self.chart_info()).unwrap_or_else(|_| "{}".to_owned())
    }

    /// 切换激活难度槽位（1..=7），返回最新 JSON 元数据快照。
    pub fn select_difficulty(&mut self, slot: u8) -> String {
        self.active_diff = slot.clamp(1, 7);
        self.rebuild_chart();
        serde_json::to_string(&self.chart_info()).unwrap_or_else(|_| "{}".to_owned())
    }

    /// 加载内存中的曲目封面图（PNG / JPEG）。
    pub fn set_background_bytes(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        let bg = decode_rgba_image(bytes).map_err(|e| JsValue::from_str(&e))?;
        self.renderer
            .set_background(&self.device, &self.queue, Some(&bg));
        Ok(())
    }

    /// 清除封面背景图。
    pub fn clear_background(&mut self) {
        self.renderer
            .set_background(&self.device, &self.queue, None);
    }

    /// 注册谱面目录内的自定义 Alpha 图片贴图（供 `<IMG*...>` 使用）。
    pub fn register_custom_image(&mut self, rel_path: &str, bytes: &[u8]) -> bool {
        self.renderer
            .register_custom_image_bytes(&self.device, &self.queue, rel_path, bytes)
    }

    /// 清除已注册的自定义 Alpha 图片贴图。
    pub fn clear_custom_images(&mut self) {
        self.renderer.clear_custom_images();
    }

    /// 导出当前激活难度的打击音效时间表 JSON：`[[timeSec, kind, gain], ...]`。
    pub fn sfx_events_json(&self) -> String {
        let mut events: Vec<(f64, &'static str, f32)> = Vec::new();
        for note in &self.prepared.chart.notes {
            if note.is_mine || note.is_fake {
                continue;
            }
            match note.kind {
                NoteKind::Tap => {
                    events.push((note.time_sec, "answer", 0.72));
                    let kind = if note.is_break {
                        "break"
                    } else if note.is_ex {
                        "ex"
                    } else {
                        "tap"
                    };
                    events.push((note.time_sec, kind, 0.85));
                }
                NoteKind::Hold => {
                    events.push((note.time_sec, "answer", 0.72));
                    let kind = if note.is_break {
                        "break"
                    } else if note.is_ex {
                        "ex"
                    } else {
                        "tap"
                    };
                    events.push((note.time_sec, kind, 0.82));
                    if note.hold_sec > 0.05 {
                        events.push((note.time_sec + note.hold_sec, "answer", 0.52));
                    }
                }
                NoteKind::Touch | NoteKind::TouchHold => {
                    events.push((note.time_sec, "touch", 0.82));
                    if note.is_hanabi {
                        events.push((note.time_sec, "hanabi", 0.80));
                    }
                }
                NoteKind::Slide => {
                    if !note.is_slide_no_head {
                        events.push((note.time_sec, "answer", 0.72));
                        let head = if note.is_break {
                            "break"
                        } else if note.is_ex {
                            "ex"
                        } else {
                            "tap"
                        };
                        events.push((note.time_sec, head, 0.82));
                    }
                    for track in &note.slides {
                        let slide_start = note.time_sec + track.wait_sec;
                        let skind = if track.is_break {
                            "break_slide"
                        } else {
                            "slide"
                        };
                        events.push((slide_start, skind, 0.76));
                    }
                }
                NoteKind::NoiseZone => {}
            }
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        serde_json::to_string(&events).unwrap_or_else(|_| "[]".to_owned())
    }

    /// 运行时热切换皮肤（`"dx"` / `"sd"`）。
    pub fn set_skin(&mut self, skin: &str, assets: &AssetBundle) {
        let preset = parse_skin_preset(skin);
        self.config.skin_preset = preset;
        let atlas = Arc::new(SkinAtlas::from_memory(preset, &assets.files));
        self.renderer.set_atlas(&self.device, &self.queue, atlas);
    }

    pub fn set_note_speed(&mut self, speed: f64) {
        let v = speed.clamp(1.0, 12.0);
        self.config.note_speed = v;
        self.config.touch_speed = v;
    }

    pub fn set_center_display(&mut self, mode: &str) {
        self.config.center_display = parse_center_mode(mode);
    }

    pub fn set_touch_grid(&mut self, show: bool) {
        self.config.show_touch_grid = show;
    }

    pub fn set_alpha_syntax(&mut self, enabled: bool) -> String {
        self.alpha_syntax = enabled;
        self.config.enable_alpha_effects = enabled;
        self.rebuild_chart();
        serde_json::to_string(&self.chart_info()).unwrap_or_else(|_| "{}".to_owned())
    }

    /// 调整 `<canvas>` 像素尺寸。
    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(16);
        let h = height.max(16);
        if self.surface_config.width == w && self.surface_config.height == h {
            return;
        }
        self.surface_config.width = w;
        self.surface_config.height = h;
        self.surface.configure(&self.device, &self.surface_config);
    }

    /// 渲染指定时刻 `time_sec` 的一帧到 `<canvas>`。
    pub fn render(&mut self, time_sec: f64) -> Result<(), JsValue> {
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
                return Err(JsValue::from_str("获取渲染帧校验失败"));
            }
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mapperdx-web-encoder"),
            });
        let scene = evaluate_scene(&self.prepared, time_sec, &self.config, None, None);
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

    pub fn duration_sec(&self) -> f64 {
        self.duration_sec
    }

    pub fn info_json(&self) -> String {
        serde_json::to_string(&self.chart_info()).unwrap_or_else(|_| "{}".to_owned())
    }
}
