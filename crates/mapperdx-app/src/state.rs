//! 应用全局响应式状态存储与业务动作编排（零重复实现，单一数据源）。

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mapperdx_audio::{
    AudioEngine, AudioTrack, SfxBank, WaveformData, build_sfx_events, compute_waveform,
    decode_audio_file,
};
use mapperdx_export::{
    EncoderProbeResult, ExportProgress, VideoExportConfig, export_chart_video, probe_ffmpeg,
};
use mapperdx_muri::{MuriAlertLevel, MuriReport, analyze_muri};
use mapperdx_player::{PreparedChart, load_rgba_image};
use mapperdx_simai::{
    ChartStats, Diagnostic, DiagnosticSeverity, Difficulty, MaidataDocument, MirrorAxis,
    ParseOptions, compute_stats, cursor_to_time, format_chart_beats, mirror_chart_text,
    parse_chart, rotate_chart_text, strip_alpha_syntax,
};
use nsh_base::editor::{
    EditorDiagnostic, EditorDiagnosticSeverity, EditorPosition, EditorRange,
};
use nsh_core::prelude::*;
use parking_lot::Mutex;

use crate::gpu_player::PlayerRenderShared;
use crate::settings::AppSettings;
use crate::theme::{UiPalette, apply_nsh_theme, palette_by_id};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarSection {
    Explorer,
    Metadata,
    Diagnostics,
    Tools,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Timeline,
    Logs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightBottomTab {
    Stats,
    Muri,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Player,
    Audio,
    Muri,
    Export,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub id: u64,
    pub level: LogLevel,
    pub tag: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExportUiStatus {
    Idle,
    Running {
        rendered: u64,
        total: u64,
        fps: f64,
        stage: String,
        encoder: String,
    },
    Done {
        output_path: PathBuf,
        elapsed_sec: f64,
        encoder: String,
        hw: bool,
    },
    Failed(String),
}

/// 按指针地址判等的轻量 `Arc` 包装器，满足 `nsh_core::Signal` 的 `PartialEq` 约束。
#[derive(Debug)]
pub struct PtrEq<T>(pub Arc<T>);

impl<T> Clone for PtrEq<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> PartialEq for PtrEq<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> std::ops::Deref for PtrEq<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Debug)]
pub struct RcPtrEq<T>(pub Rc<T>);

impl<T> Clone for RcPtrEq<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> PartialEq for RcPtrEq<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> std::ops::Deref for RcPtrEq<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// 跨线程同步的后台任务输出（视频导出进度、音频解码完成）。
struct AsyncInbox {
    export_status: Option<ExportUiStatus>,
    export_log: Option<(LogLevel, &'static str, String)>,
}

/// 应用全局响应式上下文句柄（`Clone + Copy`，可直接捕获到所有 NSH 组件与回调中）。
#[derive(Clone, Copy)]
pub struct AppStore {
    pub document: Signal<MaidataDocument>,
    pub maidata_path: Signal<Option<PathBuf>>,
    pub bgm_path: Signal<Option<PathBuf>>,
    pub dirty: Signal<bool>,
    pub active_difficulty: Signal<Difficulty>,
    pub chart_text: Signal<String>,
    pub prepared_chart: Signal<PtrEq<PreparedChart>>,
    pub diagnostics: Signal<Vec<Diagnostic>>,
    pub stats: Signal<ChartStats>,
    pub muri_report: Signal<Arc<MuriReport>>,
    pub waveform: Signal<Option<PtrEq<WaveformData>>>,
    pub settings: Signal<AppSettings>,

    pub playhead_sec: Signal<f64>,
    pub is_playing: Signal<bool>,
    pub duration_sec: Signal<f64>,
    pub loop_range: Signal<Option<(f64, f64)>>,
    pub timeline_zoom: Signal<f32>,
    pub cursor_line: Signal<u32>,
    pub cursor_col: Signal<u32>,
    pub cursor_time_sec: Signal<f64>,

    pub show_sidebar: Signal<bool>,
    pub sidebar_section: Signal<SidebarSection>,
    pub show_bottom: Signal<bool>,
    pub show_right_bottom: Signal<bool>,
    pub bottom_tab: Signal<BottomTab>,
    pub right_bottom_tab: Signal<RightBottomTab>,
    pub settings_open: Signal<bool>,
    pub export_modal_open: Signal<bool>,
    pub settings_tab: Signal<SettingsTab>,
    pub logs: Signal<Vec<LogEntry>>,
    pub next_log_id: Signal<u64>,

    pub encoder_probe: Signal<EncoderProbeResult>,
    pub export_status: Signal<ExportUiStatus>,

    /// 供 `nsh-gpu` 渲染线程与音频引擎共享的句柄
    pub render_shared: Signal<PtrEq<Mutex<PlayerRenderShared>>>,
    audio_engine: Signal<RcPtrEq<Mutex<AudioEngine>>>,
    bgm_track: Signal<Option<PtrEq<AudioTrack>>>,
    export_cancel: Signal<PtrEq<AtomicBool>>,
    async_inbox: Signal<PtrEq<Mutex<AsyncInbox>>>,
}

impl AppStore {
    pub fn init() -> Self {
        let settings = AppSettings::load();
        apply_nsh_theme(&settings.theme_id);
        let doc = MaidataDocument::sample();
        let diff = doc.first_non_empty_difficulty();
        let initial_text = doc.slot(diff).chart_text.clone();
        let parse_out = parse_chart(
            &initial_text,
            ParseOptions {
                enable_alpha: settings.enable_alpha_syntax,
                first_offset_sec: doc.first_offset_sec,
                default_bpm: doc.whole_bpm.unwrap_or(120.0),
            },
        );
        let stats = compute_stats(&parse_out.chart, 1.0);
        let muri = if settings.auto_muri_analysis && !settings.enable_alpha_syntax {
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
        let engine_rc = Rc::new(Mutex::new(engine));

        let mut init_player_cfg = settings.player.clone();
        if settings.enable_alpha_syntax {
            init_player_cfg.show_muri_overlay = false;
        }

        let render_shared = Arc::new(Mutex::new(PlayerRenderShared {
            prepared: Arc::clone(&prepared),
            player_config: init_player_cfg,
            muri_report: if settings.enable_alpha_syntax {
                None
            } else {
                Some(Arc::clone(&muri))
            },
            bg_image: None,
            chart_dir: None,
            is_playing: false,
            clock_fn: Arc::new(move || clock_for_gpu.position_sec()),
            waker: None,
            first_frame_rendered: Arc::new(AtomicBool::new(false)),
        }));

        let probe = probe_ffmpeg(&settings.export.ffmpeg_bin);
        let init_logs = vec![
            LogEntry {
                id: 1,
                level: LogLevel::Info,
                tag: "系统",
                message: format!(
                    "MapperDX 已启动 | FFmpeg: {}（探测到 {} 个编码器）| Alpha 语法: {}",
                    if probe.ffmpeg_available { "就绪" } else { "未找到" },
                    probe.encoders.len(),
                    if settings.enable_alpha_syntax { "开启" } else { "关闭" },
                ),
            },
            LogEntry {
                id: 2,
                level: LogLevel::Info,
                tag: "谱面",
                message: format!(
                    "已加载示例谱面 {} [{}]，共 {} 物量",
                    doc.title,
                    diff.label(),
                    stats.total_notes
                ),
            },
        ];

        let store = Self {
            document: signal(doc),
            maidata_path: signal(None),
            bgm_path: signal(None),
            dirty: signal(false),
            active_difficulty: signal(diff),
            chart_text: signal(initial_text),
            prepared_chart: signal(PtrEq(prepared)),
            diagnostics: signal(parse_out.diagnostics),
            stats: signal(stats),
            muri_report: signal(muri),
            waveform: signal(None),
            settings: signal(settings),

            playhead_sec: signal(0.0),
            is_playing: signal(false),
            duration_sec: signal(duration),
            loop_range: signal(None),
            timeline_zoom: signal(1.0),
            cursor_line: signal(1),
            cursor_col: signal(1),
            cursor_time_sec: signal(0.0),

            show_sidebar: signal(true),
            sidebar_section: signal(SidebarSection::Explorer),
            show_bottom: signal(true),
            show_right_bottom: signal(true),
            bottom_tab: signal(BottomTab::Timeline),
            right_bottom_tab: signal(RightBottomTab::Stats),
            settings_open: signal(false),
            export_modal_open: signal(false),
            settings_tab: signal(SettingsTab::General),
            logs: signal(init_logs),
            next_log_id: signal(3),

            encoder_probe: signal(probe),
            export_status: signal(ExportUiStatus::Idle),

            render_shared: signal(PtrEq(render_shared)),
            audio_engine: signal(RcPtrEq(engine_rc)),
            bgm_track: signal(None),
            export_cancel: signal(PtrEq(Arc::new(AtomicBool::new(false)))),
            async_inbox: signal(PtrEq(Arc::new(Mutex::new(AsyncInbox {
                export_status: None,
                export_log: None,
            })))),
        };

        // 20Hz 轻量级 UI 轮询：GPU 播放器通过无锁原子时钟独立全速渲染，主线程仅轻量同步进度条与后台导出状态
        let s = store;
        let startup_polls = Rc::new(std::cell::Cell::new(0u16));
        nsh_core::element::set_interval(Duration::from_millis(50), move || {
            // 启动阶段确保窗口 mapped 且图集就绪后立即唤醒 GpuView 首帧上屏（无需用户点击，首帧上屏后自动停止）
            let p = startup_polls.get();
            if p < 200 {
                let rs = s.render_shared.get_untracked();
                let g = rs.lock();
                if !g.first_frame_rendered.load(Ordering::Acquire) {
                    startup_polls.set(p + 1);
                    g.wake();
                } else {
                    startup_polls.set(200);
                }
            }

            let (pos, playing) = {
                let eng = s.audio_engine.get_untracked();
                let guard = eng.lock();
                (guard.position_sec(), guard.is_playing())
            };
            if (s.playhead_sec.get_untracked() - pos).abs() > 0.012 {
                s.playhead_sec.set(pos);
            }
            if s.is_playing.get_untracked() != playing {
                s.is_playing.set(playing);
                let rs = s.render_shared.get_untracked();
                let mut g = rs.lock();
                g.is_playing = playing;
                g.wake();
            }
            // 拉取后台视频导出任务状态
            let inbox = s.async_inbox.get_untracked();
            let mut g = inbox.lock();
            if let Some(st) = g.export_status.take() {
                s.export_status.set(st);
            }
            if let Some((lvl, tag, msg)) = g.export_log.take() {
                drop(g);
                s.push_log(lvl, tag, msg);
            }
        });

        store
    }

    pub fn palette(&self) -> UiPalette {
        let id = self.settings.with(|s| s.theme_id.clone());
        palette_by_id(&id)
    }

    pub fn push_log(&self, level: LogLevel, tag: &'static str, message: impl Into<String>) {
        let id = self.next_log_id.get_untracked();
        self.next_log_id.set(id + 1);
        let entry = LogEntry {
            id,
            level,
            tag,
            message: message.into(),
        };
        self.logs.update(|list| {
            list.push(entry);
            if list.len() > 200 {
                let excess = list.len() - 200;
                list.drain(0..excess);
            }
        });
    }

    /// 谱面文本更新后重新解析、计算统计与无理，并同步刷新播放器与打击音时间轴。
    pub fn update_chart_text(&self, new_text: String) {
        self.chart_text.set(new_text.clone());
        let diff = self.active_difficulty.get_untracked();
        self.document.update(|doc| {
            doc.slot_mut(diff).chart_text = new_text.clone();
        });
        self.dirty.set(true);
        self.reparse_current_chart();
    }

    pub fn reparse_current_chart(&self) {
        let text = self.chart_text.get_untracked();
        let doc = self.document.get_untracked();
        let cfg = self.settings.get_untracked();

        let out = parse_chart(
            &text,
            ParseOptions {
                enable_alpha: cfg.enable_alpha_syntax,
                first_offset_sec: doc.first_offset_sec,
                default_bpm: doc.whole_bpm.unwrap_or(120.0),
            },
        );
        let stats = compute_stats(&out.chart, 1.0);
        let muri = if cfg.auto_muri_analysis && !cfg.enable_alpha_syntax {
            Arc::new(analyze_muri(&out.chart, &cfg.muri))
        } else {
            Arc::new(MuriReport::default())
        };
        let chart_dur = out.chart.duration_sec.max(4.0);
        let sfx = Arc::new(build_sfx_events(&out.chart));
        let prepared = Arc::new(PreparedChart::new(out.chart));

        self.diagnostics.set(out.diagnostics);
        self.stats.set(stats);
        self.muri_report.set(Arc::clone(&muri));
        self.prepared_chart.set(PtrEq(Arc::clone(&prepared)));

        {
            let eng = self.audio_engine.get_untracked();
            let guard = eng.lock();
            guard.set_chart_duration(chart_dur);
            guard.set_sfx_events(sfx);
            self.duration_sec.set(guard.duration_sec());
        }
        {
            let rs = self.render_shared.get_untracked();
            let mut g = rs.lock();
            g.prepared = prepared;
            g.player_config = cfg.player.clone();
            if cfg.enable_alpha_syntax {
                g.player_config.show_muri_overlay = false;
                g.muri_report = None;
            } else {
                g.muri_report = Some(muri);
            }
            g.wake();
        }
    }

    pub fn run_muri_now(&self) {
        if self.settings.with_untracked(|s| s.enable_alpha_syntax) {
            self.muri_report.set(Arc::new(MuriReport::default()));
            {
                let rs = self.render_shared.get_untracked();
                let mut g = rs.lock();
                g.muri_report = None;
                g.player_config.show_muri_overlay = false;
                g.wake();
            }
            self.push_log(
                LogLevel::Info,
                "无理",
                "当前处于 Alpha 扩展语法模式，无理检测已自动禁用",
            );
            return;
        }
        let prepared = self.prepared_chart.get_untracked();
        let muri_cfg = self.settings.with_untracked(|s| s.muri.clone());
        let report = Arc::new(analyze_muri(&prepared.chart, &muri_cfg));
        let summary = report.summary.clone();
        self.muri_report.set(Arc::clone(&report));
        {
            let rs = self.render_shared.get_untracked();
            let mut g = rs.lock();
            g.muri_report = Some(report);
            g.wake();
        }
        self.right_bottom_tab.set(RightBottomTab::Muri);
        self.push_log(
            if summary.muri_count > 0 {
                LogLevel::Warn
            } else {
                LogLevel::Info
            },
            "无理",
            format!(
                "检测完成：无理 {} / 警告 {}（叠键 {} 撞尾 {} 外键 {} 内屏 {} 多押 {}）",
                summary.muri_count,
                summary.warning_count,
                summary.overlap,
                summary.tap_on_slide,
                summary.slide_head_tap,
                summary.slide_too_fast,
                summary.multi_touch
            ),
        );
    }

    pub fn set_difficulty(&self, diff: Difficulty) {
        self.active_difficulty.set(diff);
        let text = self
            .document
            .with_untracked(|d| d.slot(diff).chart_text.clone());
        self.chart_text.set(text);
        self.reparse_current_chart();
        self.push_log(LogLevel::Info, "难度", format!("切换难度至 {}", diff.label()));
    }

    pub fn new_project(&self) {
        let doc = MaidataDocument::sample();
        let diff = doc.first_non_empty_difficulty();
        let text = doc.slot(diff).chart_text.clone();
        self.document.set(doc);
        self.maidata_path.set(None);
        self.bgm_path.set(None);
        self.bgm_track.set(None);
        self.waveform.set(None);
        self.audio_engine.get_untracked().lock().clear_bgm();
        self.active_difficulty.set(diff);
        self.chart_text.set(text);
        self.dirty.set(false);
        self.reparse_current_chart();
        self.seek(0.0);
        self.push_log(LogLevel::Info, "工程", "已新建空白示例工程");
    }

    pub fn open_maidata_path(&self, path: PathBuf) {
        match MaidataDocument::load_from_path(&path) {
            Ok(doc) => {
                let diff = doc.first_non_empty_difficulty();
                let text = doc.slot(diff).chart_text.clone();
                let title = doc.title.clone();
                self.document.set(doc);
                self.maidata_path.set(Some(path.clone()));
                self.active_difficulty.set(diff);
                self.chart_text.set(text);
                self.dirty.set(false);
                self.reparse_current_chart();
                self.seek(0.0);
                self.push_log(
                    LogLevel::Info,
                    "文件",
                    format!("已打开谱面 {} [{}]", title, diff.label()),
                );

                // 自动尝试探测同目录下的 track.* 背景音频与 bg.* 曲目封面
                if let Some(dir) = path.parent() {
                    {
                        let rs = self.render_shared.get_untracked();
                        rs.lock().chart_dir = Some(dir.to_path_buf());
                    }
                    for name in ["track.mp3", "track.ogg", "track.wav", "track.flac"] {
                        let cand = dir.join(name);
                        if cand.is_file() {
                            self.load_bgm_path(cand);
                            break;
                        }
                    }
                    for name in ["bg.jpg", "bg.png", "bg.jpeg", "bg.webp"] {
                        let cand = dir.join(name);
                        if cand.is_file() {
                            self.load_bg_image_path(cand);
                            break;
                        }
                    }
                }
            }
            Err(e) => {
                self.push_log(LogLevel::Error, "文件", format!("打开谱面失败: {e}"));
            }
        }
    }

    pub fn save_maidata_to(&self, path: PathBuf) {
        let doc = self.document.get_untracked();
        match doc.save_to_path(&path) {
            Ok(()) => {
                self.maidata_path.set(Some(path));
                self.dirty.set(false);
                self.push_log(LogLevel::Info, "文件", "谱面已保存");
            }
            Err(e) => {
                self.push_log(LogLevel::Error, "文件", format!("保存失败: {e}"));
            }
        }
    }

    pub fn load_bg_image_path(&self, path: PathBuf) {
        match load_rgba_image(&path) {
            Ok(img) => {
                let id = self.next_log_id.get_untracked() + 1000;
                {
                    let rs = self.render_shared.get_untracked();
                    let mut g = rs.lock();
                    g.bg_image = Some((id, Arc::new(img)));
                    g.wake();
                }
                self.push_log(
                    LogLevel::Info,
                    "封面",
                    format!(
                        "已加载曲目封面 {}",
                        path.file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    ),
                );
            }
            Err(e) => {
                self.push_log(LogLevel::Warn, "封面", format!("加载背景封面失败: {e}"));
            }
        }
    }

    pub fn load_bgm_path(&self, path: PathBuf) {
        match decode_audio_file(&path) {
            Ok(track) => {
                let dur = track.duration_sec();
                let wf = Arc::new(compute_waveform(&track, 250.0));
                let track_arc = Arc::new(track);
                self.bgm_path.set(Some(path.clone()));
                self.bgm_track.set(Some(PtrEq(Arc::clone(&track_arc))));
                self.waveform.set(Some(PtrEq(wf)));
                {
                    let eng = self.audio_engine.get_untracked();
                    let guard = eng.lock();
                    guard.load_bgm(track_arc);
                    self.duration_sec.set(guard.duration_sec());
                }
                self.push_log(
                    LogLevel::Info,
                    "音频",
                    format!(
                        "已加载音频 {}（时长 {:.2}s）并生成波形图",
                        path.file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        dur
                    ),
                );
            }
            Err(e) => {
                self.push_log(LogLevel::Error, "音频", format!("音频解码失败: {e}"));
            }
        }
    }

    pub fn toggle_play(&self) {
        let playing = self.audio_engine.get_untracked().lock().toggle_play();
        self.is_playing.set(playing);
        let rs = self.render_shared.get_untracked();
        let mut g = rs.lock();
        g.is_playing = playing;
        g.wake();
    }

    pub fn stop_play(&self) {
        let eng = self.audio_engine.get_untracked();
        let guard = eng.lock();
        guard.stop();
        let pos = guard.position_sec();
        drop(guard);
        self.is_playing.set(false);
        self.playhead_sec.set(pos);
        let rs = self.render_shared.get_untracked();
        let mut g = rs.lock();
        g.is_playing = false;
        g.wake();
    }

    pub fn seek(&self, sec: f64) {
        let clamped = sec.clamp(0.0, self.duration_sec.get_untracked().max(0.1));
        self.audio_engine.get_untracked().lock().seek(clamped);
        self.playhead_sec.set(clamped);
        self.render_shared.get_untracked().lock().wake();
    }

    pub fn step_time(&self, delta_sec: f64) {
        let cur = self.playhead_sec.get_untracked();
        self.seek(cur + delta_sec);
    }

    pub fn update_cursor(&self, line_0: u32, col_0: u32) {
        self.cursor_line.set(line_0 + 1);
        self.cursor_col.set(col_0 + 1);
        let text = self.chart_text.get_untracked();
        let mut byte_off = 0usize;
        for (idx, line) in text.split('\n').enumerate() {
            if idx == line_0 as usize {
                let col_bytes = line
                    .char_indices()
                    .nth(col_0 as usize)
                    .map(|(b, _)| b)
                    .unwrap_or(line.len());
                byte_off += col_bytes;
                break;
            }
            byte_off += line.len() + 1;
        }
        let t = cursor_to_time(&self.prepared_chart.get_untracked().chart, byte_off);
        self.cursor_time_sec.set(t);
    }

    pub fn apply_mirror(&self, axis: MirrorAxis) {
        let cur = self.chart_text.get_untracked();
        let next = mirror_chart_text(&cur, axis);
        self.update_chart_text(next);
        self.push_log(LogLevel::Info, "变换", format!("已执行盘面镜像: {axis:?}"));
    }

    pub fn apply_rotate(&self, steps: i32) {
        let cur = self.chart_text.get_untracked();
        let next = rotate_chart_text(&cur, steps);
        self.update_chart_text(next);
        self.push_log(
            LogLevel::Info,
            "变换",
            format!("已旋转盘面 {:+} 键位", steps),
        );
    }

    pub fn apply_format_beats(&self) {
        let cur = self.chart_text.get_untracked();
        let next = format_chart_beats(&cur);
        self.update_chart_text(next);
        self.push_log(LogLevel::Info, "排版", "已按小节规整谱面排版");
    }

    pub fn apply_strip_alpha(&self) {
        let cur = self.chart_text.get_untracked();
        let next = strip_alpha_syntax(&cur);
        self.update_chart_text(next);
        self.push_log(LogLevel::Info, "Alpha", "已剥离 Alpha 扩展语法，保留纯净 Simai");
    }

    pub fn append_snippet(&self, snippet: &str) {
        let mut cur = self.chart_text.get_untracked();
        if !cur.ends_with('\n') && !cur.is_empty() {
            cur.push('\n');
        }
        cur.push_str(snippet);
        cur.push('\n');
        self.update_chart_text(cur);
    }

    pub fn update_settings(&self, mutate: impl FnOnce(&mut AppSettings)) {
        let prev_theme = self.settings.with_untracked(|s| s.theme_id.clone());
        self.settings.update(mutate);
        let cfg = self.settings.get_untracked();
        if cfg.theme_id != prev_theme {
            apply_nsh_theme(&cfg.theme_id);
        }

        // 同步到播放器共享状态与音频引擎
        {
            let rs = self.render_shared.get_untracked();
            let mut g = rs.lock();
            let mut player_cfg = cfg.player.clone();
            if cfg.enable_alpha_syntax {
                player_cfg.show_muri_overlay = false;
                g.muri_report = None;
            }
            g.player_config = player_cfg;
            g.wake();
        }
        {
            let eng = self.audio_engine.get_untracked();
            let guard = eng.lock();
            guard.set_settings(cfg.audio.clone());
        }
        if let Err(e) = cfg.save() {
            self.push_log(LogLevel::Warn, "设置", format!("保存配置失败: {e}"));
        }
    }

    pub fn toggle_alpha_syntax(&self) {
        let mut enabled = false;
        self.update_settings(|s| {
            s.enable_alpha_syntax = !s.enable_alpha_syntax;
            s.player.enable_alpha_effects = s.enable_alpha_syntax;
            if s.enable_alpha_syntax {
                s.player.show_muri_overlay = false;
            }
            enabled = s.enable_alpha_syntax;
        });
        self.reparse_current_chart();
        self.push_log(
            LogLevel::Info,
            "Alpha",
            if enabled {
                "已开启 Alpha 扩展语法解析与特效预览（无理检测已自动禁用）"
            } else {
                "已关闭 Alpha 扩展语法（恢复标准 Simai 与无理检测）"
            },
        );
    }

    pub fn toggle_muri_overlay(&self) {
        if self.settings.with_untracked(|s| s.enable_alpha_syntax) {
            self.push_log(
                LogLevel::Info,
                "无理",
                "Alpha 模式下已禁用无理检测与无理叠层",
            );
            return;
        }
        let mut on = false;
        self.update_settings(|s| {
            s.player.show_muri_overlay = !s.player.show_muri_overlay;
            on = s.player.show_muri_overlay;
        });
        self.push_log(
            LogLevel::Info,
            "视图",
            if on {
                "已开启播放器无理触控区覆盖层"
            } else {
                "已关闭播放器无理触控区覆盖层"
            },
        );
    }

    pub fn start_video_export(&self, output_path: PathBuf) {
        if matches!(self.export_status.get_untracked(), ExportUiStatus::Running { .. }) {
            return;
        }
        let cfg = self.settings.get_untracked();
        let mut export_cfg: VideoExportConfig = cfg.export.clone();
        export_cfg.output_path = output_path.clone();
        if let Some((a, b)) = self.loop_range.get_untracked() {
            export_cfg.start_sec = a;
            export_cfg.end_sec = Some(b);
        }
        if let Some(dir) = self
            .maidata_path
            .get_untracked()
            .as_deref()
            .and_then(|p| p.parent())
        {
            if export_cfg.pv_video_path.is_none() {
                let pv = dir.join("pv.mp4");
                if pv.is_file() {
                    export_cfg.pv_video_path = Some(pv);
                }
            }
            if export_cfg.bg_image_path.is_none() {
                for name in ["bg.jpg", "bg.png", "bg.jpeg", "bg.webp"] {
                    let p = dir.join(name);
                    if p.is_file() {
                        export_cfg.bg_image_path = Some(p);
                        break;
                    }
                }
            }
        }

        let prepared = Arc::clone(&self.prepared_chart.get_untracked().0);
        let mut player_cfg = cfg.player.clone();
        if cfg.enable_alpha_syntax {
            player_cfg.show_muri_overlay = false;
        }
        let muri = if !cfg.enable_alpha_syntax && player_cfg.show_muri_overlay {
            Some(self.muri_report.get_untracked())
        } else {
            None
        };
        let bgm = self.bgm_track.get_untracked().map(|p| p.0);
        let sfx_dir = cfg.custom_sfx_dir.clone();

        let cancel = Arc::new(AtomicBool::new(false));
        self.export_cancel.set(PtrEq(Arc::clone(&cancel)));
        let inbox = Arc::clone(&self.async_inbox.get_untracked().0);
        self.export_status.set(ExportUiStatus::Running {
            rendered: 0,
            total: 1,
            fps: 0.0,
            stage: "正在初始化渲染与编码管线...".to_owned(),
            encoder: "探测中".to_owned(),
        });
        self.export_modal_open.set(true);
        self.push_log(
            LogLevel::Info,
            "导出",
            format!("开始视频导出至 {}", output_path.display()),
        );

        std::thread::spawn(move || {
            let bank = SfxBank::load_with_override(44_100, sfx_dir.as_deref());
            let inbox_prog = Arc::clone(&inbox);
            let res = export_chart_video(
                prepared,
                player_cfg,
                muri,
                bgm.as_deref(),
                &bank,
                &export_cfg,
                cancel,
                move |p: ExportProgress| {
                    inbox_prog.lock().export_status = Some(ExportUiStatus::Running {
                        rendered: p.rendered_frames,
                        total: p.total_frames,
                        fps: p.fps_throughput,
                        stage: p.stage,
                        encoder: p.encoder_name,
                    });
                },
            );

            let mut g = inbox.lock();
            match res {
                Ok(done) => {
                    g.export_status = Some(ExportUiStatus::Done {
                        output_path: done.output_path.clone(),
                        elapsed_sec: done.elapsed_sec,
                        encoder: done.encoder_name.clone(),
                        hw: done.used_hardware_encode,
                    });
                    g.export_log = Some((
                        LogLevel::Info,
                        "导出",
                        format!(
                            "视频导出完成：{}（{} 帧，耗时 {:.2}s，编码器 {}）",
                            done.output_path.display(),
                            done.total_frames,
                            done.elapsed_sec,
                            done.encoder_name
                        ),
                    ));
                }
                Err(e) => {
                    g.export_status = Some(ExportUiStatus::Failed(e.to_string()));
                    g.export_log = Some((LogLevel::Error, "导出", format!("视频导出失败: {e}")));
                }
            }
        });
    }

    pub fn cancel_video_export(&self) {
        self.export_cancel.get_untracked().store(true, Ordering::Relaxed);
        self.push_log(LogLevel::Warn, "导出", "正在取消视频导出任务...");
    }

    /// 将当前 Simai 语法诊断与无理诊断统一转换为 `nsh-base::Editor` 波浪线诊断数组。
    pub fn editor_diagnostics(&self) -> Vec<EditorDiagnostic> {
        let mut out = Vec::new();
        for d in self.diagnostics.get() {
            let line = d.span.line.saturating_sub(1) as u32;
            let col = d.span.col.saturating_sub(1) as u32;
            let len = d.span.byte_end.saturating_sub(d.span.byte_start).clamp(1, 32) as u32;
            let mut ed = EditorDiagnostic::default();
            ed.range = EditorRange::new(
                EditorPosition::new(line, col),
                EditorPosition::new(line, col + len),
            );
            ed.severity = match d.severity {
                DiagnosticSeverity::Error => EditorDiagnosticSeverity::Error,
                DiagnosticSeverity::Warning => EditorDiagnosticSeverity::Warning,
                DiagnosticSeverity::Info => EditorDiagnosticSeverity::Info,
            };
            ed.message = d.message.into();
            ed.source = Some("simai".into());
            out.push(ed);
        }
        if !self.settings.with(|s| s.enable_alpha_syntax) {
            let muri = self.muri_report.get();
            for md in &muri.diagnostics {
                let line = md.span.line.saturating_sub(1) as u32;
                let col = md.span.col.saturating_sub(1) as u32;
                let len = md.span.byte_end.saturating_sub(md.span.byte_start).clamp(1, 16) as u32;
                let mut ed = EditorDiagnostic::default();
                ed.range = EditorRange::new(
                    EditorPosition::new(line, col),
                    EditorPosition::new(line, col + len),
                );
                ed.severity = match md.level {
                    MuriAlertLevel::Muri => EditorDiagnosticSeverity::Error,
                    MuriAlertLevel::Warning => EditorDiagnosticSeverity::Warning,
                };
                ed.message = format!("[{}] {}", md.kind.label_zh(), md.detail).into();
                ed.source = Some("muri".into());
                out.push(ed);
            }
        }
        out
    }

    pub fn open_maidata_dialog(&self) {
        let store = *self;
        nsh_core::element::spawn(async move {
            let res = file_dialog()
                .title("打开 maidata.txt 谱面")
                .filter(FileFilter::new("Simai 谱面", ["txt", "simai"]))
                .open_file()
                .await;
            if let Ok(Some(path)) = res {
                store.open_maidata_path(path);
            }
        });
    }

    pub fn save_maidata_dialog(&self, force_save_as: bool) {
        if !force_save_as
            && let Some(path) = self.maidata_path.get_untracked()
        {
            self.save_maidata_to(path);
            return;
        }
        let store = *self;
        nsh_core::element::spawn(async move {
            let res = file_dialog()
                .title("保存 maidata.txt")
                .file_name("maidata.txt")
                .filter(FileFilter::new("Simai 谱面", ["txt"]))
                .save_file()
                .await;
            if let Ok(Some(path)) = res {
                store.save_maidata_to(path);
            }
        });
    }

    pub fn open_bgm_dialog(&self) {
        let store = *self;
        nsh_core::element::spawn(async move {
            let res = file_dialog()
                .title("选择背景音乐（MP3 / OGG / WAV / FLAC）")
                .filter(FileFilter::new("音频文件", ["mp3", "ogg", "wav", "flac"]))
                .open_file()
                .await;
            if let Ok(Some(path)) = res {
                store.load_bgm_path(path);
            }
        });
    }

    pub fn export_video_dialog(&self) {
        let store = *self;
        let ext = self
            .settings
            .with_untracked(|s| s.export.codec.default_extension().to_owned());
        let default_name = format!("mapperdx_export.{ext}");
        nsh_core::element::spawn(async move {
            let res = file_dialog()
                .title("导出谱面视频")
                .file_name(default_name)
                .filter(FileFilter::new("视频文件", [ext.as_str()]))
                .save_file()
                .await;
            if let Ok(Some(path)) = res {
                store.start_video_export(path);
            }
        });
    }

    pub fn export_plain_simai_dialog(&self) {
        let text = strip_alpha_syntax(&self.chart_text.get_untracked());
        let store = *self;
        nsh_core::element::spawn(async move {
            let res = file_dialog()
                .title("导出无特效纯净 Simai 谱面")
                .file_name("chart_plain.txt")
                .filter(FileFilter::new("文本文件", ["txt"]))
                .save_file()
                .await;
            if let Ok(Some(path)) = res {
                match std::fs::write(&path, &text) {
                    Ok(()) => store.push_log(
                        LogLevel::Info,
                        "导出",
                        format!("已导出纯净 Simai 至 {}", path.display()),
                    ),
                    Err(e) => store.push_log(
                        LogLevel::Error,
                        "导出",
                        format!("导出纯净 Simai 失败: {e}"),
                    ),
                }
            }
        });
    }

    pub fn pick_custom_skin_dir(&self) {
        let store = *self;
        nsh_core::element::spawn(async move {
            let res = file_dialog()
                .title("选择自定义皮肤文件夹")
                .open_folder()
                .await;
            if let Ok(Some(dir)) = res {
                store.update_settings(|s| s.player.custom_skin_dir = Some(dir.clone()));
                store.push_log(
                    LogLevel::Info,
                    "皮肤",
                    format!("已设置自定义皮肤目录: {}", dir.display()),
                );
            }
        });
    }

    pub fn pick_custom_sfx_dir(&self) {
        let store = *self;
        nsh_core::element::spawn(async move {
            let res = file_dialog()
                .title("选择自定义打击音目录")
                .open_folder()
                .await;
            if let Ok(Some(dir)) = res {
                store.update_settings(|s| s.custom_sfx_dir = Some(dir.clone()));
                store
                    .audio_engine
                    .get_untracked()
                    .lock()
                    .reload_sfx_dir(Some(Path::new(&dir)));
                store.push_log(
                    LogLevel::Info,
                    "音效",
                    format!("已加载自定义 SFX 目录: {}", dir.display()),
                );
            }
        });
    }
}
