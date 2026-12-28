//! 皮肤配色方案与外部皮肤目录探测（兼容 MiaCode / Majdata 标准目录命名）。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::SkinPreset;

/// 音符与盘面高辨识度配色表（100% 原创 MIT 配色，DX 与 SD 双风格）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SkinPalette {
    pub background: [f32; 4],
    pub judge_ring: [f32; 4],
    pub sensor_dot: [f32; 4],
    pub tap_normal: [f32; 4],
    pub tap_each: [f32; 4],
    pub tap_break: [f32; 4],
    pub tap_ex_halo: [f32; 4],
    pub hold_normal: [f32; 4],
    pub hold_each: [f32; 4],
    pub hold_break: [f32; 4],
    pub star_normal: [f32; 4],
    pub star_each: [f32; 4],
    pub star_break: [f32; 4],
    pub slide_normal: [f32; 4],
    pub slide_each: [f32; 4],
    pub slide_break: [f32; 4],
    pub touch_normal: [f32; 4],
    pub touch_each: [f32; 4],
    pub touch_break: [f32; 4],
    pub touch_hold_quads: [[f32; 4]; 4],
    pub mine_color: [f32; 4],
    pub noise_warn: [f32; 4],
    pub noise_active: [f32; 4],
    pub guide_arc: [f32; 4],
    pub muri_pad_normal: [f32; 4],
    pub muri_pad_conflict: [f32; 4],
}

impl SkinPalette {
    pub fn for_preset(preset: SkinPreset) -> Self {
        match preset {
            SkinPreset::Dx => Self {
                background: [0.035, 0.043, 0.068, 1.0],
                judge_ring: [0.88, 0.93, 1.00, 0.72],
                sensor_dot: [0.95, 0.98, 1.00, 0.92],
                tap_normal: [1.00, 0.34, 0.67, 1.0],
                tap_each: [1.00, 0.84, 0.14, 1.0],
                tap_break: [1.00, 0.36, 0.14, 1.0],
                tap_ex_halo: [1.00, 0.97, 0.86, 0.88],
                hold_normal: [1.00, 0.30, 0.64, 0.95],
                hold_each: [1.00, 0.82, 0.12, 0.95],
                hold_break: [1.00, 0.38, 0.12, 0.96],
                star_normal: [0.22, 0.82, 1.00, 1.0],
                star_each: [1.00, 0.86, 0.18, 1.0],
                star_break: [1.00, 0.42, 0.15, 1.0],
                slide_normal: [0.20, 0.86, 1.00, 0.88],
                slide_each: [1.00, 0.88, 0.22, 0.90],
                slide_break: [1.00, 0.45, 0.16, 0.92],
                touch_normal: [0.26, 0.84, 1.00, 0.96],
                touch_each: [1.00, 0.86, 0.18, 0.96],
                touch_break: [1.00, 0.40, 0.14, 0.98],
                touch_hold_quads: [
                    [1.00, 0.28, 0.42, 0.95],
                    [1.00, 0.84, 0.16, 0.95],
                    [0.24, 0.88, 0.46, 0.95],
                    [0.22, 0.72, 1.00, 0.95],
                ],
                mine_color: [0.58, 0.14, 0.72, 0.95],
                noise_warn: [0.95, 0.25, 0.20, 0.34],
                noise_active: [1.00, 0.12, 0.22, 0.78],
                guide_arc: [1.00, 0.88, 0.30, 0.45],
                muri_pad_normal: [0.22, 0.85, 0.95, 0.26],
                muri_pad_conflict: [1.00, 0.18, 0.22, 0.58],
            },
            SkinPreset::Sd => Self {
                background: [0.025, 0.032, 0.055, 1.0],
                judge_ring: [0.76, 0.88, 1.00, 0.65],
                sensor_dot: [0.90, 0.96, 1.00, 0.88],
                tap_normal: [1.00, 0.42, 0.72, 1.0],
                tap_each: [1.00, 0.80, 0.10, 1.0],
                tap_break: [1.00, 0.28, 0.10, 1.0],
                tap_ex_halo: [1.00, 0.95, 0.78, 0.84],
                hold_normal: [0.98, 0.36, 0.68, 0.94],
                hold_each: [1.00, 0.78, 0.10, 0.94],
                hold_break: [1.00, 0.32, 0.10, 0.95],
                star_normal: [0.18, 0.74, 1.00, 1.0],
                star_each: [1.00, 0.82, 0.14, 1.0],
                star_break: [1.00, 0.36, 0.12, 1.0],
                slide_normal: [0.16, 0.78, 0.98, 0.86],
                slide_each: [1.00, 0.82, 0.16, 0.88],
                slide_break: [1.00, 0.40, 0.14, 0.90],
                touch_normal: [0.20, 0.78, 0.98, 0.94],
                touch_each: [1.00, 0.82, 0.14, 0.94],
                touch_break: [1.00, 0.36, 0.12, 0.96],
                touch_hold_quads: [
                    [0.98, 0.24, 0.36, 0.94],
                    [0.98, 0.78, 0.12, 0.94],
                    [0.20, 0.82, 0.42, 0.94],
                    [0.18, 0.66, 0.98, 0.94],
                ],
                mine_color: [0.50, 0.12, 0.65, 0.94],
                noise_warn: [0.92, 0.22, 0.18, 0.32],
                noise_active: [0.98, 0.10, 0.20, 0.76],
                guide_arc: [1.00, 0.84, 0.24, 0.42],
                muri_pad_normal: [0.20, 0.80, 0.92, 0.24],
                muri_pad_conflict: [1.00, 0.16, 0.20, 0.56],
            },
        }
    }
}

/// 探测到的外部皮肤包元数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinPackInfo {
    pub name: String,
    pub path: PathBuf,
    pub has_tap: bool,
    pub has_hold: bool,
    pub has_star: bool,
    pub has_slide: bool,
    pub has_touch: bool,
}

/// 扫描指定皮肤根目录下的外部自定义皮肤包（要求至少包含 `tap.png`/`hold.png`/`star.png` 之一）。
pub fn discover_skin_packs(root: &Path) -> Vec<SkinPackInfo> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return found;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let has_tap = p.join("tap.png").is_file();
        let has_hold = p.join("hold.png").is_file();
        let has_star = p.join("star.png").is_file();
        let has_slide = p.join("slide.png").is_file();
        let has_touch = p.join("touch.png").is_file();
        if has_tap || has_hold || has_star {
            found.push(SkinPackInfo {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: p,
                has_tap,
                has_hold,
                has_star,
                has_slide,
                has_touch,
            });
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// 加载自定义皮肤贴图或曲目封面图片（PNG/JPEG）为 RGBA8 像素数据。
pub fn load_rgba_image(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::open(path).map_err(|e| format!("读取图像失败: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, rgba.into_raw()))
}
