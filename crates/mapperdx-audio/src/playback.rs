//! 基于 `cpal` 的跨平台实时播放与打击音混音引擎（无声卡环境自动降级为高精度单调时钟）。

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::decode::{AudioTrack, DEFAULT_SAMPLE_RATE};
use crate::sfx::{SfxBank, SfxEvent, SfxKind};

/// 实时音频配置。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioSettings {
    pub bgm_volume: f32,
    pub sfx_volume: f32,
    /// 全局音频偏移（毫秒，正值延后音频）
    pub offset_ms: f64,
    /// 播放倍速（0.25 ..= 2.0）
    pub playback_rate: f64,
    pub muted: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            bgm_volume: 0.30,
            sfx_volume: 0.30,
            offset_ms: 0.0,
            playback_rate: 1.0,
            muted: false,
        }
    }
}

struct ActiveVoice {
    kind: SfxKind,
    frame_pos: usize,
    gain: f32,
}

struct PlaybackShared {
    sample_rate: u32,
    bgm: Option<Arc<AudioTrack>>,
    bgm_norm_gain: f32,
    sfx_bank: Arc<SfxBank>,
    sfx_events: Arc<Vec<SfxEvent>>,
    next_sfx_idx: usize,
    voices: Vec<ActiveVoice>,
    playing: bool,
    position_sec: f64,
    duration_sec: f64,
    loop_range: Option<(f64, f64)>,
    settings: AudioSettings,
    /// 无硬件音频输出流时的虚拟时钟同步基准
    has_hw_stream: bool,
    last_virtual_tick: Instant,
    /// 亚毫秒级连续时钟锚点（seqlock 保护，杜绝撕裂读与音频回调突发抖动）
    clock_epoch: Instant,
    clock_seq: Arc<AtomicU64>,
    clock_epoch_gen: Arc<AtomicU64>,
    atomic_pos_bits: Arc<AtomicU64>,
    atomic_anchor_nanos: Arc<AtomicU64>,
    atomic_rate_bits: Arc<AtomicU64>,
    atomic_dur_bits: Arc<AtomicU64>,
    atomic_playing: Arc<AtomicBool>,
}

impl PlaybackShared {
    #[inline]
    fn publish_atomic(&self, bump_epoch: bool) {
        let now_ns = self.clock_epoch.elapsed().as_nanos() as u64;
        let rate = self.settings.playback_rate.clamp(0.25, 2.0);
        // seqlock 写协议：先置奇数，写完再置偶数
        let seq = self.clock_seq.load(Ordering::Relaxed);
        self.clock_seq.store(seq.wrapping_add(1), Ordering::Release);
        std::sync::atomic::fence(Ordering::Release);
        if bump_epoch {
            self.clock_epoch_gen.fetch_add(1, Ordering::Relaxed);
        }
        self.atomic_pos_bits
            .store(self.position_sec.to_bits(), Ordering::Relaxed);
        self.atomic_anchor_nanos.store(now_ns, Ordering::Relaxed);
        self.atomic_rate_bits
            .store(rate.to_bits(), Ordering::Relaxed);
        self.atomic_dur_bits
            .store(self.duration_sec.to_bits(), Ordering::Relaxed);
        self.atomic_playing.store(self.playing, Ordering::Relaxed);
        self.clock_seq.store(seq.wrapping_add(2), Ordering::Release);
    }

    fn sync_virtual_clock(&mut self) {
        if self.has_hw_stream {
            return;
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_virtual_tick).as_secs_f64();
        self.last_virtual_tick = now;
        if self.playing {
            self.position_sec += dt * self.settings.playback_rate.clamp(0.25, 2.0);
            self.handle_loop_or_end();
            self.publish_atomic(false);
        }
    }

    fn handle_loop_or_end(&mut self) {
        if let Some((a, b)) = self.loop_range
            && b > a + 0.05
            && self.position_sec >= b
        {
            self.position_sec = a;
            self.reset_sfx_cursor();
            self.publish_atomic(true);
            return;
        }
        if self.duration_sec > 0.0 && self.position_sec >= self.duration_sec {
            self.position_sec = self.duration_sec;
            self.playing = false;
            self.publish_atomic(true);
        }
    }

    fn reset_sfx_cursor(&mut self) {
        let t = self.position_sec;
        self.next_sfx_idx = self
            .sfx_events
            .partition_point(|ev| ev.time_sec < t - 0.002);
        self.voices.clear();
    }

    fn render_audio_buffer(&mut self, out: &mut [f32], channels: usize) {
        out.fill(0.0);
        if !self.playing || channels == 0 {
            return;
        }

        let frames = out.len() / channels;
        let rate = self.settings.playback_rate.clamp(0.25, 2.0);
        let dt_frame = rate / self.sample_rate as f64;
        let muted = self.settings.muted;
        let bgm_vol = if muted {
            0.0
        } else {
            self.settings.bgm_volume * self.bgm_norm_gain
        };
        let sfx_vol = if muted { 0.0 } else { self.settings.sfx_volume };
        let offset_sec = self.settings.offset_ms / 1000.0;

        for f in 0..frames {
            let t = self.position_sec;
            let mut l = 0.0_f32;
            let mut r = 0.0_f32;

            // 1. 线性插值读取 BGM 样本（支持任意倍速）
            if let Some(bgm) = &self.bgm
                && bgm_vol > 0.001
            {
                let bgm_t = t + offset_sec;
                if bgm_t >= 0.0 {
                    let pos_f = bgm_t * bgm.sample_rate as f64;
                    let idx0 = pos_f.floor() as usize;
                    let max_f = bgm.frame_count();
                    if idx0 < max_f {
                        let idx1 = (idx0 + 1).min(max_f - 1);
                        let frac = (pos_f - idx0 as f64) as f32;
                        let bl = bgm.samples[idx0 * 2]
                            + (bgm.samples[idx1 * 2] - bgm.samples[idx0 * 2]) * frac;
                        let br = bgm.samples[idx0 * 2 + 1]
                            + (bgm.samples[idx1 * 2 + 1] - bgm.samples[idx0 * 2 + 1]) * frac;
                        l += bl * bgm_vol;
                        r += br * bgm_vol;
                    }
                }
            }

            // 2. 触发当前帧对应的打击音事件
            while self.next_sfx_idx < self.sfx_events.len() {
                let ev = self.sfx_events[self.next_sfx_idx];
                if ev.time_sec <= t {
                    if self.voices.len() < 48 {
                        self.voices.push(ActiveVoice {
                            kind: ev.kind,
                            frame_pos: 0,
                            gain: ev.gain,
                        });
                    }
                    self.next_sfx_idx += 1;
                } else {
                    break;
                }
            }

            // 3. 混合所有活跃打击音声部
            if sfx_vol > 0.001 {
                let mut v_idx = 0;
                while v_idx < self.voices.len() {
                    let clip = self.sfx_bank.clip(self.voices[v_idx].kind);
                    let pos = self.voices[v_idx].frame_pos;
                    if pos * 2 + 1 < clip.len() {
                        let g = self.voices[v_idx].gain * sfx_vol;
                        l += clip[pos * 2] * g;
                        r += clip[pos * 2 + 1] * g;
                        self.voices[v_idx].frame_pos += 1;
                        v_idx += 1;
                    } else {
                        self.voices.swap_remove(v_idx);
                    }
                }
            }

            // 温和限幅并写入声道
            let fl = if l.abs() > 0.9 { l.tanh() } else { l };
            let fr = if r.abs() > 0.9 { r.tanh() } else { r };
            let base = f * channels;
            out[base] = fl;
            if channels > 1 {
                out[base + 1] = fr;
                for c in 2..channels {
                    out[base + c] = 0.5 * (fl + fr);
                }
            }

            self.position_sec += dt_frame;
            self.handle_loop_or_end();
            if !self.playing {
                break;
            }
        }
        self.publish_atomic(false);
    }
}

struct SmoothClockState {
    epoch_gen: u64,
    smooth_pos: f64,
    last_wall_ns: u64,
    initialized: bool,
}

/// 线程安全 seqlock + 锁相平滑单调时钟（音频回调锚定 + 消除撕裂读/回调突发导致的音符抽搐）。
#[derive(Clone)]
pub struct AudioClock {
    shared: Arc<Mutex<PlaybackShared>>,
    clock_epoch: Instant,
    clock_seq: Arc<AtomicU64>,
    clock_epoch_gen: Arc<AtomicU64>,
    atomic_pos_bits: Arc<AtomicU64>,
    atomic_anchor_nanos: Arc<AtomicU64>,
    atomic_rate_bits: Arc<AtomicU64>,
    atomic_dur_bits: Arc<AtomicU64>,
    atomic_playing: Arc<AtomicBool>,
    has_hw_stream: Arc<AtomicBool>,
    smooth: Arc<Mutex<SmoothClockState>>,
}

impl AudioClock {
    #[inline]
    fn read_snapshot(&self) -> (f64, u64, f64, f64, bool, u64) {
        loop {
            let s1 = self.clock_seq.load(Ordering::Acquire);
            if s1 & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let pos = f64::from_bits(self.atomic_pos_bits.load(Ordering::Relaxed));
            let anchor_ns = self.atomic_anchor_nanos.load(Ordering::Relaxed);
            let rate = f64::from_bits(self.atomic_rate_bits.load(Ordering::Relaxed));
            let dur = f64::from_bits(self.atomic_dur_bits.load(Ordering::Relaxed));
            let playing = self.atomic_playing.load(Ordering::Relaxed);
            let epoch_gen = self.clock_epoch_gen.load(Ordering::Relaxed);
            std::sync::atomic::fence(Ordering::Acquire);
            let s2 = self.clock_seq.load(Ordering::Relaxed);
            if s1 == s2 {
                return (pos, anchor_ns, rate, dur, playing, epoch_gen);
            }
        }
    }

    #[inline]
    pub fn position_sec(&self) -> f64 {
        if self.has_hw_stream.load(Ordering::Relaxed) {
            let (anchor_pos, anchor_ns, rate, dur, playing, epoch_gen) = self.read_snapshot();
            let now_ns = self.clock_epoch.elapsed().as_nanos() as u64;
            let mut sm = self.smooth.lock();
            if !playing {
                sm.epoch_gen = epoch_gen;
                sm.smooth_pos = anchor_pos;
                sm.last_wall_ns = now_ns;
                sm.initialized = true;
                return anchor_pos;
            }
            let dt_anchor = (now_ns.saturating_sub(anchor_ns) as f64 * 1e-9).clamp(0.0, 0.08);
            let audio_pos = anchor_pos + dt_anchor * rate;
            let pos = if !sm.initialized || sm.epoch_gen != epoch_gen {
                sm.epoch_gen = epoch_gen;
                sm.smooth_pos = audio_pos;
                sm.last_wall_ns = now_ns;
                sm.initialized = true;
                audio_pos
            } else {
                let dt_wall = (now_ns.saturating_sub(sm.last_wall_ns) as f64 * 1e-9).clamp(0.0, 0.05);
                sm.last_wall_ns = now_ns;
                let predicted = sm.smooth_pos + dt_wall * rate;
                let err = audio_pos - predicted;
                let corrected = if err.abs() > 0.045 {
                    audio_pos
                } else {
                    (predicted + err * 0.08).max(sm.smooth_pos)
                };
                sm.smooth_pos = corrected;
                corrected
            };
            return if dur > 0.0 {
                pos.clamp(0.0, dur)
            } else {
                pos.max(0.0)
            };
        }
        let mut st = self.shared.lock();
        st.sync_virtual_clock();
        st.position_sec
    }

    #[inline]
    pub fn is_playing(&self) -> bool {
        self.atomic_playing.load(Ordering::Relaxed)
    }
}

/// 跨平台实时音频引擎句柄（线程安全，可与 UI / 渲染线程共享）。
pub struct AudioEngine {
    shared: Arc<Mutex<PlaybackShared>>,
    clock_epoch: Instant,
    clock_seq: Arc<AtomicU64>,
    clock_epoch_gen: Arc<AtomicU64>,
    atomic_pos_bits: Arc<AtomicU64>,
    atomic_anchor_nanos: Arc<AtomicU64>,
    atomic_rate_bits: Arc<AtomicU64>,
    atomic_dur_bits: Arc<AtomicU64>,
    atomic_playing: Arc<AtomicBool>,
    has_hw_stream: Arc<AtomicBool>,
    _hw_shutdown: Option<std::sync::mpsc::Sender<()>>,
}

impl AudioEngine {
    /// 创建音频引擎；音频设备打开与 SFX 解码均在后台异步完成（零阻塞启动），无声卡时自动使用高精度虚拟时钟。
    pub fn new(sfx_dir: Option<&Path>) -> Self {
        let clock_epoch = Instant::now();
        let clock_seq = Arc::new(AtomicU64::new(0));
        let clock_epoch_gen = Arc::new(AtomicU64::new(0));
        let atomic_pos_bits = Arc::new(AtomicU64::new(0.0_f64.to_bits()));
        let atomic_anchor_nanos = Arc::new(AtomicU64::new(0));
        let atomic_rate_bits = Arc::new(AtomicU64::new(1.0_f64.to_bits()));
        let atomic_dur_bits = Arc::new(AtomicU64::new(10.0_f64.to_bits()));
        let atomic_playing = Arc::new(AtomicBool::new(false));
        let has_hw_stream = Arc::new(AtomicBool::new(false));

        let shared = Arc::new(Mutex::new(PlaybackShared {
            sample_rate: DEFAULT_SAMPLE_RATE,
            bgm: None,
            bgm_norm_gain: 1.0,
            sfx_bank: Arc::new(SfxBank::empty(DEFAULT_SAMPLE_RATE)),
            sfx_events: Arc::new(Vec::new()),
            next_sfx_idx: 0,
            voices: Vec::with_capacity(32),
            playing: false,
            position_sec: 0.0,
            duration_sec: 10.0,
            loop_range: None,
            settings: AudioSettings::default(),
            has_hw_stream: false,
            last_virtual_tick: clock_epoch,
            clock_epoch,
            clock_seq: Arc::clone(&clock_seq),
            clock_epoch_gen: Arc::clone(&clock_epoch_gen),
            atomic_pos_bits: Arc::clone(&atomic_pos_bits),
            atomic_anchor_nanos: Arc::clone(&atomic_anchor_nanos),
            atomic_rate_bits: Arc::clone(&atomic_rate_bits),
            atomic_dur_bits: Arc::clone(&atomic_dur_bits),
            atomic_playing: Arc::clone(&atomic_playing),
        }));

        let (shutdown_tx, shutdown_rx) = std::sync::mpsc::channel::<()>();
        let shared_bg = Arc::clone(&shared);
        let has_hw_bg = Arc::clone(&has_hw_stream);
        let custom_dir = sfx_dir.map(Path::to_path_buf);

        let spawned = std::thread::Builder::new()
            .name("mapperdx-audio-hw".to_owned())
            .spawn(move || {
                let device_cfg = cpal::default_host()
                    .default_output_device()
                    .and_then(|dev| dev.default_output_config().ok().map(|cfg| (dev, cfg)));
                let sample_rate = device_cfg
                    .as_ref()
                    .map(|(_, cfg)| cfg.sample_rate().0)
                    .unwrap_or(DEFAULT_SAMPLE_RATE);

                {
                    let mut st = shared_bg.lock();
                    st.sample_rate = sample_rate;
                }

                // 后台线程并行加载 SFX，与打开音频流互不阻塞主线程
                let shared_sfx = Arc::clone(&shared_bg);
                let sfx_loader = std::thread::Builder::new()
                    .name("mapperdx-sfx-loader".to_owned())
                    .spawn(move || {
                        let bank = Arc::new(SfxBank::load_with_override(
                            sample_rate,
                            custom_dir.as_deref(),
                        ));
                        shared_sfx.lock().sfx_bank = bank;
                    })
                    .ok();

                let mut active_stream: Option<cpal::Stream> = None;
                if let Some((device, config)) = device_cfg {
                    let channels = config.channels() as usize;
                    let shared_cb = Arc::clone(&shared_bg);
                    let stream_cfg: cpal::StreamConfig = config.into();
                    if let Ok(stream) = device.build_output_stream(
                        &stream_cfg,
                        move |data: &mut [f32], _| {
                            shared_cb.lock().render_audio_buffer(data, channels);
                        },
                        |err| {
                            log::warn!("音频输出回调错误: {err}");
                        },
                        None,
                    ) && stream.play().is_ok()
                    {
                        shared_bg.lock().has_hw_stream = true;
                        has_hw_bg.store(true, Ordering::Relaxed);
                        active_stream = Some(stream);
                    }
                }

                if let Some(handle) = sfx_loader {
                    let _ = handle.join();
                }

                if active_stream.is_some() {
                    let _ = shutdown_rx.recv();
                    drop(active_stream);
                }
            })
            .is_ok();

        Self {
            shared,
            clock_epoch,
            clock_seq,
            clock_epoch_gen,
            atomic_pos_bits,
            atomic_anchor_nanos,
            atomic_rate_bits,
            atomic_dur_bits,
            atomic_playing,
            has_hw_stream,
            _hw_shutdown: spawned.then_some(shutdown_tx),
        }
    }

    pub fn clock(&self) -> AudioClock {
        AudioClock {
            shared: Arc::clone(&self.shared),
            clock_epoch: self.clock_epoch,
            clock_seq: Arc::clone(&self.clock_seq),
            clock_epoch_gen: Arc::clone(&self.clock_epoch_gen),
            atomic_pos_bits: Arc::clone(&self.atomic_pos_bits),
            atomic_anchor_nanos: Arc::clone(&self.atomic_anchor_nanos),
            atomic_rate_bits: Arc::clone(&self.atomic_rate_bits),
            atomic_dur_bits: Arc::clone(&self.atomic_dur_bits),
            atomic_playing: Arc::clone(&self.atomic_playing),
            has_hw_stream: Arc::clone(&self.has_hw_stream),
            smooth: Arc::new(Mutex::new(SmoothClockState {
                epoch_gen: 0,
                smooth_pos: 0.0,
                last_wall_ns: 0,
                initialized: false,
            })),
        }
    }

    pub fn load_bgm(&self, track: Arc<AudioTrack>) {
        let norm_gain = track.peak_norm_gain();
        let dur = track.duration_sec();
        let mut st = self.shared.lock();
        st.bgm_norm_gain = norm_gain;
        st.bgm = Some(track);
        st.duration_sec = st.duration_sec.max(dur);
    }

    pub fn clear_bgm(&self) {
        let mut st = self.shared.lock();
        st.bgm = None;
        st.bgm_norm_gain = 1.0;
    }

    pub fn set_chart_duration(&self, duration_sec: f64) {
        let mut st = self.shared.lock();
        let bgm_dur = st.bgm.as_ref().map(|b| b.duration_sec()).unwrap_or(0.0);
        st.duration_sec = duration_sec.max(bgm_dur).max(1.0);
    }

    pub fn set_sfx_events(&self, events: Arc<Vec<SfxEvent>>) {
        let mut st = self.shared.lock();
        st.sfx_events = events;
        st.reset_sfx_cursor();
    }

    pub fn reload_sfx_dir(&self, dir: Option<&Path>) {
        let sr = self.shared.lock().sample_rate;
        let bank = Arc::new(SfxBank::load_with_override(sr, dir));
        self.shared.lock().sfx_bank = bank;
    }

    pub fn play(&self) {
        let mut st = self.shared.lock();
        st.sync_virtual_clock();
        if st.position_sec >= st.duration_sec - 0.02 {
            st.position_sec = st.loop_range.map(|(a, _)| a).unwrap_or(0.0);
        }
        st.reset_sfx_cursor();
        st.playing = true;
        st.last_virtual_tick = Instant::now();
        st.publish_atomic(true);
    }

    pub fn pause(&self) {
        let mut st = self.shared.lock();
        st.sync_virtual_clock();
        st.playing = false;
        st.publish_atomic(true);
    }

    pub fn toggle_play(&self) -> bool {
        let mut st = self.shared.lock();
        st.sync_virtual_clock();
        if st.playing {
            st.playing = false;
        } else {
            if st.position_sec >= st.duration_sec - 0.02 {
                st.position_sec = st.loop_range.map(|(a, _)| a).unwrap_or(0.0);
            }
            st.reset_sfx_cursor();
            st.playing = true;
            st.last_virtual_tick = Instant::now();
        }
        st.publish_atomic(true);
        st.playing
    }

    pub fn stop(&self) {
        let mut st = self.shared.lock();
        st.playing = false;
        st.position_sec = st.loop_range.map(|(a, _)| a).unwrap_or(0.0);
        st.reset_sfx_cursor();
        st.publish_atomic(true);
    }

    pub fn seek(&self, sec: f64) {
        let mut st = self.shared.lock();
        st.position_sec = sec.clamp(0.0, st.duration_sec.max(0.0));
        st.last_virtual_tick = Instant::now();
        st.reset_sfx_cursor();
        st.publish_atomic(true);
    }

    pub fn set_loop_range(&self, range: Option<(f64, f64)>) {
        self.shared.lock().loop_range = range;
    }

    pub fn set_settings(&self, settings: AudioSettings) {
        let mut st = self.shared.lock();
        st.settings = settings;
        st.publish_atomic(true);
    }

    pub fn settings(&self) -> AudioSettings {
        self.shared.lock().settings.clone()
    }

    pub fn position_sec(&self) -> f64 {
        let mut st = self.shared.lock();
        st.sync_virtual_clock();
        st.position_sec
    }

    pub fn duration_sec(&self) -> f64 {
        self.shared.lock().duration_sec
    }

    pub fn is_playing(&self) -> bool {
        let mut st = self.shared.lock();
        st.sync_virtual_clock();
        st.playing
    }

    pub fn sample_rate(&self) -> u32 {
        self.shared.lock().sample_rate
    }
}
