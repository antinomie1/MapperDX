//! 无理检测报告与可视化覆盖层数据结构。

use mapperdx_simai::{PadId, SourceSpan};
use serde::{Deserialize, Serialize};

/// 五类标准 maimaiDX 无理。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MuriKind {
    /// 内屏无理（滑星被其他操作提前蹭掉）
    SlideTooFast,
    /// 外键无理（滑星启动时蹭到同键外键）
    SlideHeadTap,
    /// 撞尾无理（滑星终点与外键撞击）
    TapOnSlide,
    /// 叠键无理（同键位或同触控区时间重叠）
    Overlap,
    /// 多押无理（同时需要超过 2 只手）
    MultiTouch,
}

impl MuriKind {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::SlideTooFast => "内屏无理",
            Self::SlideHeadTap => "外键无理",
            Self::TapOnSlide => "撞尾无理",
            Self::Overlap => "叠键无理",
            Self::MultiTouch => "多押无理",
        }
    }
}

/// 告警级别：明确无理 vs 潜在风险警告。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MuriAlertLevel {
    Muri,
    Warning,
}

/// 单条无理检测条目。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MuriDiagnostic {
    pub kind: MuriKind,
    pub level: MuriAlertLevel,
    /// 触发时刻（秒）
    pub time_sec: f64,
    /// 关联主音符 ID
    pub note_id: usize,
    /// 引发冲突的关联音符 ID（若有）
    pub cause_note_id: Option<usize>,
    /// 源码定位（便于点击跳转）
    pub span: SourceSpan,
    /// 时间差（毫秒，正值表示延后，负值表示提前）
    pub delta_ms: Option<f64>,
    /// 涉及的关键触控区
    pub pad: Option<PadId>,
    /// 简短中文标题
    pub title: String,
    /// 详细说明（含行号与时间差）
    pub detail: String,
}

/// 触控区激活时间窗（供播放器渲染实时无理垫片高亮）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PadWindow {
    pub pad: PadId,
    pub start_sec: f64,
    pub end_sec: f64,
    pub source_note_id: usize,
    pub is_muri_conflict: bool,
}

/// 分类计数摘要。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MuriSummary {
    pub total: usize,
    pub muri_count: usize,
    pub warning_count: usize,
    pub slide_too_fast: usize,
    pub slide_head_tap: usize,
    pub tap_on_slide: usize,
    pub overlap: usize,
    pub multi_touch: usize,
}

/// 完整无理分析报告。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MuriReport {
    pub diagnostics: Vec<MuriDiagnostic>,
    pub pad_windows: Vec<PadWindow>,
    pub summary: MuriSummary,
}

impl MuriReport {
    pub fn recompute_summary(&mut self) {
        let mut s = MuriSummary {
            total: self.diagnostics.len(),
            ..Default::default()
        };
        for d in &self.diagnostics {
            match d.level {
                MuriAlertLevel::Muri => s.muri_count += 1,
                MuriAlertLevel::Warning => s.warning_count += 1,
            }
            match d.kind {
                MuriKind::SlideTooFast => s.slide_too_fast += 1,
                MuriKind::SlideHeadTap => s.slide_head_tap += 1,
                MuriKind::TapOnSlide => s.tap_on_slide += 1,
                MuriKind::Overlap => s.overlap += 1,
                MuriKind::MultiTouch => s.multi_touch += 1,
            }
        }
        self.summary = s;
    }

    /// 生成可读中文文本报告（对齐 MaiMuriDX 习惯，附带 `分:秒F帧` 时间戳）。
    pub fn format_text_report(&self) -> String {
        if self.diagnostics.is_empty() {
            return "未检测到任何无理配置。".to_owned();
        }
        let mut out = format!(
            "无理分析完成：共 {} 项（无理 {} / 警告 {}）| 叠键 {} 撞尾 {} 外键 {} 内屏 {} 多押 {}\n",
            self.summary.total,
            self.summary.muri_count,
            self.summary.warning_count,
            self.summary.overlap,
            self.summary.tap_on_slide,
            self.summary.slide_head_tap,
            self.summary.slide_too_fast,
            self.summary.multi_touch,
        );
        for d in &self.diagnostics {
            let tag = match d.level {
                MuriAlertLevel::Muri => "无理",
                MuriAlertLevel::Warning => "警告",
            };
            out.push_str(&format!(
                "[{}] [{}][{}] L{}:C{} {}\n",
                format_time_60fps(d.time_sec),
                tag,
                d.kind.label_zh(),
                d.span.line,
                d.span.col,
                d.detail
            ));
        }
        out
    }
}

/// 将秒数格式化为 `mm:ssFff.ff`（以 60 FPS 为基准）。
pub fn format_time_60fps(sec: f64) -> String {
    let clamped = sec.max(0.0);
    let total_secs = clamped.floor() as u64;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    let frames = (clamped - total_secs as f64) * 60.0;
    format!("{mins:02}:{secs:02}F{frames:05.2}")
}
