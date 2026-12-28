//! `mapperdx-muri`：纯 Rust 高性能 maimaiDX 无理检测引擎。
//!
//! 行为规范参考 MaiMuriDX 与 MiaCode 无理检测体系，完整覆盖五类无理：
//! - 叠键无理 (`Overlap`)
//! - 撞尾无理 (`TapOnSlide`)
//! - 外键无理 (`SlideHeadTap`)
//! - 内屏无理 (`SlideTooFast`)
//! - 多押无理 (`MultiTouch`)

pub mod analyzer;
pub mod config;
pub mod types;

pub use analyzer::analyze_muri;
pub use config::MuriConfig;
pub use types::{
    MuriAlertLevel, MuriDiagnostic, MuriKind, MuriReport, MuriSummary, PadWindow, format_time_60fps,
};
