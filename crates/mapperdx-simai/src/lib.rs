//! `mapperdx-simai`：纯 Rust、零 GUI 依赖的高性能 maimaiDX 谱面核心库。
//!
//! 提供：
//! - 完整 `maidata.txt` 文档模型与序列化
//! - 完整标准 Simai 语法解析（带精确行列源码定位与诊断）
//! - 可开关的 Alpha 扩展语法解析（默认关闭）
//! - 33 触控区与全形态 Slide 轨迹几何求解（弧长均匀参数化）
//! - 谱面物量统计、密度曲线与常用制谱变换（镜像、旋转、拍子整理、去特效）

pub mod alpha;
pub mod document;
pub mod geometry;
pub mod model;
pub mod parser;
pub mod sfx;
pub mod slide_geom;
pub mod stats;
pub mod transform;

pub use alpha::{
    AlphaCurve, AlphaEvent, AlphaKind, AlphaSubtitle, AlphaTarget, AlphaValue, apply_fake_flags,
    parse_alpha_command, starts_alpha_command,
};

pub use document::{ChartMediaPaths, Difficulty, MaidataDocument, discover_chart_media};
pub use geometry::{PadId, Vec2, button_angle_rad, button_pos, pad_center, pad_radius};
pub use model::*;
pub use parser::{ParseOptions, ParseOutput, parse_chart};
pub use sfx::{SfxEvent, SfxKind, build_sfx_events};
pub use stats::{ChartStats, DensityBucket, compute_stats};
pub use transform::{
    ChartBookmark, MirrorAxis, auto_complete_durations, collect_follow_spans, cursor_to_time,
    extract_bookmarks, format_chart_beats, mirror_chart_text, normalize_chart_text,
    normalize_fullwidth, reset_to_lane_one, rotate_chart_text, selection_beat_summary,
    strip_alpha_syntax, time_to_cursor,
};
