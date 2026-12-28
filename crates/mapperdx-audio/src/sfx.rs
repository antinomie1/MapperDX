//! 原创 MIT 程序化打击音合成、外部 SFX 目录覆盖与高精度离线混音。

use std::f32::consts::TAU;
use std::path::Path;

use mapperdx_simai::{Chart, NoteKind};

use crate::decode::{AudioTrack, DEFAULT_SAMPLE_RATE, decode_audio_file};

/// 打击音类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SfxKind {
    Answer = 0,
    Tap = 1,
    Break = 2,
    Ex = 3,
    Slide = 4,
    Touch = 5,
    Hanabi = 6,
    Clock = 7,
}

impl SfxKind {
    pub const COUNT: usize = 8;

    /// 兼容主流皮肤/音效包文件名（按优先级尝试加载）。
    pub fn file_candidates(self) -> &'static [&'static str] {
        match self {
            Self::Answer => &["answer.wav", "answer.ogg"],
            Self::Tap => &["tap_perfect.wav", "tap.wav", "tap_perfect.ogg"],
            Self::Break => &["break.wav", "break_tap.wav", "break.ogg"],
            Self::Ex => &["tap_ex.wav", "ex.wav", "tap_ex.ogg"],
            Self::Slide => &["slide.wav", "slide.ogg"],
            Self::Touch => &["touch.wav", "touch.ogg"],
            Self::Hanabi => &["touch_hanabi.wav", "hanabi.wav", "touch_hanabi.ogg"],
            Self::Clock => &["clock.wav", "clock.ogg"],
        }
    }
}

/// 单个时间轴打击音事件。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SfxEvent {
    pub time_sec: f64,
    pub kind: SfxKind,
    pub gain: f32,
}

/// 内存常驻的 8 通道打击音音色库（交错立体声 f32 PCM）。
#[derive(Debug, Clone)]
pub struct SfxBank {
    pub sample_rate: u32,
    clips: [Vec<f32>; SfxKind::COUNT],
}

impl SfxBank {
    /// 构建 100% 原创数学合成的 MIT 打击音库（零外部资产依赖）。
    pub fn synthesized(sample_rate: u32) -> Self {
        let clips = [
            synth_answer(sample_rate),
            synth_tap(sample_rate),
            synth_break(sample_rate),
            synth_ex(sample_rate),
            synth_slide(sample_rate),
            synth_touch(sample_rate),
            synth_hanabi(sample_rate),
            synth_clock(sample_rate),
        ];
        Self { sample_rate, clips }
    }

    /// 从用户指定的外部 SFX 目录覆盖加载可用音频（缺失项自动保留内置合成音色）。
    pub fn load_with_override(sample_rate: u32, dir: Option<&Path>) -> Self {
        let mut bank = Self::synthesized(sample_rate);
        let Some(folder) = dir else {
            return bank;
        };
        if !folder.is_dir() {
            return bank;
        }
        for kind in [
            SfxKind::Answer,
            SfxKind::Tap,
            SfxKind::Break,
            SfxKind::Ex,
            SfxKind::Slide,
            SfxKind::Touch,
            SfxKind::Hanabi,
            SfxKind::Clock,
        ] {
            for fname in kind.file_candidates() {
                let p = folder.join(fname);
                if p.is_file()
                    && let Ok(track) = decode_audio_file(&p)
                {
                    let resampled = track.resample(sample_rate);
                    bank.clips[kind as usize] = resampled.samples;
                    break;
                }
            }
        }
        bank
    }

    #[inline]
    pub fn clip(&self, kind: SfxKind) -> &[f32] {
        &self.clips[kind as usize]
    }
}

impl Default for SfxBank {
    fn default() -> Self {
        Self::synthesized(DEFAULT_SAMPLE_RATE)
    }
}

/// 从已解析谱面提取按时间排序的完整打击音事件表。
pub fn build_sfx_events(chart: &Chart) -> Vec<SfxEvent> {
    let mut events = Vec::with_capacity(chart.notes.len() * 2);

    for note in &chart.notes {
        if !note.counts_for_score() {
            continue;
        }
        match note.kind {
            NoteKind::Tap => {
                events.push(SfxEvent {
                    time_sec: note.time_sec,
                    kind: SfxKind::Answer,
                    gain: 0.72,
                });
                let kind = if note.is_break {
                    SfxKind::Break
                } else if note.is_ex {
                    SfxKind::Ex
                } else {
                    SfxKind::Tap
                };
                events.push(SfxEvent {
                    time_sec: note.time_sec,
                    kind,
                    gain: 0.85,
                });
            }
            NoteKind::Hold => {
                events.push(SfxEvent {
                    time_sec: note.time_sec,
                    kind: SfxKind::Answer,
                    gain: 0.72,
                });
                events.push(SfxEvent {
                    time_sec: note.time_sec,
                    kind: if note.is_break {
                        SfxKind::Break
                    } else if note.is_ex {
                        SfxKind::Ex
                    } else {
                        SfxKind::Tap
                    },
                    gain: 0.82,
                });
                if note.hold_sec > 0.05 {
                    events.push(SfxEvent {
                        time_sec: note.time_sec + note.hold_sec,
                        kind: SfxKind::Answer,
                        gain: 0.50,
                    });
                }
            }
            NoteKind::Touch | NoteKind::TouchHold => {
                events.push(SfxEvent {
                    time_sec: note.time_sec,
                    kind: SfxKind::Touch,
                    gain: 0.80,
                });
                if note.is_hanabi {
                    events.push(SfxEvent {
                        time_sec: note.time_sec,
                        kind: SfxKind::Hanabi,
                        gain: 0.78,
                    });
                }
            }
            NoteKind::Slide => {
                if !note.is_slide_no_head {
                    events.push(SfxEvent {
                        time_sec: note.time_sec,
                        kind: SfxKind::Answer,
                        gain: 0.72,
                    });
                    events.push(SfxEvent {
                        time_sec: note.time_sec,
                        kind: if note.is_break {
                            SfxKind::Break
                        } else if note.is_ex {
                            SfxKind::Ex
                        } else {
                            SfxKind::Tap
                        },
                        gain: 0.82,
                    });
                }
                for tr in &note.slides {
                    if tr.is_mine {
                        continue;
                    }
                    events.push(SfxEvent {
                        time_sec: tr.start_time(note.time_sec),
                        kind: if tr.is_break {
                            SfxKind::Break
                        } else {
                            SfxKind::Slide
                        },
                        gain: 0.76,
                    });
                }
            }
            NoteKind::NoiseZone => {}
        }
    }

    events.sort_by(|a, b| {
        a.time_sec
            .partial_cmp(&b.time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // 同毫秒内同种音效去重，避免多押叠加爆音
    let mut deduped: Vec<SfxEvent> = Vec::with_capacity(events.len());
    for ev in events {
        let dup = deduped
            .iter()
            .rev()
            .take_while(|prev| (ev.time_sec - prev.time_sec).abs() < 0.004)
            .any(|prev| prev.kind == ev.kind);
        if !dup {
            deduped.push(ev);
        }
    }
    deduped
}

/// 离线将 BGM 与打击音事件高精度混音为单个立体声 `AudioTrack`（供视频导出直接封装）。
pub fn mix_offline_pcm(
    bgm: Option<&AudioTrack>,
    events: &[SfxEvent],
    bank: &SfxBank,
    start_sec: f64,
    end_sec: f64,
    bgm_volume: f32,
    sfx_volume: f32,
) -> AudioTrack {
    let sr = bank.sample_rate;
    let dur = (end_sec - start_sec).max(0.1);
    let total_frames = (dur * sr as f64).ceil() as usize;
    let mut out = vec![0.0_f32; total_frames * 2];

    if let Some(track) = bgm {
        let resampled = if track.sample_rate == sr {
            std::borrow::Cow::Borrowed(track)
        } else {
            std::borrow::Cow::Owned(track.resample(sr))
        };
        let src_start = (start_sec.max(0.0) * sr as f64).round() as usize;
        let src_frames = resampled.frame_count();
        for f in 0..total_frames {
            let sf = src_start + f;
            if sf >= src_frames {
                break;
            }
            out[f * 2] += resampled.samples[sf * 2] * bgm_volume;
            out[f * 2 + 1] += resampled.samples[sf * 2 + 1] * bgm_volume;
        }
    }

    if sfx_volume > 0.001 {
        for ev in events {
            if ev.time_sec < start_sec - 0.5 || ev.time_sec > end_sec {
                continue;
            }
            let rel_sec = ev.time_sec - start_sec;
            let clip = bank.clip(ev.kind);
            let clip_frames = clip.len() / 2;
            let dst_start_signed = (rel_sec * sr as f64).round() as isize;
            let gain = ev.gain * sfx_volume;
            for cf in 0..clip_frames {
                let df = dst_start_signed + cf as isize;
                if df < 0 {
                    continue;
                }
                let df = df as usize;
                if df >= total_frames {
                    break;
                }
                out[df * 2] += clip[cf * 2] * gain;
                out[df * 2 + 1] += clip[cf * 2 + 1] * gain;
            }
        }
    }

    // 温和软限幅（tanh），避免高密度段落削波失真
    for s in &mut out {
        if s.abs() > 0.85 {
            *s = s.tanh();
        }
    }

    AudioTrack {
        sample_rate: sr,
        samples: out,
    }
}

// --- 原创程序化 DSP 打击音合成器（纯数学公式，零外部素材） ---

fn stereo_from_mono(mono: impl Fn(f32) -> f32, sr: u32, dur_sec: f32) -> Vec<f32> {
    let frames = (dur_sec * sr as f32).ceil() as usize;
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        let v = mono(t).clamp(-1.0, 1.0);
        out.push(v);
        out.push(v);
    }
    out
}

fn lcg_noise(idx: u32) -> f32 {
    let x = idx.wrapping_mul(1664525).wrapping_add(1013904223);
    ((x >> 9) as f32 / (1u32 << 23) as f32) * 2.0 - 1.0
}

fn synth_answer(sr: u32) -> Vec<f32> {
    // 清脆短促的高频节拍提示音（Answer）
    stereo_from_mono(
        |t| {
            let env = (-t * 72.0).exp();
            let s1 = (TAU * 1580.0 * t).sin();
            let s2 = (TAU * 3160.0 * t).sin() * 0.45;
            (s1 + s2) * env * 0.52
        },
        sr,
        0.055,
    )
}

fn synth_tap(sr: u32) -> Vec<f32> {
    // 有力且干净的鼓点瞬态（Tap）
    stereo_from_mono(
        |t| {
            let env = (-t * 36.0).exp();
            let pitch = 420.0 + 780.0 * (-t * 90.0).exp();
            let body = (TAU * pitch * t).sin();
            let click = lcg_noise((t * sr as f32) as u32) * (-t * 140.0).exp() * 0.35;
            (body * 0.65 + click) * env * 0.68
        },
        sr,
        0.085,
    )
}

fn synth_break(sr: u32) -> Vec<f32> {
    // 绝赞：厚重低频冲击 + 明亮金属泛音群（Break）
    stereo_from_mono(
        |t| {
            let punch_env = (-t * 18.0).exp();
            let bell_env = (-t * 11.0).exp();
            let punch = (TAU * (190.0 + 520.0 * (-t * 60.0).exp()) * t).sin() * punch_env * 0.65;
            let bell = ((TAU * 1318.5 * t).sin()
                + 0.7 * (TAU * 1975.5 * t).sin()
                + 0.5 * (TAU * 2637.0 * t).sin())
                * bell_env
                * 0.28;
            let sparkle = lcg_noise((t * sr as f32) as u32) * (-t * 65.0).exp() * 0.25;
            (punch + bell + sparkle) * 0.78
        },
        sr,
        0.24,
    )
}

fn synth_ex(sr: u32) -> Vec<f32> {
    // EX 保护套：通透明亮和弦音色
    stereo_from_mono(
        |t| {
            let env = (-t * 22.0).exp();
            let chord = (TAU * 1046.5 * t).sin()
                + 0.65 * (TAU * 1568.0 * t).sin()
                + 0.45 * (TAU * 2093.0 * t).sin();
            chord * env * 0.34
        },
        sr,
        0.14,
    )
}

fn synth_slide(sr: u32) -> Vec<f32> {
    // Slide 滑星：轻盈上扬扫频气音
    stereo_from_mono(
        |t| {
            let attack = (t / 0.012).min(1.0);
            let decay = (-t * 16.0).exp();
            let freq = 620.0 + 1850.0 * (1.0 - (-t * 14.0).exp());
            let tone = (TAU * freq * t).sin() * 0.45;
            let air = lcg_noise((t * sr as f32) as u32) * 0.22;
            (tone + air) * attack * decay * 0.65
        },
        sr,
        0.18,
    )
}

fn synth_touch(sr: u32) -> Vec<f32> {
    // Touch 触控：清澈水滴晶体声
    stereo_from_mono(
        |t| {
            let env = (-t * 34.0).exp();
            let freq = 1180.0 + 460.0 * (-t * 75.0).exp();
            ((TAU * freq * t).sin() + 0.35 * (TAU * freq * 2.0 * t).sin()) * env * 0.55
        },
        sr,
        0.09,
    )
}

fn synth_hanabi(sr: u32) -> Vec<f32> {
    // Hanabi 烟花：扩散沙铃与高频星火
    stereo_from_mono(
        |t| {
            let attack = (t / 0.018).min(1.0);
            let decay = (-t * 8.5).exp();
            let noise = lcg_noise((t * sr as f32) as u32);
            let shimmer = (TAU * 2400.0 * t).sin() * 0.25 + (TAU * 3520.0 * t).sin() * 0.18;
            (noise * 0.42 + shimmer) * attack * decay * 0.72
        },
        sr,
        0.34,
    )
}

fn synth_clock(sr: u32) -> Vec<f32> {
    // 节拍器木鱼声
    stereo_from_mono(
        |t| {
            let env = (-t * 95.0).exp();
            (TAU * 920.0 * t).sin() * env * 0.55
        },
        sr,
        0.04,
    )
}
