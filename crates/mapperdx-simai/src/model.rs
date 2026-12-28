//! Simai 与 Alpha 扩展语法的核心数据结构定义。

use serde::{Deserialize, Serialize};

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
    /// 对应谱面时间（秒），若已知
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

/// Slide 路径形状。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlideShape {
    /// 直线 `-`
    Straight,
    /// 短弧 `^`（自动选最短圆弧）
    ShortArc,
    /// 逆时针/左侧大弧 `<`
    ArcLeft,
    /// 顺时针/右侧大弧 `>`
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
    /// 指定拐点折线 `V`（经过 `mid_lane`）
    GrandV { mid_lane: u8 },
    /// 逆时针大绕环 `pp`
    BigLoopP,
    /// 顺时针大绕环 `qq`
    BigLoopQ,
    /// Alpha 螺旋滑星 `<<`
    SpiralLeft,
    /// Alpha 螺旋滑星 `>>`
    SpiralRight,
    /// Alpha SlideCode 路径指令序列（如 `1A3B5K7`）
    SlideCode { code: String },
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
}

/// 单段 Slide 轨迹（链式 Slide 由多个 `SlideSegment` 顺序拼接）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlideSegment {
    pub shape: SlideShape,
    pub start: SlideEndpoint,
    pub end: SlideEndpoint,
}

/// 单条完整的 Slide 轨迹（同头多条 Slide 会包含多个 `SlideTrack`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlideTrack {
    pub segments: Vec<SlideSegment>,
    /// 引导星等待时长（秒，默认 1 拍）
    pub wait_sec: f64,
    /// 引导星滑动时长（秒）
    pub duration_sec: f64,
    /// 滑星本体是否为 Break（`b` 写在滑星尾）
    pub is_break: bool,
    /// 滑星本体是否为 EX
    pub is_ex: bool,
    /// 是否为地雷滑星（Alpha `m`）
    pub is_mine: bool,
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
    /// 触控区标识（Touch / TouchHold / NoiseZone 使用）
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
    /// Alpha：是否为假音符（由 `<FAKE*TRUE>` 控制）
    pub is_fake: bool,
    /// Alpha：独立皮肤覆盖路径（`~[xxx.png]`）
    pub skin_override: Option<String>,
    /// 当前生效的 HS 流速倍率
    pub hs: f64,
    /// 当前生效的 Alpha 音符视觉覆盖快照
    pub alpha_visual: AlphaNoteVisual,
    /// 源码定位
    pub span: SourceSpan,
    /// 原始音符文本
    pub raw: String,
}

impl Note {
    /// 音符的视觉/逻辑结束时刻（秒）。
    pub fn end_time_sec(&self) -> f64 {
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
        !self.is_fake && !self.is_mine && self.kind != NoteKind::NoiseZone
    }
}

/// Alpha 音符级视觉与运动覆盖参数。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlphaNoteVisual {
    pub sv: f64,
    pub spawn_radius: Option<f64>,
    pub destroy_radius: Option<f64>,
    pub bounce_sec: Option<f64>,
    pub color: Option<[f32; 4]>,
    pub scale: [f32; 2],
    pub alpha: f32,
    pub angle_deg: f32,
}

impl Default for AlphaNoteVisual {
    fn default() -> Self {
        Self {
            sv: 1.0,
            spawn_radius: None,
            destroy_radius: None,
            bounce_sec: None,
            color: None,
            scale: [1.0, 1.0],
            alpha: 1.0,
            angle_deg: 0.0,
        }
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

/// Alpha 滤镜/画面特效类型（与 MajdataViewAlpha 对齐）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AlphaEffectKind {
    Gaussian,
    Neon,
    Trail,
    Fade,
    Flash,
    Brightness,
    Saturation,
    Contrast,
    Rainbow,
    Vignette,
    Zoom,
    Glitch,
    TvNoise,
    Hue,
    Tint,
    Move,
    Rotate,
    Flip,
    Shake,
    Shatter,
    RadialBlur,
    Ripple,
    Pixelate,
    LensDistort,
    Split,
    Kaleidoscope,
    Bloom,
    Invert,
    Posterize,
}

impl AlphaEffectKind {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_uppercase().as_str() {
            "GAUSSIAN" => Some(Self::Gaussian),
            "NEON" => Some(Self::Neon),
            "TRAIL" => Some(Self::Trail),
            "FADE" => Some(Self::Fade),
            "FLASH" => Some(Self::Flash),
            "BRIGHTNESS" => Some(Self::Brightness),
            "SATURATION" => Some(Self::Saturation),
            "CONTRAST" => Some(Self::Contrast),
            "RAINBOW" => Some(Self::Rainbow),
            "VIGNETTE" => Some(Self::Vignette),
            "ZOOM" => Some(Self::Zoom),
            "GLITCH" => Some(Self::Glitch),
            "TVNOISE" => Some(Self::TvNoise),
            "HUE" => Some(Self::Hue),
            "TINT" => Some(Self::Tint),
            "MOVE" => Some(Self::Move),
            "ROTATE" => Some(Self::Rotate),
            "FLIP" => Some(Self::Flip),
            "SHAKE" => Some(Self::Shake),
            "SHATTER" => Some(Self::Shatter),
            "RADIALBLUR" => Some(Self::RadialBlur),
            "RIPPLE" => Some(Self::Ripple),
            "PIXELATE" => Some(Self::Pixelate),
            "LENSDISTORT" => Some(Self::LensDistort),
            "SPLIT" => Some(Self::Split),
            "KALEIDOSCOPE" => Some(Self::Kaleidoscope),
            "BLOOM" => Some(Self::Bloom),
            "INVERT" => Some(Self::Invert),
            "POSTERIZE" => Some(Self::Posterize),
            _ => None,
        }
    }
}

/// Alpha 滤镜/特效触发模式。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AlphaEffectMode {
    /// 状态开启并平滑过渡到目标值
    StateOn { transition_sec: f64 },
    /// 状态关闭并平滑归零
    StateOff { transition_sec: f64 },
    /// 瞬时触发并在持续时间后恢复
    Instant { duration_sec: f64 },
    /// 包络（进入/保持/退出）
    Envelope {
        attack_sec: f64,
        hold_sec: f64,
        release_sec: f64,
    },
}

/// Alpha 画面滤镜事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlphaEffectEvent {
    pub time_sec: f64,
    pub kind: AlphaEffectKind,
    pub mode: AlphaEffectMode,
    /// 主强度（或角度/缩放）
    pub intensity: f32,
    /// 次参数（例如 Move 的 Y、Shake 的频率、Tint 透明度等）
    pub secondary: f32,
    /// 附加颜色（Tint 等）
    pub color: Option<[f32; 4]>,
    /// 附加开关（例如 Vignette 软边、Rotate 是否同步旋转 PV、Flip 仅音符层）
    pub flag: bool,
    pub span: SourceSpan,
}

/// Alpha 字幕样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubtitleStyle {
    Fade,
    Typewriter,
}

/// Alpha 字幕事件（`<TEXT*(...)>`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlphaSubtitleEvent {
    pub time_sec: f64,
    pub duration_sec: f64,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub font: String,
    pub index: u32,
    pub style: SubtitleStyle,
    pub transition_sec: f64,
    pub color: [f32; 4],
    pub origin_center: bool,
    pub span: SourceSpan,
}

/// Alpha 显示与媒体控制事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AlphaDisplayEventKind {
    JudgeLineColor {
        color: [f32; 4],
        transition_sec: f64,
    },
    JudgeLineStyle {
        style_id: u16,
        transition_sec: f64,
    },
    JudgeLineExpand {
        enabled: bool,
        transition_sec: f64,
        clockwise: bool,
    },
    ShowJudgeInfo {
        enabled: bool,
        transition_sec: f64,
    },
    ShowComboInfo {
        enabled: bool,
        transition_sec: f64,
    },
    ShowJudgeText {
        enabled: bool,
        transition_sec: f64,
    },
    OuterBrightness {
        value: f32,
        transition_sec: f64,
    },
    InnerBrightness {
        value: f32,
        transition_sec: f64,
    },
    ComboDisplay {
        mode: String,
        transition_sec: f64,
    },
    Audio {
        enabled: bool,
        path: Option<String>,
    },
    PvOverlay {
        enabled: bool,
        path: Option<String>,
        transition_sec: f64,
    },
}

/// 带时间戳的 Alpha 显示/媒体事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlphaDisplayEvent {
    pub time_sec: f64,
    pub kind: AlphaDisplayEventKind,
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
    /// Alpha 画面滤镜事件
    pub alpha_effects: Vec<AlphaEffectEvent>,
    /// Alpha 字幕事件
    pub alpha_subtitles: Vec<AlphaSubtitleEvent>,
    /// Alpha 显示与媒体事件
    pub alpha_display_events: Vec<AlphaDisplayEvent>,
    /// Alpha 拍号标记
    pub time_signatures: Vec<TimeSignatureMark>,
}
