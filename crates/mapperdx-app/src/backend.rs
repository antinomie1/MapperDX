//! Rust 后端服务：通过 `nsh_engine::HostChannel` 与 TSX 界面通信。
//!
//! 关键性能设计：
//! - 谱面打开/编辑毫秒级即时返回（解析与统计 < 2ms），封面解码、音频解码与无理分析全部异步无锁执行；
//! - 内置音频与波形 LRU 缓存，谱库切换与重开谱面亚毫秒命中；
//! - 完整支持谱库扫描、书签、选区变换、WAV/封面/帧截图/视频导出、ZIP 打包与 FFmpeg 媒体工具。

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use mapperdx_audio::{
    AudioEngine, AudioTrack, SfxBank, WaveformData, build_sfx_events, compute_waveform,
    decode_audio_file, write_wav_stereo_16,
};
use mapperdx_export::{
    EncoderProbeResult, ExportProgress, FfmpegBackend, VideoExportConfig, export_chart_video,
    probe_ffmpeg_with_backend,
};
use mapperdx_muri::{MuriAlertLevel, MuriReport, analyze_muri};
use mapperdx_player::{
    BackgroundImage, CpuChartRenderer, OffscreenGpuTarget, PreparedChart, SkinAtlas,
    evaluate_scene, load_rgba_image, save_rgba_png,
};
use mapperdx_simai::{
    Chart, ChartBookmark, ChartStats, DiagnosticSeverity, Difficulty, MaidataDocument, MirrorAxis,
    NoteKind, ParseOptions, auto_complete_durations, collect_follow_spans, compute_stats,
    cursor_to_time, discover_chart_media, extract_bookmarks, mirror_chart_text,
    normalize_chart_text, normalize_fullwidth, parse_chart, reset_to_lane_one, rotate_chart_text,
    selection_beat_summary, strip_alpha_syntax, time_to_cursor,
};
use nsh_core::platform::Appearance;
use nsh_engine::{HostCall, HostChannel, JsonValue};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::gpu_player::PlayerRenderShared;
use crate::settings::{AppSettings, normalize_locale, normalize_theme_id};

const MAX_WAVEFORM_BUCKETS: usize = 2000;
const MAX_LOGS: usize = 160;
const AUDIO_CACHE_CAP: usize = 4;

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
struct WaveformDto {
    duration_sec: f64,
    peaks: Vec<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TimelineMetaDto {
    /// `[time_sec, bpm]`
    bpm_points: Vec<[f64; 2]>,
    /// `[time_sec, kind_id]` (0=Tap, 1=Hold, 2=Slide, 3=Touch, 4=Break)
    note_ticks: Vec<[f32; 2]>,
    /// `[time_sec, start_line, start_col, end_line, end_col]`（0-based，供播放跟随高亮与滚动）
    follow_spans: Vec<[f64; 5]>,
    first_offset_sec: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryItemDto {
    path: String,
    folder: String,
    title: String,
    artist: String,
    bpm: String,
    levels: Vec<String>,
    has_audio: bool,
    has_cover: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
enum ExportStatusDto {
    Idle,
    Running {
        rendered: u64,
        total: u64,
        fps: f64,
        stage: String,
        encoder: String,
    },
    Done {
        output_path: String,
        elapsed_sec: f64,
        encoder: String,
        hw: bool,
    },
    Failed {
        message: String,
    },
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

#[derive(Clone, PartialEq, Eq)]
struct AudioCacheKey {
    path: PathBuf,
    len: u64,
    mtime_secs: u64,
}

struct CachedAudio {
    key: AudioCacheKey,
    track: Arc<AudioTrack>,
    waveform: WaveformDto,
}

fn audio_cache_key(path: &Path) -> Option<AudioCacheKey> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some(AudioCacheKey {
        path: path.to_path_buf(),
        len: meta.len(),
        mtime_secs,
    })
}

struct BackendState {
    document: MaidataDocument,
    maidata_path: Option<PathBuf>,
    bgm_path: Option<PathBuf>,
    cover_path: Option<PathBuf>,
    dirty: bool,
    active_difficulty: Difficulty,
    chart_text: String,
    prepared_chart: Arc<PreparedChart>,
    syntax_diags: Vec<mapperdx_simai::Diagnostic>,
    diagnostics: Vec<DiagnosticDto>,
    stats: ChartStats,
    bookmarks: Vec<ChartBookmark>,
    timeline: TimelineMetaDto,
    muri_report: Arc<MuriReport>,
    waveform: Option<WaveformDto>,
    settings: AppSettings,
    duration_sec: f64,
    loop_range: Option<(f64, f64)>,
    logs: Vec<LogEntryDto>,
    next_log_id: u64,
    encoder_probe: EncoderProbeResult,
    export_status: ExportStatusDto,
    bgm_track: Option<Arc<AudioTrack>>,
    bg_image_cache: Option<Arc<BackgroundImage>>,
    audio_cache: VecDeque<CachedAudio>,
    export_cancel: Arc<AtomicBool>,
    render_shared: Arc<Mutex<PlayerRenderShared>>,
    audio_engine: AudioEngine,
    bg_counter: AtomicU64,
    load_gen: Arc<AtomicU64>,
    muri_gen: Arc<AtomicU64>,
}

impl BackendState {
    fn synced_player_config(&self) -> mapperdx_player::PlayerConfig {
        let mut cfg = self.settings.player.clone();
        cfg.enable_alpha_effects = self.settings.enable_alpha_syntax;
        cfg
    }

    fn new(settings: AppSettings) -> (Self, Arc<Mutex<PlayerRenderShared>>) {
        let doc = MaidataDocument::default();
        let diff = Difficulty::Master;
        let initial_text = String::new();
        let parse_out = parse_chart(
            &initial_text,
            ParseOptions {
                enable_alpha: settings.enable_alpha_syntax,
                first_offset_sec: doc.first_offset_sec,
                default_bpm: doc.whole_bpm.unwrap_or(120.0),
            },
        );
        let stats = compute_stats(&parse_out.chart, 1.0);
        let bookmarks = extract_bookmarks(&initial_text, &parse_out.chart);
        let timeline = build_timeline_meta(&initial_text, &parse_out.chart);
        let muri = if settings.auto_muri_analysis {
            Arc::new(analyze_muri(&parse_out.chart, &settings.muri))
        } else {
            Arc::new(MuriReport::default())
        };
        let duration = parse_out.chart.duration_sec.max(4.0);
        let sfx_events = Arc::new(build_sfx_events(&parse_out.chart));
        let prepared = Arc::new(PreparedChart::new(parse_out.chart));

        let engine = AudioEngine::new(settings.custom_sfx_dir.as_deref());
        engine.set_settings(settings.audio.clone());
        engine.set_chart_duration(duration);
        engine.set_sfx_events(sfx_events);
        let clock_for_gpu = engine.clock();

        let mut init_player_cfg = settings.player.clone();
        init_player_cfg.enable_alpha_effects = settings.enable_alpha_syntax;

        let render_shared = Arc::new(Mutex::new(PlayerRenderShared {
            prepared: Arc::clone(&prepared),
            player_config: init_player_cfg,
            muri_report: Some(Arc::clone(&muri)),
            bg_image: None,
            chart_dir: None,
            is_playing: false,
            clock_fn: Arc::new(move || clock_for_gpu.position_sec()),
            waker: None,
            first_frame_rendered: Arc::new(AtomicBool::new(false)),
            dirty_frames: AtomicU8::new(2),
        }));

        let diagnostics = build_editor_diagnostics(&parse_out.diagnostics, &prepared.chart, &muri);

        let init_logs = Vec::new();

        let state = Self {
            document: doc,
            maidata_path: None,
            bgm_path: None,
            cover_path: None,
            dirty: false,
            active_difficulty: diff,
            chart_text: initial_text,
            prepared_chart: prepared,
            syntax_diags: parse_out.diagnostics,
            diagnostics,
            stats,
            bookmarks,
            timeline,
            muri_report: muri,
            waveform: None,
            settings,
            duration_sec: duration,
            loop_range: None,
            logs: init_logs,
            next_log_id: 1,
            encoder_probe: EncoderProbeResult::default(),
            export_status: ExportStatusDto::Idle,
            bgm_track: None,
            bg_image_cache: None,
            audio_cache: VecDeque::with_capacity(AUDIO_CACHE_CAP),
            export_cancel: Arc::new(AtomicBool::new(false)),
            render_shared: Arc::clone(&render_shared),
            audio_engine: engine,
            bg_counter: AtomicU64::new(1),
            load_gen: Arc::new(AtomicU64::new(1)),
            muri_gen: Arc::new(AtomicU64::new(1)),
        };
        (state, render_shared)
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
            let excess = self.logs.len() - MAX_LOGS;
            self.logs.drain(0..excess);
        }
        entry
    }

    /// 极速同步重解析（仅做词法解析 + 统计 + 轨迹预烘焙，不含阻塞的动态无理仿真，耗时 < 2ms）。
    fn reparse_fast(&mut self, reset_muri: bool) {
        self.reparse_fast_inner(reset_muri, false);
    }

    /// 复用解析器 Alpha 语法检测：打开/切换谱面时若检出 Alpha 语法，仅在当前会话自动开启 Alpha 模式。
    fn reparse_fast_auto_alpha(&mut self, reset_muri: bool) -> bool {
        self.reparse_fast_inner(reset_muri, true)
    }

    fn reparse_fast_inner(&mut self, reset_muri: bool, auto_enable_alpha: bool) -> bool {
        let mut out = parse_chart(
            &self.chart_text,
            ParseOptions {
                enable_alpha: self.settings.enable_alpha_syntax,
                first_offset_sec: self.document.first_offset_sec,
                default_bpm: self.document.whole_bpm.unwrap_or(120.0),
            },
        );
        let mut auto_enabled = false;
        if auto_enable_alpha && !self.settings.enable_alpha_syntax && out.detected_alpha {
            self.settings.enable_alpha_syntax = true;
            self.settings.player.enable_alpha_effects = true;
            out = parse_chart(
                &self.chart_text,
                ParseOptions {
                    enable_alpha: true,
                    first_offset_sec: self.document.first_offset_sec,
                    default_bpm: self.document.whole_bpm.unwrap_or(120.0),
                },
            );
            self.push_log("info", "alpha", "检测到 Alpha 语法，已自动开启 Alpha 模式");
            auto_enabled = true;
        }
        let stats = compute_stats(&out.chart, 1.0);
        let bookmarks = extract_bookmarks(&self.chart_text, &out.chart);
        let timeline = build_timeline_meta(&self.chart_text, &out.chart);
        let chart_dur = out.chart.duration_sec.max(4.0);
        let sfx = Arc::new(build_sfx_events(&out.chart));
        let prepared = Arc::new(PreparedChart::new(out.chart));

        if reset_muri || !self.settings.auto_muri_analysis {
            self.muri_report = Arc::new(MuriReport::default());
        }
        self.syntax_diags = out.diagnostics;
        self.diagnostics = build_editor_diagnostics(&self.syntax_diags, &prepared.chart, &self.muri_report);
        self.stats = stats;
        self.bookmarks = bookmarks;
        self.timeline = timeline;
        self.prepared_chart = Arc::clone(&prepared);

        self.audio_engine.set_chart_duration(chart_dur);
        self.audio_engine.set_sfx_events(sfx);
        self.duration_sec = self.audio_engine.duration_sec();

        let player_cfg = self.synced_player_config();
        let mut g = self.render_shared.lock();
        g.prepared = prepared;
        g.player_config = player_cfg;
        g.muri_report = Some(Arc::clone(&self.muri_report));
        g.wake();
        auto_enabled
    }

    fn apply_bg_image(&mut self, path: PathBuf, img: Arc<BackgroundImage>) {
        let id = self.bg_counter.fetch_add(1, Ordering::Relaxed);
        self.cover_path = Some(path.clone());
        self.bg_image_cache = Some(Arc::clone(&img));
        {
            let mut g = self.render_shared.lock();
            g.bg_image = Some((id, img));
            g.wake();
        }
        if let Some(name) = path.file_name().map(|s| s.to_string_lossy().into_owned()) {
            self.push_log("info", "cover", name);
        }
    }

    fn apply_bgm(&mut self, path: PathBuf, track: Arc<AudioTrack>, waveform: WaveformDto) {
        self.audio_engine.load_bgm(Arc::clone(&track));
        self.duration_sec = self.audio_engine.duration_sec();
        self.bgm_track = Some(track);
        self.bgm_path = Some(path.clone());
        self.waveform = Some(waveform);
        if let Some(name) = path.file_name().map(|s| s.to_string_lossy().into_owned()) {
            self.push_log("info", "audio", format!("{name} ({:.2}s)", self.duration_sec));
        }
    }

    fn lookup_audio_cache(&self, key: &AudioCacheKey) -> Option<(Arc<AudioTrack>, WaveformDto)> {
        self.audio_cache
            .iter()
            .find(|c| c.key == *key)
            .map(|c| (Arc::clone(&c.track), c.waveform.clone()))
    }

    fn insert_audio_cache(&mut self, key: AudioCacheKey, track: Arc<AudioTrack>, waveform: WaveformDto) {
        self.audio_cache.retain(|c| c.key != key);
        if self.audio_cache.len() >= AUDIO_CACHE_CAP {
            self.audio_cache.pop_front();
        }
        self.audio_cache.push_back(CachedAudio {
            key,
            track,
            waveform,
        });
    }

    fn chart_snapshot(&self) -> ChartSnapshotDto {
        let difficulties = Difficulty::ALL
            .iter()
            .map(|&d| {
                let slot = self.document.slot(d);
                DifficultySummaryDto {
                    slot: d.slot(),
                    label: d.label(),
                    level: slot.level.clone(),
                    designer: slot.designer.clone(),
                    has_chart: !slot.chart_text.trim().is_empty(),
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
                .map(|v| format!("{v}"))
                .unwrap_or_default(),
            first_offset_sec: format!("{}", self.document.first_offset_sec),
            active_level: active_slot.level.clone(),
            active_designer: active_slot.designer.clone(),
        };

        ChartSnapshotDto {
            active_difficulty: self.active_difficulty.slot(),
            difficulties,
            metadata,
            stats: self.stats.clone(),
            diagnostics: self.diagnostics.clone(),
            muri: build_muri_dto(&self.muri_report),
            bookmarks: self.bookmarks.clone(),
            timeline: self.timeline.clone(),
            duration_sec: self.duration_sec,
            dirty: self.dirty,
        }
    }

    fn full_init_json(&self) -> JsonValue {
        json!({
            "settings": self.settings,
            "chartText": self.chart_text,
            "snapshot": self.chart_snapshot(),
            "waveform": self.waveform,
            "playheadSec": self.audio_engine.position_sec(),
            "isPlaying": self.audio_engine.is_playing(),
            "loopRange": self.loop_range,
            "maidataPath": self.maidata_path.as_ref().map(|p| p.display().to_string()),
            "bgmPath": self.bgm_path.as_ref().map(|p| p.display().to_string()),
            "coverPath": self.cover_path.as_ref().map(|p| p.display().to_string()),
            "encoderProbe": self.encoder_probe,
            "exportStatus": self.export_status,
            "logs": self.logs,
        })
    }
}

/// 异步防抖无理分析：绝不阻塞编辑输入或谱面打开。
fn schedule_async_muri(state: &Arc<Mutex<BackendState>>, channel: &HostChannel, delay_ms: u64) {
    let (gen_arc, expected_gen, prepared, muri_cfg, enabled) = {
        let g = state.lock();
        let enabled = g.settings.auto_muri_analysis;
        let expected = g.muri_gen.fetch_add(1, Ordering::AcqRel) + 1;
        (
            Arc::clone(&g.muri_gen),
            expected,
            Arc::clone(&g.prepared_chart),
            g.settings.muri.clone(),
            enabled,
        )
    };
    if !enabled {
        return;
    }
    let st = Arc::clone(state);
    let ch = channel.clone();
    std::thread::spawn(move || {
        if delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(delay_ms));
        }
        if gen_arc.load(Ordering::Acquire) != expected_gen {
            return;
        }
        let report = Arc::new(analyze_muri(&prepared.chart, &muri_cfg));
        if gen_arc.load(Ordering::Acquire) != expected_gen {
            return;
        }
        let snap = {
            let mut g = st.lock();
            if g.muri_gen.load(Ordering::Acquire) != expected_gen {
                return;
            }
            g.muri_report = Arc::clone(&report);
            g.diagnostics = build_editor_diagnostics(&g.syntax_diags, &g.prepared_chart.chart, &report);
            {
                let mut rs = g.render_shared.lock();
                rs.muri_report = Some(report);
                rs.wake();
            }
            g.chart_snapshot()
        };
        let _ = ch.send("muri.ready", serde_json::to_value(&snap).unwrap_or(JsonValue::Null));
    });
}

/// 异步解码音频与波形（带内存 LRU 缓存，绝不持有全局锁解码）。
fn spawn_bgm_loader(
    state: Arc<Mutex<BackendState>>,
    channel: HostChannel,
    path: PathBuf,
    expected_load_gen: Option<u64>,
) {
    std::thread::spawn(move || {
        let cache_key = audio_cache_key(&path);
        let cached = cache_key
            .as_ref()
            .and_then(|k| state.lock().lookup_audio_cache(k));

        let decoded = match cached {
            Some(hit) => Ok(hit),
            None => decode_audio_file(&path)
                .map(|track| {
                    let wf = compute_waveform(&track, 220.0);
                    let dto = downsample_waveform(&wf);
                    (Arc::new(track), dto)
                })
                .map_err(|e| e.to_string()),
        };

        match decoded {
            Ok((track, wf_dto)) => {
                let payload = {
                    let mut g = state.lock();
                    if let Some(exp) = expected_load_gen
                        && g.load_gen.load(Ordering::Acquire) != exp
                    {
                        return;
                    }
                    if let Some(k) = cache_key {
                        g.insert_audio_cache(k, Arc::clone(&track), wf_dto.clone());
                    }
                    g.apply_bgm(path.clone(), track, wf_dto);
                    json!({
                        "bgmPath": g.bgm_path.as_ref().map(|p| p.display().to_string()),
                        "waveform": g.waveform,
                        "durationSec": g.duration_sec,
                        "logs": g.logs,
                    })
                };
                let _ = channel.send("audio.ready", payload);
            }
            Err(e) => {
                let log = state.lock().push_log("error", "audio", e);
                let _ = channel.send("log.push", serde_json::to_value(&log).unwrap_or(JsonValue::Null));
            }
        }
    });
}

/// 异步解码封面图像（绝不持有全局锁解码）。
fn spawn_cover_loader(
    state: Arc<Mutex<BackendState>>,
    channel: HostChannel,
    path: PathBuf,
    expected_load_gen: Option<u64>,
) {
    std::thread::spawn(move || {
        if let Ok(img) = load_rgba_image(&path) {
            let img_arc = Arc::new(img);
            let payload = {
                let mut g = state.lock();
                if let Some(exp) = expected_load_gen
                    && g.load_gen.load(Ordering::Acquire) != exp
                {
                    return;
                }
                g.apply_bg_image(path, img_arc);
                json!({
                    "coverPath": g.cover_path.as_ref().map(|p| p.display().to_string()),
                    "logs": g.logs,
                })
            };
            let _ = channel.send("cover.ready", payload);
        }
    });
}

/// 已绑定全部 `HostChannel` 命令与后台线程的后端句柄。
pub struct AppBackend {
    pub channel: HostChannel,
    pub render_shared: Arc<Mutex<PlayerRenderShared>>,
    pub appearance: Appearance,
}

impl AppBackend {
    pub fn start(settings: AppSettings, initial_chart: Option<PathBuf>) -> Self {
        let appearance = if normalize_theme_id(&settings.theme_id) == "light" {
            Appearance::Light
        } else {
            Appearance::Dark
        };
        let ffmpeg_bin = settings.export.ffmpeg_bin.clone();
        let ffmpeg_backend = settings.export.ffmpeg_backend;
        let (state, render_shared) = BackendState::new(settings);
        let shared_state = Arc::new(Mutex::new(state));
        let channel = HostChannel::new();

        if let Some(path) = initial_chart
            && let Ok(doc) = MaidataDocument::load_from_path(&path)
        {
            let media = path.parent().map(discover_chart_media).unwrap_or_default();
            let load_seq = {
                let mut g = shared_state.lock();
                let seq = g.load_gen.fetch_add(1, Ordering::AcqRel) + 1;
                let diff = doc.first_non_empty_difficulty();
                g.chart_text = doc.slot(diff).chart_text.clone();
                g.document = doc;
                g.maidata_path = Some(path.clone());
                g.active_difficulty = diff;
                g.dirty = false;
                {
                    let mut rs = g.render_shared.lock();
                    rs.chart_dir = path.parent().map(Path::to_path_buf);
                }
                g.reparse_fast_auto_alpha(true);
                seq
            };
            schedule_async_muri(&shared_state, &channel, 0);
            if let Some(bg) = media.bg_image {
                spawn_cover_loader(Arc::clone(&shared_state), channel.clone(), bg, Some(load_seq));
            }
            if let Some(bgm) = media.bgm {
                spawn_bgm_loader(Arc::clone(&shared_state), channel.clone(), bgm, Some(load_seq));
            }
        }

        register_handlers(&channel, &shared_state);
        spawn_ffmpeg_probe(
            ffmpeg_bin,
            ffmpeg_backend,
            Arc::clone(&shared_state),
            channel.clone(),
        );
        spawn_playback_ticker(
            Arc::clone(&shared_state),
            Arc::clone(&render_shared),
            channel.clone(),
        );

        Self {
            channel,
            render_shared,
            appearance,
        }
    }
}

fn spawn_ffmpeg_probe(
    ffmpeg_bin: String,
    ffmpeg_backend: FfmpegBackend,
    state: Arc<Mutex<BackendState>>,
    channel: HostChannel,
) {
    let _ = std::thread::Builder::new()
        .name("mapperdx-ffmpeg-probe".to_owned())
        .spawn(move || {
            let probe = probe_ffmpeg_with_backend(&ffmpeg_bin, ffmpeg_backend);
            state.lock().encoder_probe = probe.clone();
            let _ = channel.send(
                "encoder.probe",
                serde_json::to_value(&probe).unwrap_or(JsonValue::Null),
            );
        });
}

fn spawn_playback_ticker(
    state: Arc<Mutex<BackendState>>,
    render_shared: Arc<Mutex<PlayerRenderShared>>,
    channel: HostChannel,
) {
    let clock = state.lock().audio_engine.clock();
    let _ = std::thread::Builder::new()
        .name("mapperdx-ui-tick".to_owned())
        .spawn(move || {
            let mut last_pos = -1.0_f64;
            let mut last_playing = false;
            let mut startup_wakes = 0u16;
            loop {
                let sleep_ms = if last_playing { 8 } else { 33 };
                std::thread::sleep(Duration::from_millis(sleep_ms));

                if startup_wakes < 160 {
                    let g = render_shared.lock();
                    if !g.first_frame_rendered.load(Ordering::Acquire) {
                        startup_wakes += 1;
                        g.wake();
                    } else {
                        startup_wakes = 160;
                    }
                }

                let playing = clock.is_playing();
                let pos = clock.position_sec();
                let dur = if playing != last_playing || (pos - last_pos).abs() > 0.002 {
                    state.lock().duration_sec
                } else {
                    0.0
                };

                if playing != last_playing {
                    let mut g = render_shared.lock();
                    g.is_playing = playing;
                    g.wake();
                }

                if playing != last_playing || (pos - last_pos).abs() > 0.002 {
                    last_pos = pos;
                    last_playing = playing;
                    let _ = channel.send(
                        "playback.tick",
                        json!({
                            "playheadSec": pos,
                            "isPlaying": playing,
                            "durationSec": dur,
                        }),
                    );
                }
            }
        });
}

fn register_handlers(channel: &HostChannel, state: &Arc<Mutex<BackendState>>) {
    // app.init
    {
        let st = Arc::clone(state);
        channel.handle("app.init", move |call: HostCall| {
            call.resolve(st.lock().full_init_json());
        });
    }

    // chart.update（即时解析 + 后台防抖无理检测）
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("chart.update", move |call: HostCall| {
            let text = call
                .data()
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
            let snap = {
                let mut g = st.lock();
                g.chart_text = text.clone();
                let diff = g.active_difficulty;
                g.document.slot_mut(diff).chart_text = text;
                g.dirty = true;
                g.reparse_fast(false);
                g.chart_snapshot()
            };
            call.resolve(serde_json::to_value(snap).unwrap_or(JsonValue::Null));
            schedule_async_muri(&st, &ch, 140);
        });
    }

    // chart.setDifficulty
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("chart.setDifficulty", move |call: HostCall| {
            let slot = call.data().get("slot").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
            let Some(diff) = Difficulty::from_slot(slot) else {
                call.reject("invalid difficulty slot");
                return;
            };
            let payload = {
                let mut g = st.lock();
                g.active_difficulty = diff;
                g.chart_text = g.document.slot(diff).chart_text.clone();
                let auto_enabled = g.reparse_fast_auto_alpha(true);
                let log = g.push_log("info", "diff", diff.label());
                json!({
                    "chartText": g.chart_text,
                    "snapshot": g.chart_snapshot(),
                    "settings": if auto_enabled { serde_json::to_value(&g.settings).unwrap_or(JsonValue::Null) } else { JsonValue::Null },
                    "log": log,
                })
            };
            call.resolve(payload);
            schedule_async_muri(&st, &ch, 0);
        });
    }

    // chart.addDifficulty
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("chart.addDifficulty", move |call: HostCall| {
            let slot = call.data().get("slot").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
            let Some(diff) = Difficulty::from_slot(slot) else {
                call.reject("invalid difficulty slot");
                return;
            };
            let payload = {
                let mut g = st.lock();
                let bpm = g.document.whole_bpm.unwrap_or(120.0);
                let s = g.document.slot_mut(diff);
                if s.chart_text.trim().is_empty() {
                    s.chart_text = format!("({bpm}){{4}}\n,,,\nE\n");
                }
                if s.level.is_empty() {
                    s.level = "12".to_owned();
                }
                g.active_difficulty = diff;
                g.chart_text = g.document.slot(diff).chart_text.clone();
                g.dirty = true;
                g.reparse_fast(true);
                let log = g.push_log("info", "diff", format!("+ {}", diff.label()));
                json!({
                    "chartText": g.chart_text,
                    "snapshot": g.chart_snapshot(),
                    "log": log,
                })
            };
            call.resolve(payload);
            schedule_async_muri(&st, &ch, 0);
        });
    }

    // chart.deleteDifficulty
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("chart.deleteDifficulty", move |call: HostCall| {
            let slot = call.data().get("slot").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
            let Some(diff) = Difficulty::from_slot(slot) else {
                call.reject("invalid difficulty slot");
                return;
            };
            let payload = {
                let mut g = st.lock();
                let s = g.document.slot_mut(diff);
                s.chart_text.clear();
                s.level.clear();
                s.designer.clear();
                let next = g.document.first_non_empty_difficulty();
                g.active_difficulty = next;
                g.chart_text = g.document.slot(next).chart_text.clone();
                g.dirty = true;
                g.reparse_fast(true);
                let log = g.push_log("info", "diff", format!("- {}", diff.label()));
                json!({
                    "chartText": g.chart_text,
                    "snapshot": g.chart_snapshot(),
                    "log": log,
                })
            };
            call.resolve(payload);
            schedule_async_muri(&st, &ch, 0);
        });
    }

    // chart.transform（支持全谱面或选区变换）
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("chart.transform", move |call: HostCall| {
            let data = call.data();
            let op = data.get("op").and_then(|v| v.as_str()).unwrap_or("");
            let selection = data.get("selectionText").and_then(|v| v.as_str());

            let apply_op = |src: &str| -> Result<String, &'static str> {
                Ok(match op {
                    "mirror" => {
                        let axis = match data.get("axis").and_then(|v| v.as_str()).unwrap_or("h") {
                            "v" => MirrorAxis::Vertical,
                            "both" => MirrorAxis::Rotate180,
                            _ => MirrorAxis::Horizontal,
                        };
                        mirror_chart_text(src, axis)
                    }
                    "rotate" => {
                        let steps = data.get("steps").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
                        rotate_chart_text(src, steps)
                    }
                    "resetLane1" => reset_to_lane_one(src),
                    "format" => normalize_chart_text(src),
                    "fullwidth" => normalize_fullwidth(src),
                    "autoDuration" => auto_complete_durations(src),
                    "stripAlpha" => strip_alpha_syntax(src),
                    _ => return Err("unknown transform op"),
                })
            };

            if let Some(sel) = selection
                && !sel.is_empty()
            {
                match apply_op(sel) {
                    Ok(transformed) => call.resolve(json!({ "transformedSelection": transformed })),
                    Err(e) => call.reject(e),
                }
                return;
            }

            let payload = {
                let mut g = st.lock();
                let next = match apply_op(&g.chart_text) {
                    Ok(s) => s,
                    Err(e) => {
                        call.reject(e);
                        return;
                    }
                };
                g.chart_text = next.clone();
                let diff = g.active_difficulty;
                g.document.slot_mut(diff).chart_text = next;
                g.dirty = true;
                g.reparse_fast(false);
                let log = g.push_log("info", "transform", op);
                json!({
                    "chartText": g.chart_text,
                    "snapshot": g.chart_snapshot(),
                    "log": log,
                })
            };
            call.resolve(payload);
            schedule_async_muri(&st, &ch, 100);
        });
    }

    // chart.selectionBeats
    {
        let st = Arc::clone(state);
        channel.handle("chart.selectionBeats", move |call: HostCall| {
            let text = call.data().get("text").and_then(|v| v.as_str()).unwrap_or("");
            let _ = &st;
            let (commas, beats) = selection_beat_summary(text, 4.0);
            call.resolve(json!({ "commas": commas, "beats": beats }));
        });
    }

    // chart.timeToCursor
    {
        let st = Arc::clone(state);
        channel.handle("chart.timeToCursor", move |call: HostCall| {
            let sec = call.data().get("sec").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let g = st.lock();
            if let Some((_, line)) = time_to_cursor(&g.prepared_chart.chart, sec) {
                call.resolve(json!({ "line": line.saturating_sub(1), "col": 0 }));
            } else {
                call.resolve(json!({ "line": 0, "col": 0 }));
            }
        });
    }

    // app.openUrl（仅放行 http/https 外链）
    {
        channel.handle("app.openUrl", move |call: HostCall| {
            let url = call.data().get("url").and_then(|v| v.as_str()).unwrap_or("");
            let allowed = url.starts_with("https://") || url.starts_with("http://");
            let ok = if allowed {
                open_external_url(url)
            } else {
                false
            };
            call.resolve(json!({ "ok": ok }));
        });
    }

    // chart.appendSnippet
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("chart.appendSnippet", move |call: HostCall| {
            let snippet = call.data().get("snippet").and_then(|v| v.as_str()).unwrap_or("");
            let payload = {
                let mut g = st.lock();
                if !g.chart_text.ends_with('\n') && !g.chart_text.is_empty() {
                    g.chart_text.push('\n');
                }
                g.chart_text.push_str(snippet);
                g.chart_text.push('\n');
                let diff = g.active_difficulty;
                g.document.slot_mut(diff).chart_text = g.chart_text.clone();
                g.dirty = true;
                g.reparse_fast(false);
                json!({
                    "chartText": g.chart_text,
                    "snapshot": g.chart_snapshot(),
                })
            };
            call.resolve(payload);
            schedule_async_muri(&st, &ch, 140);
        });
    }

    // meta.update
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("meta.update", move |call: HostCall| {
            let data = call.data();
            let (snap, need_reparse) = {
                let mut g = st.lock();
                let mut need_reparse = false;
                if let Some(v) = data.get("title").and_then(|v| v.as_str()) {
                    g.document.title = v.to_owned();
                }
                if let Some(v) = data.get("artist").and_then(|v| v.as_str()) {
                    g.document.artist = v.to_owned();
                }
                if let Some(v) = data.get("designer").and_then(|v| v.as_str()) {
                    g.document.designer = v.to_owned();
                }
                if let Some(v) = data.get("wholeBpm").and_then(|v| v.as_str()) {
                    g.document.whole_bpm = v.trim().parse::<f64>().ok().filter(|n| *n > 0.0);
                    need_reparse = true;
                }
                if let Some(v) = data.get("firstOffsetSec").and_then(|v| v.as_str())
                    && let Ok(val) = v.trim().parse::<f64>()
                {
                    g.document.first_offset_sec = val;
                    need_reparse = true;
                }
                if let Some(v) = data.get("activeLevel").and_then(|v| v.as_str()) {
                    let diff = g.active_difficulty;
                    g.document.slot_mut(diff).level = v.to_owned();
                }
                if let Some(v) = data.get("activeDesigner").and_then(|v| v.as_str()) {
                    let diff = g.active_difficulty;
                    g.document.slot_mut(diff).designer = v.to_owned();
                }
                g.dirty = true;
                if need_reparse {
                    g.reparse_fast(false);
                }
                (g.chart_snapshot(), need_reparse)
            };
            call.resolve(serde_json::to_value(snap).unwrap_or(JsonValue::Null));
            if need_reparse {
                schedule_async_muri(&st, &ch, 140);
            }
        });
    }

    // cursor.update
    {
        let st = Arc::clone(state);
        channel.handle("cursor.update", move |call: HostCall| {
            let line_0 = call.data().get("line").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let col_0 = call.data().get("col").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let g = st.lock();
            let byte_off = line_col_to_byte(&g.chart_text, line_0, col_0);
            let time_sec = cursor_to_time(&g.prepared_chart.chart, byte_off);
            call.resolve(json!({
                "line": line_0 + 1,
                "col": col_0 + 1,
                "timeSec": time_sec,
            }));
        });
    }

    // playback.toggle
    {
        let st = Arc::clone(state);
        channel.handle("playback.toggle", move |call: HostCall| {
            let g = st.lock();
            let playing = g.audio_engine.toggle_play();
            let pos = g.audio_engine.position_sec();
            {
                let mut rs = g.render_shared.lock();
                rs.is_playing = playing;
                rs.wake();
            }
            call.resolve(json!({ "isPlaying": playing, "playheadSec": pos }));
        });
    }

    // playback.stop
    {
        let st = Arc::clone(state);
        channel.handle("playback.stop", move |call: HostCall| {
            let g = st.lock();
            g.audio_engine.stop();
            let pos = g.audio_engine.position_sec();
            {
                let mut rs = g.render_shared.lock();
                rs.is_playing = false;
                rs.wake();
            }
            call.resolve(json!({ "isPlaying": false, "playheadSec": pos }));
        });
    }

    // playback.seek
    {
        let st = Arc::clone(state);
        channel.handle("playback.seek", move |call: HostCall| {
            let sec = call.data().get("sec").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let g = st.lock();
            let clamped = sec.clamp(0.0, g.duration_sec.max(0.1));
            g.audio_engine.seek(clamped);
            g.render_shared.lock().wake();
            call.resolve(json!({ "playheadSec": clamped }));
        });
    }

    // playback.stepBeat
    {
        let st = Arc::clone(state);
        channel.handle("playback.stepBeat", move |call: HostCall| {
            let delta_beats = call
                .data()
                .get("deltaBeats")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0);
            let g = st.lock();
            let pos = g.audio_engine.position_sec();
            let bpm = g.prepared_chart.hud_at(pos).current_bpm.max(30.0);
            let next = (pos + delta_beats * (60.0 / bpm)).clamp(0.0, g.duration_sec.max(0.1));
            g.audio_engine.seek(next);
            g.render_shared.lock().wake();
            call.resolve(json!({ "playheadSec": next }));
        });
    }

    // playback.setLoop
    {
        let st = Arc::clone(state);
        channel.handle("playback.setLoop", move |call: HostCall| {
            let range = call.data().get("range").and_then(|v| {
                let arr = v.as_array()?;
                if arr.len() == 2 {
                    Some((arr[0].as_f64()?, arr[1].as_f64()?))
                } else {
                    None
                }
            });
            let mut g = st.lock();
            g.loop_range = range;
            g.audio_engine.set_loop_range(range);
            call.resolve(json!({ "loopRange": range }));
        });
    }

    // file.new
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("file.new", move |call: HostCall| {
            let payload = {
                let mut g = st.lock();
                g.load_gen.fetch_add(1, Ordering::AcqRel);
                let doc = MaidataDocument::default();
                let diff = Difficulty::Master;
                g.chart_text.clear();
                g.document = doc;
                g.maidata_path = None;
                g.bgm_path = None;
                g.cover_path = None;
                g.bgm_track = None;
                g.bg_image_cache = None;
                g.waveform = None;
                g.loop_range = None;
                g.audio_engine.clear_bgm();
                g.audio_engine.set_loop_range(None);
                g.audio_engine.seek(0.0);
                g.active_difficulty = diff;
                g.dirty = false;
                {
                    let mut rs = g.render_shared.lock();
                    rs.bg_image = None;
                    rs.chart_dir = None;
                    rs.is_playing = false;
                }
                g.reparse_fast(true);
                g.push_log("info", "project", "new");
                g.full_init_json()
            };
            call.resolve(payload);
            schedule_async_muri(&st, &ch, 0);
        });
    }

    // file.open（毫秒级即时返回，封面/音频/无理并行异步加载）
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("file.open", move |call: HostCall| {
            let Some(path_str) = call.data().get("path").and_then(|v| v.as_str()).map(str::to_owned)
            else {
                call.reject("missing path");
                return;
            };
            let path = PathBuf::from(&path_str);
            let doc = match MaidataDocument::load_from_path(&path) {
                Ok(d) => d,
                Err(e) => {
                    let log = st.lock().push_log("error", "file", e.to_string());
                    let _ = ch.send("log.push", serde_json::to_value(&log).unwrap_or(JsonValue::Null));
                    call.reject(e.to_string());
                    return;
                }
            };
            let media = path.parent().map(discover_chart_media).unwrap_or_default();

            let (payload, load_seq, cached_bgm) = {
                let mut g = st.lock();
                let load_seq = g.load_gen.fetch_add(1, Ordering::AcqRel) + 1;
                let diff = doc.first_non_empty_difficulty();
                g.chart_text = doc.slot(diff).chart_text.clone();
                g.document = doc;
                g.maidata_path = Some(path.clone());
                g.bgm_path = None;
                g.cover_path = None;
                g.bgm_track = None;
                g.bg_image_cache = None;
                g.waveform = None;
                g.active_difficulty = diff;
                g.dirty = false;
                g.loop_range = None;
                g.audio_engine.clear_bgm();
                g.audio_engine.set_loop_range(None);
                g.audio_engine.seek(0.0);
                g.settings.record_recent(&path_str);
                let _ = g.settings.save();
                {
                    let mut rs = g.render_shared.lock();
                    rs.chart_dir = path.parent().map(Path::to_path_buf);
                    rs.bg_image = None;
                }
                g.reparse_fast_auto_alpha(true);

                // 命中音频缓存时在 0.1ms 内直接复用，彻底免去重新解码
                let mut cached_bgm = false;
                if let Some(bgm_p) = &media.bgm
                    && let Some(key) = audio_cache_key(bgm_p)
                    && let Some((track, wf)) = g.lookup_audio_cache(&key)
                {
                    g.apply_bgm(bgm_p.clone(), track, wf);
                    cached_bgm = true;
                }

                let title = g.document.title.clone();
                g.push_log("info", "file", format!("{title} [{}]", diff.label()));
                (g.full_init_json(), load_seq, cached_bgm)
            };

            // 立即返回给 UI，谱面与 GPU 预览瞬间就绪
            call.resolve(payload);

            // 并行后台加载：无理分析 + 封面解码 + 音频波形解码
            schedule_async_muri(&st, &ch, 0);
            if let Some(bg) = media.bg_image {
                spawn_cover_loader(Arc::clone(&st), ch.clone(), bg, Some(load_seq));
            }
            if !cached_bgm
                && let Some(bgm) = media.bgm
            {
                spawn_bgm_loader(Arc::clone(&st), ch.clone(), bgm, Some(load_seq));
            }
        });
    }

    // file.openBgm（异步解码不锁主线程）
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("file.openBgm", move |call: HostCall| {
            let Some(path_str) = call.data().get("path").and_then(|v| v.as_str()).map(str::to_owned)
            else {
                call.reject("missing path");
                return;
            };
            call.resolve(json!({ "loading": true }));
            spawn_bgm_loader(Arc::clone(&st), ch.clone(), PathBuf::from(path_str), None);
        });
    }

    // file.openCover
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("file.openCover", move |call: HostCall| {
            let Some(path_str) = call.data().get("path").and_then(|v| v.as_str()).map(str::to_owned)
            else {
                call.reject("missing path");
                return;
            };
            call.resolve(json!({ "loading": true }));
            spawn_cover_loader(Arc::clone(&st), ch.clone(), PathBuf::from(path_str), None);
        });
    }

    // file.save
    {
        let st = Arc::clone(state);
        channel.handle("file.save", move |call: HostCall| {
            let explicit_path = call.data().get("path").and_then(|v| v.as_str()).map(PathBuf::from);
            let mut g = st.lock();
            let Some(target) = explicit_path.or_else(|| g.maidata_path.clone()) else {
                call.reject("NEEDS_PATH");
                return;
            };
            match g.document.save_to_path(&target) {
                Ok(()) => {
                    let s = target.display().to_string();
                    g.maidata_path = Some(target);
                    g.dirty = false;
                    g.settings.record_recent(&s);
                    let _ = g.settings.save();
                    let log = g.push_log("info", "file", s.clone());
                    call.resolve(json!({ "maidataPath": s, "dirty": false, "log": log }));
                }
                Err(e) => {
                    let log = g.push_log("error", "file", e.to_string());
                    call.resolve(json!({ "error": e.to_string(), "log": log }));
                }
            }
        });
    }

    // file.exportPlain
    {
        let st = Arc::clone(state);
        channel.handle("file.exportPlain", move |call: HostCall| {
            let Some(path) = call.data().get("path").and_then(|v| v.as_str()).map(PathBuf::from)
            else {
                call.reject("missing path");
                return;
            };
            let mut g = st.lock();
            let plain = strip_alpha_syntax(&g.chart_text);
            match std::fs::write(&path, &plain) {
                Ok(()) => {
                    let log = g.push_log("info", "export", path.display().to_string());
                    call.resolve(json!({ "ok": true, "log": log }));
                }
                Err(e) => {
                    let log = g.push_log("error", "export", e.to_string());
                    call.resolve(json!({ "ok": false, "error": e.to_string(), "log": log }));
                }
            }
        });
    }

    // file.packZip（零额外依赖打包谱面文件夹为标准 ZIP）
    {
        let st = Arc::clone(state);
        channel.handle("file.packZip", move |call: HostCall| {
            let Some(out_path) = call.data().get("path").and_then(|v| v.as_str()).map(PathBuf::from)
            else {
                call.reject("missing path");
                return;
            };
            let (doc_str, bgm_path, cover_path, pv_path) = {
                let g = st.lock();
                let pv = g
                    .maidata_path
                    .as_deref()
                    .and_then(Path::parent)
                    .and_then(|d| discover_chart_media(d).pv_video);
                (
                    g.document.serialize(),
                    g.bgm_path.clone(),
                    g.cover_path.clone(),
                    pv,
                )
            };
            match write_chart_zip(
                &out_path,
                doc_str.as_bytes(),
                bgm_path.as_deref(),
                cover_path.as_deref(),
                pv_path.as_deref(),
            ) {
                Ok(count) => {
                    let log = st.lock().push_log(
                        "info",
                        "zip",
                        format!("{} ({count} files)", out_path.display()),
                    );
                    call.resolve(json!({ "ok": true, "count": count, "log": log }));
                }
                Err(e) => {
                    let log = st.lock().push_log("error", "zip", e.clone());
                    call.resolve(json!({ "ok": false, "error": e, "log": log }));
                }
            }
        });
    }

    // library.scan（毫秒级扫描谱库文件夹）
    {
        let st = Arc::clone(state);
        channel.handle("library.scan", move |call: HostCall| {
            let dir_str = call
                .data()
                .get("dir")
                .and_then(|v| v.as_str())
                .map(PathBuf::from)
                .or_else(|| st.lock().settings.library_dir.clone());
            let Some(dir) = dir_str else {
                call.resolve(json!({ "dir": null, "items": [] }));
                return;
            };
            {
                let mut g = st.lock();
                if g.settings.library_dir.as_ref() != Some(&dir) {
                    g.settings.library_dir = Some(dir.clone());
                    let _ = g.settings.save();
                }
            }
            std::thread::spawn(move || {
                let items = scan_chart_library(&dir);
                call.resolve(json!({
                    "dir": dir.display().to_string(),
                    "items": items,
                }));
            });
        });
    }

    // muri.run
    {
        let st = Arc::clone(state);
        channel.handle("muri.run", move |call: HostCall| {
            let mut g = st.lock();
            let report = Arc::new(analyze_muri(&g.prepared_chart.chart, &g.settings.muri));
            let s = report.summary.clone();
            g.muri_report = Arc::clone(&report);
            g.diagnostics = build_editor_diagnostics(&g.syntax_diags, &g.prepared_chart.chart, &report);
            {
                let mut rs = g.render_shared.lock();
                rs.muri_report = Some(report);
                rs.wake();
            }
            let level = if s.muri_count > 0 { "warn" } else { "info" };
            let log = g.push_log(level, "muri", format!("{} / {}", s.muri_count, s.warning_count));
            call.resolve(json!({
                "snapshot": g.chart_snapshot(),
                "log": log,
            }));
        });
    }

    // settings.patch
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("settings.patch", move |call: HostCall| {
            #[derive(Deserialize)]
            struct PatchReq {
                settings: AppSettings,
            }
            let Ok(req) = serde_json::from_value::<PatchReq>(call.data().clone()) else {
                call.reject("invalid settings payload");
                return;
            };
            let mut next = req.settings;
            next.theme_id = normalize_theme_id(&next.theme_id).to_owned();
            next.locale = normalize_locale(&next.locale).to_owned();
            next.player.enable_alpha_effects = next.enable_alpha_syntax;

            let (settings_out, snapshot, need_muri, reprobe_ffmpeg) = {
                let mut g = st.lock();
                let alpha_changed = g.settings.enable_alpha_syntax != next.enable_alpha_syntax;
                let muri_changed = g.settings.auto_muri_analysis != next.auto_muri_analysis
                    || g.settings.muri != next.muri;
                let sfx_dir_changed = g.settings.custom_sfx_dir != next.custom_sfx_dir;
                let ffmpeg_changed = g.settings.export.ffmpeg_backend != next.export.ffmpeg_backend
                    || g.settings.export.ffmpeg_bin != next.export.ffmpeg_bin;

                g.settings = next.clone();
                g.audio_engine.set_settings(next.audio.clone());
                if sfx_dir_changed {
                    g.audio_engine.reload_sfx_dir(next.custom_sfx_dir.as_deref());
                }

                {
                    let mut rs = g.render_shared.lock();
                    rs.player_config = g.synced_player_config();
                    rs.wake();
                }

                let _ = g.settings.save();
                let snapshot = if alpha_changed || muri_changed {
                    g.reparse_fast(true);
                    Some(g.chart_snapshot())
                } else {
                    None
                };
                (
                    g.settings.clone(),
                    snapshot,
                    alpha_changed || muri_changed,
                    ffmpeg_changed,
                )
            };

            call.resolve(json!({ "settings": settings_out, "snapshot": snapshot }));
            if need_muri {
                schedule_async_muri(&st, &ch, 0);
            }
            if reprobe_ffmpeg {
                spawn_ffmpeg_probe(
                    settings_out.export.ffmpeg_bin,
                    settings_out.export.ffmpeg_backend,
                    Arc::clone(&st),
                    ch.clone(),
                );
            }
        });
    }

    // export.start（视频导出）
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("export.start", move |call: HostCall| {
            let Some(out_str) = call.data().get("outputPath").and_then(|v| v.as_str()).map(str::to_owned)
            else {
                call.reject("missing outputPath");
                return;
            };
            let output_path = PathBuf::from(&out_str);
            let (prepared, player_cfg, muri, bgm, sfx_dir, export_cfg, cancel) = {
                let mut g = st.lock();
                if matches!(g.export_status, ExportStatusDto::Running { .. }) {
                    call.reject("export already running");
                    return;
                }
                let mut export_cfg: VideoExportConfig = g.settings.export.clone();
                export_cfg.output_path = output_path.clone();
                if let Some((a, b)) = g.loop_range {
                    export_cfg.start_sec = a;
                    export_cfg.end_sec = Some(b);
                }
                if let Some(dir) = g.maidata_path.as_deref().and_then(Path::parent) {
                    let media = discover_chart_media(dir);
                    if export_cfg.pv_video_path.is_none() {
                        export_cfg.pv_video_path = media.pv_video;
                    }
                    if export_cfg.bg_image_path.is_none() {
                        export_cfg.bg_image_path = g.cover_path.clone().or(media.bg_image);
                    }
                }
                let player_cfg = g.synced_player_config();
                let muri = if player_cfg.show_muri_overlay {
                    Some(Arc::clone(&g.muri_report))
                } else {
                    None
                };
                let cancel = Arc::new(AtomicBool::new(false));
                g.export_cancel = Arc::clone(&cancel);
                g.export_status = ExportStatusDto::Running {
                    rendered: 0,
                    total: 1,
                    fps: 0.0,
                    stage: "init".to_owned(),
                    encoder: String::new(),
                };
                g.push_log("info", "export", output_path.display().to_string());
                (
                    Arc::clone(&g.prepared_chart),
                    player_cfg,
                    muri,
                    g.bgm_track.clone(),
                    g.settings.custom_sfx_dir.clone(),
                    export_cfg,
                    cancel,
                )
            };

            let st_thread = Arc::clone(&st);
            let ch_thread = ch.clone();
            let _ = ch.send(
                "export.status",
                serde_json::to_value(&st.lock().export_status).unwrap_or(JsonValue::Null),
            );
            call.resolve(json!({ "started": true }));

            std::thread::spawn(move || {
                let bank = SfxBank::load_with_override(44_100, sfx_dir.as_deref());
                let ch_prog = ch_thread.clone();
                let st_prog = Arc::clone(&st_thread);
                let res = export_chart_video(
                    prepared,
                    player_cfg,
                    muri,
                    bgm.as_deref(),
                    &bank,
                    &export_cfg,
                    cancel,
                    move |p: ExportProgress| {
                        let status = ExportStatusDto::Running {
                            rendered: p.rendered_frames,
                            total: p.total_frames,
                            fps: p.fps_throughput,
                            stage: p.stage,
                            encoder: p.encoder_name,
                        };
                        st_prog.lock().export_status = status.clone();
                        let _ = ch_prog.send(
                            "export.status",
                            serde_json::to_value(&status).unwrap_or(JsonValue::Null),
                        );
                    },
                );

                let (final_status, log) = match res {
                    Ok(done) => {
                        let status = ExportStatusDto::Done {
                            output_path: done.output_path.display().to_string(),
                            elapsed_sec: done.elapsed_sec,
                            encoder: done.encoder_name.clone(),
                            hw: done.used_hardware_encode,
                        };
                        let mut g = st_thread.lock();
                        g.export_status = status.clone();
                        let log = g.push_log(
                            "info",
                            "export",
                            format!("{} ({:.2}s)", done.encoder_name, done.elapsed_sec),
                        );
                        (status, log)
                    }
                    Err(e) => {
                        let status = ExportStatusDto::Failed {
                            message: e.to_string(),
                        };
                        let mut g = st_thread.lock();
                        g.export_status = status.clone();
                        let log = g.push_log("error", "export", e.to_string());
                        (status, log)
                    }
                };
                let _ = ch_thread.send(
                    "export.status",
                    serde_json::to_value(&final_status).unwrap_or(JsonValue::Null),
                );
                let _ = ch_thread.send(
                    "log.push",
                    serde_json::to_value(&log).unwrap_or(JsonValue::Null),
                );
            });
        });
    }

    // export.cancel
    {
        let st = Arc::clone(state);
        channel.handle("export.cancel", move |call: HostCall| {
            st.lock().export_cancel.store(true, Ordering::Relaxed);
            call.resolve(json!({ "cancelled": true }));
        });
    }

    // export.audioWav（混合 BGM + 打击音导出立体声 WAV，支持 A-B 区间）
    {
        let st = Arc::clone(state);
        channel.handle("export.audioWav", move |call: HostCall| {
            let Some(out_path) = call.data().get("outputPath").and_then(|v| v.as_str()).map(PathBuf::from)
            else {
                call.reject("missing outputPath");
                return;
            };
            let (prepared, bgm, sfx_dir, bgm_vol, sfx_vol, loop_range, dur) = {
                let g = st.lock();
                (
                    Arc::clone(&g.prepared_chart),
                    g.bgm_track.clone(),
                    g.settings.custom_sfx_dir.clone(),
                    g.settings.export.bgm_volume,
                    g.settings.export.sfx_volume,
                    g.loop_range,
                    g.duration_sec,
                )
            };
            let st_t = Arc::clone(&st);
            std::thread::spawn(move || {
                let (start, end) = loop_range.unwrap_or((0.0, dur));
                let span = (end - start).max(0.5);
                let sr = 44_100u32;
                let frames = (span * sr as f64).ceil() as usize;
                let mut mix = vec![0.0_f32; frames * 2];

                if let Some(track) = bgm {
                    let resampled = if track.sample_rate == sr {
                        (*track).clone()
                    } else {
                        track.resample(sr)
                    };
                    let start_f = (start * sr as f64).round() as usize;
                    let src_frames = resampled.frame_count();
                    for i in 0..frames {
                        let si = start_f + i;
                        if si < src_frames {
                            mix[i * 2] += resampled.samples[si * 2] * bgm_vol;
                            mix[i * 2 + 1] += resampled.samples[si * 2 + 1] * bgm_vol;
                        }
                    }
                }

                let bank = SfxBank::load_with_override(sr, sfx_dir.as_deref());
                for ev in build_sfx_events(&prepared.chart) {
                    if ev.time_sec < start || ev.time_sec > end {
                        continue;
                    }
                    let offset = ((ev.time_sec - start) * sr as f64).round() as usize;
                    let clip = bank.clip(ev.kind);
                    let clip_frames = clip.len() / 2;
                    let gain = ev.gain * sfx_vol;
                    for j in 0..clip_frames {
                        let di = offset + j;
                        if di >= frames {
                            break;
                        }
                        mix[di * 2] += clip[j * 2] * gain;
                        mix[di * 2 + 1] += clip[j * 2 + 1] * gain;
                    }
                }

                for s in &mut mix {
                    if s.abs() > 0.92 {
                        *s = s.tanh();
                    }
                }

                let out_track = AudioTrack {
                    sample_rate: sr,
                    samples: mix,
                };
                match write_wav_stereo_16(&out_path, &out_track) {
                    Ok(()) => {
                        let log = st_t
                            .lock()
                            .push_log("info", "wav", out_path.display().to_string());
                        call.resolve(json!({ "ok": true, "log": log }));
                    }
                    Err(e) => {
                        let log = st_t.lock().push_log("error", "wav", e.to_string());
                        call.resolve(json!({ "ok": false, "error": e.to_string(), "log": log }));
                    }
                }
            });
        });
    }

    // export.coverPng（渲染高清谱面帧或带难度条封面 PNG）
    {
        let st = Arc::clone(state);
        channel.handle("export.coverPng", move |call: HostCall| {
            let data = call.data();
            let Some(out_path) = data.get("outputPath").and_then(|v| v.as_str()).map(PathBuf::from)
            else {
                call.reject("missing outputPath");
                return;
            };
            let width = data.get("width").and_then(|v| v.as_u64()).unwrap_or(1280).clamp(512, 2560) as u32;
            let height = data.get("height").and_then(|v| v.as_u64()).unwrap_or(720).clamp(512, 2560) as u32;
            let time_sec = data
                .get("timeSec")
                .and_then(|v| v.as_f64())
                .unwrap_or_else(|| st.lock().audio_engine.position_sec());
            let (prepared, player_cfg, muri, bg) = {
                let g = st.lock();
                (
                    Arc::clone(&g.prepared_chart),
                    g.synced_player_config(),
                    if g.settings.player.show_muri_overlay {
                        Some(Arc::clone(&g.muri_report))
                    } else {
                        None
                    },
                    g.bg_image_cache.clone(),
                )
            };
            let st_t = Arc::clone(&st);
            std::thread::spawn(move || {
                let scene = evaluate_scene(&prepared, time_sec, &player_cfg, muri.as_deref(), None);
                let mut rgba = Vec::new();
                if let Some(mut gpu) = OffscreenGpuTarget::try_new(
                    width,
                    height,
                    player_cfg.skin_preset,
                    player_cfg.custom_skin_dir.as_deref(),
                ) {
                    if let Some(b) = bg.as_deref() {
                        gpu.set_background(Some(b));
                    }
                    gpu.render_to_rgba(&scene, &mut rgba);
                } else {
                    let atlas = SkinAtlas::load_cached(
                        player_cfg.skin_preset,
                        player_cfg.custom_skin_dir.as_deref(),
                    );
                    CpuChartRenderer::new(atlas).render_to_rgba(width, height, &scene, &mut rgba);
                }

                match save_rgba_png(&out_path, width, height, &rgba) {
                    Ok(()) => {
                        let log = st_t
                            .lock()
                            .push_log("info", "cover", out_path.display().to_string());
                        call.resolve(json!({ "ok": true, "path": out_path.display().to_string(), "log": log }));
                    }
                    Err(e) => {
                        let log = st_t.lock().push_log("error", "cover", e.clone());
                        call.resolve(json!({ "ok": false, "error": e, "log": log }));
                    }
                }
            });
        });
    }

    // media.run（FFmpeg 音视频实用工具：音频前补空白、格式转换、PV 压缩）
    {
        let st = Arc::clone(state);
        let ch = channel.clone();
        channel.handle("media.run", move |call: HostCall| {
            let data = call.data();
            let op = data.get("op").and_then(|v| v.as_str()).unwrap_or("").to_owned();
            let input = data.get("inputPath").and_then(|v| v.as_str()).map(PathBuf::from);
            let output = data.get("outputPath").and_then(|v| v.as_str()).map(PathBuf::from);
            let seconds = data.get("seconds").and_then(|v| v.as_f64()).unwrap_or(2.0).clamp(0.1, 30.0);
            let adjust_offset = data.get("adjustOffset").and_then(|v| v.as_bool()).unwrap_or(true);

            let (ffmpeg_bin, fallback_bgm) = {
                let g = st.lock();
                (g.settings.export.ffmpeg_bin.clone(), g.bgm_path.clone())
            };
            let Some(in_path) = input.or(fallback_bgm) else {
                call.reject("未选择输入媒体文件");
                return;
            };
            let Some(out_path) = output else {
                call.reject("未选择输出路径");
                return;
            };

            let st_t = Arc::clone(&st);
            let ch_t = ch.clone();
            std::thread::spawn(move || {
                let mut cmd = Command::new(&ffmpeg_bin);
                cmd.arg("-y").arg("-v").arg("error");
                match op.as_str() {
                    "prependBlank" => {
                        let ms = (seconds * 1000.0).round() as u64;
                        cmd.args(["-i"])
                            .arg(&in_path)
                            .args(["-af", &format!("adelay={ms}|{ms}")])
                            .arg(&out_path);
                    }
                    "convertAudio" => {
                        cmd.args(["-i"]).arg(&in_path).arg(&out_path);
                    }
                    "compressPv" => {
                        cmd.args(["-i"])
                            .arg(&in_path)
                            .args([
                                "-vf",
                                "scale='min(1280,iw)':-2",
                                "-c:v",
                                "libx264",
                                "-crf",
                                "24",
                                "-preset",
                                "medium",
                                "-an",
                                "-movflags",
                                "+faststart",
                            ])
                            .arg(&out_path);
                    }
                    _ => {
                        call.reject("unknown media tool op");
                        return;
                    }
                }

                match cmd.output() {
                    Ok(out) if out.status.success() => {
                        let mut updated_snap = None;
                        if op == "prependBlank" && adjust_offset {
                            let mut g = st_t.lock();
                            g.document.first_offset_sec += seconds;
                            g.dirty = true;
                            g.reparse_fast(false);
                            updated_snap = Some(g.chart_snapshot());
                        }
                        if op == "prependBlank" || op == "convertAudio" {
                            spawn_bgm_loader(Arc::clone(&st_t), ch_t.clone(), out_path.clone(), None);
                        }
                        let log = st_t
                            .lock()
                            .push_log("info", "media", format!("{op} -> {}", out_path.display()));
                        call.resolve(json!({
                            "ok": true,
                            "outputPath": out_path.display().to_string(),
                            "snapshot": updated_snap,
                            "log": log,
                        }));
                    }
                    Ok(out) => {
                        let msg = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                        let err = if msg.is_empty() {
                            "FFmpeg 执行失败".to_owned()
                        } else {
                            msg
                        };
                        let log = st_t.lock().push_log("error", "media", err.clone());
                        call.resolve(json!({ "ok": false, "error": err, "log": log }));
                    }
                    Err(e) => {
                        let err = format!("无法启动 FFmpeg: {e}");
                        let log = st_t.lock().push_log("error", "media", err.clone());
                        call.resolve(json!({ "ok": false, "error": err, "log": log }));
                    }
                }
            });
        });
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
    byte_off
}

fn open_external_url(url: &str) -> bool {
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let status = Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let status = Command::new("xdg-open").arg(url).spawn();
    status.is_ok()
}

fn build_timeline_meta(text: &str, chart: &Chart) -> TimelineMetaDto {
    let bpm_points = chart
        .bpm_changes
        .iter()
        .map(|b| [b.time_sec, b.bpm])
        .collect();

    // 提取轻量时间轴音符刻度（同毫秒保留最高优先级类型：Break > Slide > Hold > Touch > Tap）
    let mut note_ticks: Vec<[f32; 2]> = Vec::with_capacity(chart.notes.len().min(2048));
    let mut last_bucket: i64 = -1;
    for n in &chart.notes {
        if n.is_fake || n.is_mine || n.kind == NoteKind::NoiseZone {
            continue;
        }
        let kind_id = if n.is_break {
            4.0_f32
        } else {
            match n.kind {
                NoteKind::Tap => 0.0,
                NoteKind::Hold => 1.0,
                NoteKind::Slide => 2.0,
                NoteKind::Touch | NoteKind::TouchHold => 3.0,
                NoteKind::NoiseZone => 0.0,
            }
        };
        let bucket = (n.time_sec * 40.0).round() as i64;
        if bucket == last_bucket
            && let Some(prev) = note_ticks.last_mut()
        {
            if kind_id > prev[1] {
                prev[1] = kind_id;
            }
            continue;
        }
        last_bucket = bucket;
        note_ticks.push([n.time_sec as f32, kind_id]);
    }

    TimelineMetaDto {
        bpm_points,
        note_ticks,
        follow_spans: collect_follow_spans(text, chart),
        first_offset_sec: chart.first_offset_sec,
    }
}

fn build_editor_diagnostics(
    syntax: &[mapperdx_simai::Diagnostic],
    chart: &Chart,
    muri: &MuriReport,
) -> Vec<DiagnosticDto> {
    let mut out = Vec::with_capacity(syntax.len() + muri.diagnostics.len());
    for d in syntax {
        out.push(DiagnosticDto {
            line: d.span.line.saturating_sub(1) as u32,
            col: d.span.col.saturating_sub(1) as u32,
            len: d.span.byte_end.saturating_sub(d.span.byte_start).clamp(1, 32) as u32,
            time_sec: cursor_to_time(chart, d.span.byte_start),
            severity: match d.severity {
                DiagnosticSeverity::Error => "error",
                DiagnosticSeverity::Warning => "warning",
                DiagnosticSeverity::Info => "info",
            },
            source: "simai",
            message: d.message.clone(),
        });
    }
    for md in &muri.diagnostics {
        out.push(DiagnosticDto {
            line: md.span.line.saturating_sub(1) as u32,
            col: md.span.col.saturating_sub(1) as u32,
            len: md.span.byte_end.saturating_sub(md.span.byte_start).clamp(1, 16) as u32,
            time_sec: md.time_sec,
            severity: match md.level {
                MuriAlertLevel::Muri => "error",
                MuriAlertLevel::Warning => "warning",
            },
            source: "muri",
            message: format!("[{}] {}", md.kind.label_zh(), md.detail),
        });
    }
    out
}

fn build_muri_dto(report: &MuriReport) -> MuriReportDto {
    MuriReportDto {
        summary: MuriSummaryDto {
            muri_count: report.summary.muri_count,
            warning_count: report.summary.warning_count,
            overlap: report.summary.overlap,
            tap_on_slide: report.summary.tap_on_slide,
            slide_head_tap: report.summary.slide_head_tap,
            slide_too_fast: report.summary.slide_too_fast,
            multi_touch: report.summary.multi_touch,
        },
        items: report
            .diagnostics
            .iter()
            .map(|d| MuriItemDto {
                time_sec: d.time_sec,
                line: d.span.line as u32,
                col: d.span.col as u32,
                level: match d.level {
                    MuriAlertLevel::Muri => "muri",
                    MuriAlertLevel::Warning => "warning",
                },
                kind: match d.kind {
                    mapperdx_muri::MuriKind::Overlap => "overlap",
                    mapperdx_muri::MuriKind::TapOnSlide => "tapOnSlide",
                    mapperdx_muri::MuriKind::SlideHeadTap => "slideHeadTap",
                    mapperdx_muri::MuriKind::SlideTooFast => "slideTooFast",
                    mapperdx_muri::MuriKind::MultiTouch => "multiTouch",
                },
                detail: d.detail.clone(),
            })
            .collect(),
    }
}

fn downsample_waveform(wf: &WaveformData) -> WaveformDto {
    let total = wf.peaks.len();
    if total == 0 {
        return WaveformDto {
            duration_sec: wf.duration_sec,
            peaks: Vec::new(),
        };
    }
    let buckets = total.min(MAX_WAVEFORM_BUCKETS);
    let mut peaks = Vec::with_capacity(buckets);
    for b in 0..buckets {
        let i0 = (b * total) / buckets;
        let i1 = (((b + 1) * total) / buckets).max(i0 + 1).min(total);
        let mut mn = 1.0_f32;
        let mut mx = -1.0_f32;
        let mut rms_sum = 0.0_f32;
        for idx in i0..i1 {
            let (p_min, p_max) = wf.peaks[idx];
            mn = mn.min(p_min);
            mx = mx.max(p_max);
            rms_sum += wf.rms.get(idx).copied().unwrap_or(0.0);
        }
        peaks.push([mn, mx, rms_sum / (i1 - i0) as f32]);
    }
    WaveformDto {
        duration_sec: wf.duration_sec,
        peaks,
    }
}

/// 扫描目录下全部包含 `maidata.txt` 的谱面工程（仅读取每文件前 4KB 头部字段，百首曲目毫秒级完成）。
fn scan_chart_library(root: &Path) -> Vec<LibraryItemDto> {
    let mut dirs_to_check = Vec::new();
    if root.join("maidata.txt").is_file() {
        dirs_to_check.push(root.to_path_buf());
    }
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if p.join("maidata.txt").is_file() {
                    dirs_to_check.push(p);
                } else if let Ok(sub) = std::fs::read_dir(&p) {
                    for s in sub.flatten() {
                        let sp = s.path();
                        if sp.is_dir() && sp.join("maidata.txt").is_file() {
                            dirs_to_check.push(sp);
                        }
                    }
                }
            }
        }
    }

    let mut items = Vec::with_capacity(dirs_to_check.len());
    let mut buf = vec![0u8; 4096];
    for dir in dirs_to_check {
        let maidata = dir.join("maidata.txt");
        let Ok(mut f) = std::fs::File::open(&maidata) else {
            continue;
        };
        let n = f.read(&mut buf).unwrap_or(0);
        let head = String::from_utf8_lossy(&buf[..n]);
        let mut title = String::new();
        let mut artist = String::new();
        let mut bpm = String::new();
        let mut levels = Vec::new();

        for line in head.lines() {
            let l = line.trim_start_matches('\u{feff}').trim();
            if let Some(v) = l.strip_prefix("&title=") {
                title = v.trim().to_owned();
            } else if let Some(v) = l.strip_prefix("&artist=") {
                artist = v.trim().to_owned();
            } else if let Some(v) = l.strip_prefix("&wholebpm=") {
                bpm = v.trim().to_owned();
            } else if let Some(rest) = l.strip_prefix("&lv_")
                && let Some((_, lv)) = rest.split_once('=')
            {
                let t = lv.trim();
                if !t.is_empty() {
                    levels.push(t.to_owned());
                }
            } else if l.starts_with("&inote_") {
                break;
            }
        }

        let folder = dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if title.is_empty() {
            title = folder.clone();
        }
        let media = discover_chart_media(&dir);
        items.push(LibraryItemDto {
            path: maidata.display().to_string(),
            folder,
            title,
            artist,
            bpm,
            levels,
            has_audio: media.bgm.is_some(),
            has_cover: media.bg_image.is_some(),
        });
    }
    items.sort_by_key(|a| a.title.to_lowercase());
    items
}

/// 零依赖标准 ZIP 打包器（STORE 无压缩存储，兼容全部平台解压与 Majdata / maimai 模拟器）。
fn write_chart_zip(
    out_path: &Path,
    maidata_bytes: &[u8],
    bgm: Option<&Path>,
    cover: Option<&Path>,
    pv: Option<&Path>,
) -> Result<usize, String> {
    let mut files: Vec<(String, Vec<u8>)> = vec![("maidata.txt".to_owned(), maidata_bytes.to_vec())];
    for opt in [bgm, cover, pv].into_iter().flatten() {
        if let Some(name) = opt.file_name().map(|s| s.to_string_lossy().into_owned())
            && let Ok(bytes) = std::fs::read(opt)
        {
            files.push((name, bytes));
        }
    }

    let mut f = std::fs::File::create(out_path).map_err(|e| format!("创建 ZIP 失败: {e}"))?;
    let mut central = Vec::new();
    let mut offset: u32 = 0;

    for (name, data) in &files {
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let name_bytes = name.as_bytes();
        let name_len = name_bytes.len() as u16;

        // Local file header
        let mut lh = Vec::with_capacity(30 + name_bytes.len());
        lh.extend_from_slice(&0x04034b50u32.to_le_bytes());
        lh.extend_from_slice(&20u16.to_le_bytes()); // version
        lh.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        lh.extend_from_slice(&0u16.to_le_bytes()); // STORE
        lh.extend_from_slice(&0u32.to_le_bytes()); // mod time/date
        lh.extend_from_slice(&crc.to_le_bytes());
        lh.extend_from_slice(&size.to_le_bytes());
        lh.extend_from_slice(&size.to_le_bytes());
        lh.extend_from_slice(&name_len.to_le_bytes());
        lh.extend_from_slice(&0u16.to_le_bytes());
        lh.extend_from_slice(name_bytes);

        f.write_all(&lh).map_err(|e| e.to_string())?;
        f.write_all(data).map_err(|e| e.to_string())?;

        // Central directory header
        central.extend_from_slice(&0x02014b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);

        offset = offset.saturating_add(lh.len() as u32 + size);
    }

    let cd_size = central.len() as u32;
    let count = files.len() as u16;
    f.write_all(&central).map_err(|e| e.to_string())?;

    // End of central directory
    let mut eocd = Vec::with_capacity(22);
    eocd.extend_from_slice(&0x06054b50u32.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&cd_size.to_le_bytes());
    eocd.extend_from_slice(&offset.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    f.write_all(&eocd).map_err(|e| e.to_string())?;

    Ok(files.len())
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}
