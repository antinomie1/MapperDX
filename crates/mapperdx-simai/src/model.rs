//! Simai 与 Alpha 扩展语法的核心数据结构定义。

use serde::{Deserialize, Serialize};

use crate::alpha::AlphaEvent;
use crate::geometry::PadId;

/// 源码定位信息（字节偏移与 1-based 行列号）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSpan {
    pub byte_start: usize,
    pub byte_end: usize,
    /// 1-based 行号
    pub line: usize,
    /// 1-based 列号（按 UTF-8 字符计数）
    pub col: usize,
}

/// 诊断严重级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Info,
}

/// 语法或语义诊断条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: DiagnosticSeverity,
    pub span: SourceSpan,
    pub message: String,
    /// 对应谱面时间（毫秒），若已知
    pub time_sec: Option<i64>,
}

/// 音符核心类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NoteKind {
    Tap,
    Hold,
    Slide,
    Touch,
    TouchHold,
    /// Alpha 噪域事件（如 `XD1[8:1]`），不计物量与分数
    NoiseZone,
}

/// Slide 端点（支持标准 1-8 键，以及 Alpha 的 D 区键与触控区端点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SlideEndpoint {
    /// 外圈 1..=8 号键
    Button(u8),
    /// Alpha D 区键位 `1d..=8d`
    DButton(u8),
    /// Alpha Touch 触控区端点
    Touch(PadId),
}

impl SlideEndpoint {
    pub fn as_button(self) -> Option<u8> {
        match self {
            Self::Button(b) => Some(b),
            _ => None,
        }
    }

    pub fn lane_or_zero(self) -> u8 {
        match self {
            Self::Button(b) | Self::DButton(b) => b,
            Self::Touch(p) => p.index,
        }
    }

    pub fn is_d_zone(self) -> bool {
        matches!(self, Self::DButton(_))
    }

    pub fn is_touch(self) -> bool {
        matches!(self, Self::Touch(_))
    }
}

/// Slide 路径形状（完整覆盖标准 Simai 与 Alpha 扩展轨迹）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlideShape {
    /// 直线 `-`
    Straight,
    /// 短弧 `^`（自动选最短圆弧）
    ShortArc,
    /// 逆时针/左侧弧 `<`
    ArcLeft,
    /// 顺时针/右侧弧 `>`
    ArcRight,
    /// 中心折线 `v`
    CenterV,
    /// 逆时针绕心圆弧 `p`
    LoopP,
    /// 顺时针绕心圆弧 `q`
    LoopQ,
    /// 逆时针闪电 `s`
    ThunderS,
    /// 顺时针闪电 `z`
    ThunderZ,
    /// 扇形 Wifi `w`
    Wifi,
    /// 指定拐点折线 `V`（经过 `mid`）
    GrandV { mid: SlideEndpoint },
    /// 逆时针大绕环 `pp`
    BigLoopP,
    /// 顺时针大绕环 `qq`
    BigLoopQ,
    /// Alpha 反向绕环 `rp`
    RevLoopP,
    /// Alpha 反向绕环 `rq`
    RevLoopQ,
    /// Alpha 指定绕行圆 `P0..P9`
    OrbitP { orbit: u8 },
    /// Alpha 指定绕行圆 `Q0..Q9`
    OrbitQ { orbit: u8 },
    /// Alpha 连续多圈左旋 `<<`, `<<<`...
    SpiralLeft { loops: u8 },
    /// Alpha 连续多圈右旋 `>>`, `>>>`...
    SpiralRight { loops: u8 },
    /// Alpha SlideCode 路径指令序列（如 `A3B5P0K`）
    SlideCode { code: String },
}

/// 单段 Slide 轨迹（链式 Slide 由多个 `SlideSegment` 顺序拼接）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlideSegment {
    pub shape: SlideShape,
    pub start: SlideEndpoint,
    pub end: SlideEndpoint,
    /// 若该段独立指定了时长（如 `1-3[8:1]-5[8:1]`），记录该段滑动时长（秒）
    #[serde(default)]
    pub duration_sec: Option<f64>,
}

/// 单条完整的 Slide 轨迹（同头多条 Slide 会包含多个 `SlideTrack`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlideTrack {
    pub segments: Vec<SlideSegment>,
    /// 引导星等待时长（秒，默认 1 拍）
    pub wait_sec: f64,
    /// 引导星总滑动时长（秒）
    pub duration_sec: f64,
    /// 滑星本体是否为 Break（`b` 写在滑星尾）
    pub is_break: bool,
    /// 滑星本体是否为 EX
    pub is_ex: bool,
    /// 是否为地雷滑星（Alpha `m`）
    pub is_mine: bool,
    /// Alpha：该滑条轨道是否为假轨（由 `<FAKE*...>` 决定）
    #[serde(default)]
    pub is_fake: bool,
    /// Alpha：该滑条分支的独立贴图覆盖（`~[bar.png]`）
    #[serde(default)]
    pub image_override: Option<String>,
    /// 原始文本片段（用于诊断展示）
    pub raw: String,
}

impl SlideTrack {
    pub fn start_time(&self, head_time: f64) -> f64 {
        head_time + self.wait_sec
    }

    pub fn end_time(&self, head_time: f64) -> f64 {
        head_time + self.wait_sec + self.duration_sec
    }

    pub fn is_wifi(&self) -> bool {
        self.segments.len() == 1 && matches!(self.segments[0].shape, SlideShape::Wifi)
    }

    pub fn end_endpoint(&self) -> Option<SlideEndpoint> {
        self.segments.last().map(|s| s.end)
    }

    pub fn uses_extended_geometry(&self) -> bool {
        self.segments.iter().any(|s| {
            s.start.is_d_zone()
                || s.start.is_touch()
                || s.end.is_d_zone()
                || s.end.is_touch()
                || matches!(
                    s.shape,
                    SlideShape::RevLoopP
                        | SlideShape::RevLoopQ
                        | SlideShape::OrbitP { .. }
                        | SlideShape::OrbitQ { .. }
                        | SlideShape::SpiralLeft { .. }
                        | SlideShape::SpiralRight { .. }
                        | SlideShape::SlideCode { .. }
                        | SlideShape::GrandV {
                            mid: SlideEndpoint::DButton(_) | SlideEndpoint::Touch(_)
                        }
                )
        })
    }
}

/// 单个音符对象（统一覆盖标准 Simai 与 Alpha 扩展属性）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// 谱面内唯一序号
    pub id: usize,
    pub kind: NoteKind,
    /// 判定时刻（秒）
    pub time_sec: f64,
    /// 所在节拍组序号
    pub group_index: usize,
    /// 外圈键位 1..=8（Touch/NoiseZone 时可为 0 或对应方位号）
    pub lane: u8,
    /// 触控区标识（Touch / TouchHold / NoiseZone / TouchSlide 使用）
    pub touch_pad: Option<PadId>,
    /// Hold / TouchHold / NoiseZone 持续时长（秒）
    pub hold_sec: f64,
    /// Slide 轨迹集合（同头多滑星可有多条）
    pub slides: Vec<SlideTrack>,
    /// Break 绝赞标记 (`b`)
    pub is_break: bool,
    /// EX 保护套标记 (`x`)
    pub is_ex: bool,
    /// 烟花特效标记 (`f`)
    pub is_hanabi: bool,
    /// Each 双押/多押标记
    pub is_each: bool,
    /// 伪双押标记（`` ` ``）
    pub is_fake_each: bool,
    /// 强制星星头 (`$`)
    pub is_force_star: bool,
    /// 假旋转星星头 (`$$`)
    pub is_fake_rotate: bool,
    /// 无头滑星 (`?`)
    pub is_slide_no_head: bool,
    /// 瞬现滑星 (`!`)
    pub is_slide_sudden: bool,
    /// Alpha：是否为 D 区外键 (`1d..8d`)
    pub is_d_lane: bool,
    /// Alpha：是否为地雷音符 (`m`)
    pub is_mine: bool,
    /// Alpha：头部是否为假音符（由 `<FAKE*...>` 或借用轨迹决定）
    pub is_fake: bool,
    /// Alpha：独立皮肤覆盖路径（`~[xxx.png]`）
    pub skin_override: Option<String>,
    /// Alpha：A/B/D/E 普通 Touch 的自定义极径覆盖（`~[0..10]`，单位为世界坐标）
    #[serde(default)]
    pub touch_radius: Option<f64>,
    /// Alpha：借用轨迹载体（`1~[1-5[4:1]]`、`1h[4:1]~[1>5[2:1]]`）
    #[serde(default)]
    pub borrowed_track: Option<SlideTrack>,
    /// 当前生效的标准 Simai HS 流速倍率
    pub hs: f64,
    /// Alpha 独立音符流编号（主流为 0，每个 `@* ... *@` / `@{...}` 递增）
    #[serde(default)]
    pub stream: i32,
    /// 源码定位
    pub span: SourceSpan,
    /// 原始音符文本
    pub raw: String,
}

impl Note {
    /// 音符的视觉/逻辑结束时刻（秒）。
    pub fn end_time_sec(&self) -> f64 {
        if let Some(bt) = &self.borrowed_track {
            return self.time_sec + bt.duration_sec.max(0.01);
        }
        match self.kind {
            NoteKind::Hold | NoteKind::TouchHold | NoteKind::NoiseZone => {
                self.time_sec + self.hold_sec.max(0.0)
            }
            NoteKind::Slide => self
                .slides
                .iter()
                .map(|s| s.end_time(self.time_sec))
                .fold(self.time_sec, f64::max),
            NoteKind::Tap | NoteKind::Touch => self.time_sec,
        }
    }

    /// 该音符是否计入标准物量与分数。
    pub fn counts_for_score(&self) -> bool {
        !self.is_fake
            && !self.is_mine
            && self.borrowed_track.is_none()
            && self.kind != NoteKind::NoiseZone
    }
}

/// 同一时间槽（逗号分隔）的节拍组。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimingPoint {
    pub index: usize,
    pub time_sec: f64,
    pub bpm: f64,
    pub divisor: f64,
    pub hs: f64,
    pub span: SourceSpan,
    /// 指向 `Chart::notes` 中的音符索引
    pub note_indices: Vec<usize>,
}

/// BPM 变化记录。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BpmChange {
    pub time_sec: f64,
    pub bpm: f64,
    pub span: SourceSpan,
}

/// HS 变化记录。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HsChange {
    pub time_sec: f64,
    pub hs: f64,
    pub span: SourceSpan,
}

/// Alpha 波形拍号标记（如 `@4/4`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSignatureMark {
    pub time_ms: i64,
    pub numerator: u32,
    pub denominator: u32,
    pub span: SourceSpan,
}

/// 解析后的完整谱面对象。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Chart {
    /// 首拍偏移（秒，对应 `&first`）
    pub first_offset_sec: f64,
    /// 所有时间槽（按时间有序）
    pub timing_points: Vec<TimingPoint>,
    /// 所有音符（按判定时间有序）
    pub notes: Vec<Note>,
    /// BPM 变化表
    pub bpm_changes: Vec<BpmChange>,
    /// HS 变化表
    pub hs_changes: Vec<HsChange>,
    /// 谱面逻辑结束时间（秒，含 E 标记或最后音符尾部）
    pub duration_sec: f64,
    /// Alpha 是否在本谱面中被启用
    pub alpha_enabled: bool,
    /// 规范化 Alpha 指令事件流（按源码顺序保存，覆盖全部音符/滤镜/字幕/显示/媒体命令）
    #[serde(default)]
    pub alpha_events: Vec<AlphaEvent>,
    /// Alpha 拍号标记
    pub time_signatures: Vec<TimeSignatureMark>,
}
