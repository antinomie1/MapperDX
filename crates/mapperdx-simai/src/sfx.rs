//! 打击音事件提取（桌面端与网页端共享单一真源，含 4ms 同类去重与 Alpha 独立头/轨过滤）。

use crate::model::{Chart, NoteKind};

/// 打击音类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SfxKind {
    Answer = 0,
    Tap = 1,
    Break = 2,
    Ex = 3,
    Slide = 4,
    SlideBreak = 5,
    Touch = 6,
    Hanabi = 7,
    Clock = 8,
}

impl SfxKind {
    pub const COUNT: usize = 9;
    pub const ALL: [SfxKind; 9] = [
        Self::Answer,
        Self::Tap,
        Self::Break,
        Self::Ex,
        Self::Slide,
        Self::SlideBreak,
        Self::Touch,
        Self::Hanabi,
        Self::Clock,
    ];

    /// 兼容常见街机音效包文件名。
    pub fn file_candidates(self) -> &'static [&'static str] {
        match self {
            Self::Answer => &["answer.wav", "answer.ogg"],
            Self::Tap => &["tap_perfect.wav", "tap.wav", "tap_perfect.ogg"],
            Self::Break => &["break.wav", "break_tap.wav", "break.ogg"],
            Self::Ex => &["tap_ex.wav", "ex.wav", "tap_ex.ogg"],
            Self::Slide => &["slide.wav", "slide.ogg"],
            Self::SlideBreak => &["break_slide.wav", "slide_break_slide.wav", "break.wav"],
            Self::Touch => &["touch.wav", "touch.ogg"],
            Self::Hanabi => &["touch_hanabi.wav", "hanabi.wav", "touch_hanabi.ogg"],
            Self::Clock => &["clock.wav", "clock.ogg"],
        }
    }

    /// 网页端音效映射键名。
    pub fn web_key(self) -> &'static str {
        match self {
            Self::Answer => "answer",
            Self::Tap => "tap",
            Self::Break => "break",
            Self::Ex => "ex",
            Self::Slide => "slide",
            Self::SlideBreak => "break_slide",
            Self::Touch => "touch",
            Self::Hanabi => "hanabi",
            Self::Clock => "clock",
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

/// 从已解析谱面提取按时间排序且完成 4ms 同类去重的打击音事件表。
///
/// 各事件默认通道比例为 Answer/Clock=0.80，其余打击音=0.30，
/// 配合 `bgm_volume=0.30` / `sfx_volume=0.30` 输出均衡响度
/// （有效值：BGM=0.30，Answer=0.24，其余=0.09）。
pub fn build_sfx_events(chart: &Chart) -> Vec<SfxEvent> {
    let mut events = Vec::with_capacity(chart.notes.len() * 2);

    for note in &chart.notes {
        match note.kind {
            NoteKind::Tap => {
                if !note.counts_for_score() {
                    continue;
                }
                events.push(SfxEvent {
                    time_sec: note.time_sec,
                    kind: SfxKind::Answer,
                    gain: 0.80,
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
                    gain: 0.30,
                });
            }
            NoteKind::Hold => {
                if !note.counts_for_score() {
                    continue;
                }
                events.push(SfxEvent {
                    time_sec: note.time_sec,
                    kind: SfxKind::Answer,
                    gain: 0.80,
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
                    gain: 0.30,
                });
                if note.hold_sec > 0.05 {
                    events.push(SfxEvent {
                        time_sec: note.time_sec + note.hold_sec,
                        kind: SfxKind::Answer,
                        gain: 0.80,
                    });
                }
            }
            NoteKind::Touch | NoteKind::TouchHold => {
                if !note.counts_for_score() {
                    continue;
                }
                events.push(SfxEvent {
                    time_sec: note.time_sec,
                    kind: SfxKind::Answer,
                    gain: 0.80,
                });
                events.push(SfxEvent {
                    time_sec: note.time_sec,
                    kind: SfxKind::Touch,
                    gain: 0.30,
                });
                if note.is_hanabi {
                    let fx_time = if note.kind == NoteKind::TouchHold && note.hold_sec > 0.0 {
                        note.time_sec + note.hold_sec
                    } else {
                        note.time_sec
                    };
                    events.push(SfxEvent {
                        time_sec: fx_time,
                        kind: SfxKind::Hanabi,
                        gain: 0.30,
                    });
                }
                if note.kind == NoteKind::TouchHold && note.hold_sec > 0.05 {
                    events.push(SfxEvent {
                        time_sec: note.time_sec + note.hold_sec,
                        kind: SfxKind::Answer,
                        gain: 0.80,
                    });
                }
            }
            NoteKind::Slide => {
                if note.counts_for_score() && !note.is_slide_no_head {
                    events.push(SfxEvent {
                        time_sec: note.time_sec,
                        kind: SfxKind::Answer,
                        gain: 0.80,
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
                        gain: 0.30,
                    });
                }
                for tr in &note.slides {
                    if tr.is_fake || tr.is_mine {
                        continue;
                    }
                    events.push(SfxEvent {
                        time_sec: tr.start_time(note.time_sec),
                        kind: if tr.is_break {
                            SfxKind::SlideBreak
                        } else {
                            SfxKind::Slide
                        },
                        gain: 0.30,
                    });
                }
            }
            NoteKind::NoiseZone => {}
        }
    }

    events.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));

    // 同拍/极近时刻同类音效合并为一次触发，保留较大增益，避免多押与多分支滑星同相叠加爆音
    let mut deduped: Vec<SfxEvent> = Vec::with_capacity(events.len());
    for ev in events {
        if let Some(prev) = deduped
            .iter_mut()
            .rev()
            .take_while(|prev| (ev.time_sec - prev.time_sec).abs() < 0.004)
            .find(|prev| prev.kind == ev.kind)
        {
            prev.gain = prev.gain.max(ev.gain);
        } else {
            deduped.push(ev);
        }
    }
    deduped
}
