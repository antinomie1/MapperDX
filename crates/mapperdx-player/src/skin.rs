//! 真实皮肤、NoteGuide、街机判定光效与花火彩球图集加载器。
//!
//! - 所有资产均加载自真实上游 PNG（DX / SD / `assets/background` / `assets/noteguide` / `assets/judge_effects` / `assets/fireworks`）
//! - 严格保留每个精灵的原始像素尺寸 (`orig_w`, `orig_h`) 与非透明裁剪盒 (`nonTransparentBounds`)，
//!   确保在 540 逻辑空间下保持 1:1 精确比例
//! - 对需要预着色的街机判定特效（`touch_circle`、`touch_part_01/02`）进行预着色，并统一转换为 Premultiplied Alpha 供 `sprite.wgsl` 零暗边采样

use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use image::{GenericImageView, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::config::SkinPreset;

/// 4096×4096 图集（pad = 8 防 Mipmap 渗色），完整容纳全部 140+ 真实贴图。
pub const ATLAS_W: u32 = 4096;
pub const ATLAS_H: u32 = 4096;

/// 曲目背景封面图或花火独立贴图。
#[derive(Debug, Clone)]
pub struct BackgroundImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 精灵唯一 ID（覆盖全 22 层视觉素材）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpriteId {
    WhitePixel,
    Outline,
    OutlineArea,
    OutlineAreaLabeled,
    JudgeLineMagical,

    Tap,
    TapEach,
    TapBreak,
    TapEx,
    TapMine,

    Hold,
    HoldOn,
    HoldOff,
    HoldEach,
    HoldEachOn,
    HoldBreak,
    HoldBreakOn,
    HoldEx,
    HoldMine,

    Star,
    StarDouble,
    StarEach,
    StarEachDouble,
    StarBreak,
    StarBreakDouble,
    StarEx,
    StarExDouble,
    StarMine,
    StarMineDouble,

    Slide,
    SlideEach,
    SlideBreak,
    SlideMine,

    Wifi(u8),
    WifiEach(u8),
    WifiBreak(u8),
    WifiMine(u8),

    Touch,
    TouchEach,
    TouchBreak,
    TouchMine,
    TouchPoint,
    TouchPointEach,
    TouchBreakPoint,
    TouchPointMine,
    TouchBorder2,
    TouchBorder3,
    TouchBorder2Each,
    TouchBorder3Each,
    TouchBreakBorder2,
    TouchBreakBorder3,
    TouchBorder2Mine,
    TouchBorder3Mine,

    TouchHold(u8),
    TouchHoldBorder,
    TouchHoldBreak(u8),
    TouchHoldBreakBorder,
    TouchHoldMine(u8),
    TouchHoldBorderMine,

    // NoteGuide 同心引导弧 & Hold 尾引导 & Each 连线
    NoteGuideNormal,
    NoteGuideEach,
    NoteGuideBreak,
    NoteGuideSlide,
    NoteGuideMine,
    HoldEnd,
    HoldEachEnd,
    HoldBreakEnd,
    HoldMineEnd,
    EachLine1,
    EachLine2,
    EachLine3,
    EachLine4,

    // 真实判定特效贴图 (`assets/judge_effects/`)
    JudgeEffectTap,
    JudgeEffectTapBreak,
    JudgeEffectHoldSustain,
    JudgeEffectTouchCircle,
    JudgeEffectTouchPart01,
    JudgeEffectTouchPart02,

    // 判定文字 & Slide JUST 形状横幅
    JudgeTextNormal,
    JudgeTextBreak,
    TouchJust,
    JustStrL,
    JustStrR,
    JustCurvL,
    JustCurvR,
    JustWifiU,
    JustWifiD,

    // Alpha 噪域悬停
    TouchHover,
}

impl SpriteId {
    pub const COUNT: usize = 139;

    pub fn index(self) -> usize {
        match self {
            Self::WhitePixel => 0,
            Self::Outline => 1,
            Self::OutlineArea => 2,
            Self::OutlineAreaLabeled => 3,
            Self::JudgeLineMagical => 4,
            Self::Tap => 5,
            Self::TapEach => 6,
            Self::TapBreak => 7,
            Self::TapEx => 8,
            Self::TapMine => 9,
            Self::Hold => 10,
            Self::HoldOn => 11,
            Self::HoldOff => 12,
            Self::HoldEach => 13,
            Self::HoldEachOn => 14,
            Self::HoldBreak => 15,
            Self::HoldBreakOn => 16,
            Self::HoldEx => 17,
            Self::HoldMine => 18,
            Self::Star => 19,
            Self::StarDouble => 20,
            Self::StarEach => 21,
            Self::StarEachDouble => 22,
            Self::StarBreak => 23,
            Self::StarBreakDouble => 24,
            Self::StarEx => 25,
            Self::StarExDouble => 26,
            Self::StarMine => 27,
            Self::StarMineDouble => 28,
            Self::Slide => 29,
            Self::SlideEach => 30,
            Self::SlideBreak => 31,
            Self::SlideMine => 32,
            Self::Wifi(k) => 33 + (k.min(10) as usize),
            Self::WifiEach(k) => 44 + (k.min(10) as usize),
            Self::WifiBreak(k) => 55 + (k.min(10) as usize),
            Self::WifiMine(k) => 66 + (k.min(10) as usize),
            Self::Touch => 77,
            Self::TouchEach => 78,
            Self::TouchBreak => 79,
            Self::TouchMine => 80,
            Self::TouchPoint => 81,
            Self::TouchPointEach => 82,
            Self::TouchBreakPoint => 83,
            Self::TouchPointMine => 84,
            Self::TouchBorder2 => 85,
            Self::TouchBorder3 => 86,
            Self::TouchBorder2Each => 87,
            Self::TouchBorder3Each => 88,
            Self::TouchBreakBorder2 => 89,
            Self::TouchBreakBorder3 => 90,
            Self::TouchBorder2Mine => 91,
            Self::TouchBorder3Mine => 92,
            Self::TouchHold(k) => 93 + (k.min(3) as usize),
            Self::TouchHoldBorder => 97,
            Self::TouchHoldBreak(k) => 98 + (k.min(3) as usize),
            Self::TouchHoldBreakBorder => 102,
            Self::TouchHoldMine(k) => 103 + (k.min(3) as usize),
            Self::TouchHoldBorderMine => 107,
            Self::NoteGuideNormal => 108,
            Self::NoteGuideEach => 109,
            Self::NoteGuideBreak => 110,
            Self::NoteGuideSlide => 111,
            Self::NoteGuideMine => 112,
            Self::HoldEnd => 113,
            Self::HoldEachEnd => 114,
            Self::HoldBreakEnd => 115,
            Self::HoldMineEnd => 116,
            Self::EachLine1 => 117,
            Self::EachLine2 => 118,
            Self::EachLine3 => 119,
            Self::EachLine4 => 120,
            Self::JudgeEffectTap => 121,
            Self::JudgeEffectTapBreak => 122,
            Self::JudgeEffectHoldSustain => 123,
            Self::JudgeEffectTouchCircle => 124,
            Self::JudgeEffectTouchPart01 => 125,
            Self::JudgeEffectTouchPart02 => 126,
            Self::JudgeTextNormal => 127,
            Self::JudgeTextBreak => 128,
            Self::TouchJust => 129,
            Self::JustStrL => 130,
            Self::JustStrR => 131,
            Self::JustCurvL => 132,
            Self::JustCurvR => 133,
            Self::JustWifiU => 134,
            Self::JustWifiD => 135,
            Self::TouchHover => 136,
        }
    }

    fn source_spec(self) -> Option<(&'static str, String)> {
        let (bucket, name): (&'static str, String) = match self {
            Self::WhitePixel => return None,
            Self::Outline => ("background", "outline.png".into()),
            Self::OutlineArea => ("background", "outline_area.png".into()),
            Self::OutlineAreaLabeled => ("background", "outline_area_labeled.png".into()),
            Self::JudgeLineMagical => ("background", "JudgeLine_Magical.png".into()),

            Self::Tap => ("skin", "tap.png".into()),
            Self::TapEach => ("skin", "tap_each.png".into()),
            Self::TapBreak => ("skin", "tap_break.png".into()),
            Self::TapEx => ("skin", "tap_ex.png".into()),
            Self::TapMine => ("skin", "tap_mine.png".into()),

            Self::Hold => ("skin", "hold.png".into()),
            Self::HoldOn => ("skin", "hold_on.png".into()),
            Self::HoldOff => ("skin", "hold_off.png".into()),
            Self::HoldEach => ("skin", "hold_each.png".into()),
            Self::HoldEachOn => ("skin", "hold_each_on.png".into()),
            Self::HoldBreak => ("skin", "hold_break.png".into()),
            Self::HoldBreakOn => ("skin", "hold_break_on.png".into()),
            Self::HoldEx => ("skin", "hold_ex.png".into()),
            Self::HoldMine => ("skin", "hold_mine.png".into()),

            Self::Star => ("skin", "star.png".into()),
            Self::StarDouble => ("skin", "star_double.png".into()),
            Self::StarEach => ("skin", "star_each.png".into()),
            Self::StarEachDouble => ("skin", "star_each_double.png".into()),
            Self::StarBreak => ("skin", "star_break.png".into()),
            Self::StarBreakDouble => ("skin", "star_break_double.png".into()),
            Self::StarEx => ("skin", "star_ex.png".into()),
            Self::StarExDouble => ("skin", "star_ex_double.png".into()),
            Self::StarMine => ("skin", "star_mine.png".into()),
            Self::StarMineDouble => ("skin", "star_mine_double.png".into()),

            Self::Slide => ("skin", "slide.png".into()),
            Self::SlideEach => ("skin", "slide_each.png".into()),
            Self::SlideBreak => ("skin", "slide_break.png".into()),
            Self::SlideMine => ("skin", "slide_mine.png".into()),

            Self::Wifi(k) => ("skin", format!("wifi_{k}.png")),
            Self::WifiEach(k) => ("skin", format!("wifi_each_{k}.png")),
            Self::WifiBreak(k) => ("skin", format!("wifi_break_{k}.png")),
            Self::WifiMine(k) => ("skin", format!("wifi_mine_{k}.png")),

            Self::Touch => ("skin", "touch.png".into()),
            Self::TouchEach => ("skin", "touch_each.png".into()),
            Self::TouchBreak => ("skin", "touch_break.png".into()),
            Self::TouchMine => ("skin", "touch_mine.png".into()),
            Self::TouchPoint => ("skin", "touch_point.png".into()),
            Self::TouchPointEach => ("skin", "touch_point_each.png".into()),
            Self::TouchBreakPoint => ("skin", "touch_break_point.png".into()),
            Self::TouchPointMine => ("skin", "touch_point_mine.png".into()),
            Self::TouchBorder2 => ("skin", "touch_border_2.png".into()),
            Self::TouchBorder3 => ("skin", "touch_border_3.png".into()),
            Self::TouchBorder2Each => ("skin", "touch_border_2_each.png".into()),
            Self::TouchBorder3Each => ("skin", "touch_border_3_each.png".into()),
            Self::TouchBreakBorder2 => ("skin", "touch_break_border_2.png".into()),
            Self::TouchBreakBorder3 => ("skin", "touch_break_border_3.png".into()),
            Self::TouchBorder2Mine => ("skin", "touch_border_2_mine.png".into()),
            Self::TouchBorder3Mine => ("skin", "touch_border_3_mine.png".into()),

            Self::TouchHold(k) => ("skin", format!("touchhold_{k}.png")),
            Self::TouchHoldBorder => ("skin", "touchhold_border.png".into()),
            Self::TouchHoldBreak(k) => ("skin", format!("touchhold_break_{k}.png")),
            Self::TouchHoldBreakBorder => ("skin", "touchhold_break_border.png".into()),
            Self::TouchHoldMine(k) => ("skin", format!("touchhold_{k}_mine.png")),
            Self::TouchHoldBorderMine => ("skin", "touchhold_border_mine.png".into()),

            Self::NoteGuideNormal => ("noteguide", "Normal.png".into()),
            Self::NoteGuideEach => ("noteguide", "Each.png".into()),
            Self::NoteGuideBreak => ("noteguide", "Break.png".into()),
            Self::NoteGuideSlide => ("noteguide", "Slide.png".into()),
            Self::NoteGuideMine => ("noteguide", "Mine.png".into()),
            Self::HoldEnd => ("noteguide", "Hold_End.png".into()),
            Self::HoldEachEnd => ("noteguide", "Hold_Each_End.png".into()),
            Self::HoldBreakEnd => ("noteguide", "Hold_Break_End.png".into()),
            Self::HoldMineEnd => ("noteguide", "Hold_Mine_End.png".into()),
            Self::EachLine1 => ("noteguide", "EachLine1.png".into()),
            Self::EachLine2 => ("noteguide", "EachLine2.png".into()),
            Self::EachLine3 => ("noteguide", "EachLine3.png".into()),
            Self::EachLine4 => ("noteguide", "EachLine4.png".into()),

            Self::JudgeEffectTap => ("judge_effects", "judge_effect_tap.png".into()),
            Self::JudgeEffectTapBreak => ("judge_effects", "judge_effect_tap_break.png".into()),
            Self::JudgeEffectHoldSustain => {
                ("judge_effects", "judge_effect_hold_sustain_circle.png".into())
            }
            Self::JudgeEffectTouchCircle => {
                ("judge_effects", "judge_effect_touch_circle.png".into())
            }
            Self::JudgeEffectTouchPart01 => {
                ("judge_effects", "judge_effect_touch_part_01.png".into())
            }
            Self::JudgeEffectTouchPart02 => {
                ("judge_effects", "judge_effect_touch_part_02.png".into())
            }

            Self::JudgeTextNormal => ("skin", "judge_text_normal.png".into()),
            Self::JudgeTextBreak => ("skin", "judge_text_break.png".into()),
            Self::TouchJust => ("skin", "touch_just.png".into()),
            Self::JustStrL => ("skin", "just_str_l.png".into()),
            Self::JustStrR => ("skin", "just_str_r.png".into()),
            Self::JustCurvL => ("skin", "just_curv_l.png".into()),
            Self::JustCurvR => ("skin", "just_curv_r.png".into()),
            Self::JustWifiU => ("skin", "just_wifi_u.png".into()),
            Self::JustWifiD => ("skin", "just_wifi_d.png".into()),
            Self::TouchHover => ("judge_effects", "TouchHover.png".into()),
        };
        Some((bucket, name))
    }

    /// 控制超大背景/引导图的打包上限，保证单张 4096×4096 图集 100% 装下所有贴图且高清锐利。
    fn max_pack_dim(self) -> Option<u32> {
        match self {
            Self::Outline => Some(1080),
            Self::OutlineArea | Self::OutlineAreaLabeled | Self::JudgeLineMagical => Some(768),
            // 加载 noteguide 时即缩放到 0.5x（540×540 / 490×490）
            Self::NoteGuideNormal
            | Self::NoteGuideEach
            | Self::NoteGuideBreak
            | Self::NoteGuideSlide
            | Self::NoteGuideMine => Some(540),
            Self::EachLine1 | Self::EachLine2 | Self::EachLine3 | Self::EachLine4 => Some(490),
            Self::JudgeEffectTouchCircle => Some(384),
            _ => None,
        }
    }

    /// 是否裁剪透明边缘（判定字与六边形特效需要精确内容尺寸）。
    fn crop_opaque_bounds(self) -> bool {
        matches!(
            self,
            Self::JudgeEffectTap
                | Self::JudgeEffectTapBreak
                | Self::JudgeTextNormal
                | Self::JudgeTextBreak
        )
    }

    /// 贴图预着色（touch 判定贴图自带金色 tint）。
    fn pre_tint(self) -> Option<[f32; 3]> {
        match self {
            Self::JudgeEffectTouchCircle => Some([1.0, 0.9943893, 0.4669811]),
            Self::JudgeEffectTouchPart01 | Self::JudgeEffectTouchPart02 => {
                Some([1.0, 0.9000474, 0.4666667])
            }
            _ => None,
        }
    }

    pub fn all_packable() -> Vec<SpriteId> {
        let mut v = vec![
            Self::Outline,
            Self::OutlineArea,
            Self::OutlineAreaLabeled,
            Self::JudgeLineMagical,
            Self::NoteGuideNormal,
            Self::NoteGuideEach,
            Self::NoteGuideBreak,
            Self::NoteGuideSlide,
            Self::NoteGuideMine,
            Self::EachLine1,
            Self::EachLine2,
            Self::EachLine3,
            Self::EachLine4,
            Self::HoldEnd,
            Self::HoldEachEnd,
            Self::HoldBreakEnd,
            Self::HoldMineEnd,
            Self::JudgeEffectTap,
            Self::JudgeEffectTapBreak,
            Self::JudgeEffectHoldSustain,
            Self::JudgeEffectTouchCircle,
            Self::JudgeEffectTouchPart01,
            Self::JudgeEffectTouchPart02,
            Self::JudgeTextNormal,
            Self::JudgeTextBreak,
            Self::TouchJust,
            Self::JustStrL,
            Self::JustStrR,
            Self::JustCurvL,
            Self::JustCurvR,
            Self::JustWifiU,
            Self::JustWifiD,
            Self::TouchHover,
            Self::Tap,
            Self::TapEach,
            Self::TapBreak,
            Self::TapEx,
            Self::TapMine,
            Self::Hold,
            Self::HoldOn,
            Self::HoldOff,
            Self::HoldEach,
            Self::HoldEachOn,
            Self::HoldBreak,
            Self::HoldBreakOn,
            Self::HoldEx,
            Self::HoldMine,
            Self::Star,
            Self::StarDouble,
            Self::StarEach,
            Self::StarEachDouble,
            Self::StarBreak,
            Self::StarBreakDouble,
            Self::StarEx,
            Self::StarExDouble,
            Self::StarMine,
            Self::StarMineDouble,
            Self::Slide,
            Self::SlideEach,
            Self::SlideBreak,
            Self::SlideMine,
            Self::Touch,
            Self::TouchEach,
            Self::TouchBreak,
            Self::TouchMine,
            Self::TouchPoint,
            Self::TouchPointEach,
            Self::TouchBreakPoint,
            Self::TouchPointMine,
            Self::TouchBorder2,
            Self::TouchBorder3,
            Self::TouchBorder2Each,
            Self::TouchBorder3Each,
            Self::TouchBreakBorder2,
            Self::TouchBreakBorder3,
            Self::TouchBorder2Mine,
            Self::TouchBorder3Mine,
            Self::TouchHoldBorder,
            Self::TouchHoldBreakBorder,
            Self::TouchHoldBorderMine,
        ];
        for k in 0..=10 {
            v.push(Self::Wifi(k));
            v.push(Self::WifiEach(k));
            v.push(Self::WifiBreak(k));
            v.push(Self::WifiMine(k));
        }
        for k in 0..=3 {
            v.push(Self::TouchHold(k));
            v.push(Self::TouchHoldBreak(k));
            v.push(Self::TouchHoldMine(k));
        }
        v
    }
}

/// 精灵在 GPU 图集中的归一化 UV 矩形与逻辑/源像素尺寸。
#[derive(Debug, Clone, Copy, Default)]
pub struct AtlasEntry {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    /// 打包进图集的实际像素宽/高
    pub width: u32,
    pub height: u32,
    /// 源图像宽/高（用于按 `width * scale` 换算逻辑像素）
    pub source_width: f32,
    pub source_height: f32,
    pub loaded: bool,
}

impl AtlasEntry {
    #[inline]
    pub fn aspect(&self) -> f32 {
        if self.source_height <= 0.0 {
            1.0
        } else {
            self.source_width / self.source_height
        }
    }
}

/// 官机标准烟花所需的 4 张贴图（`assets/fireworks/standard/`）。
#[derive(Debug, Clone)]
pub struct StandardFireworkTextures {
    pub star: BackgroundImage,
    pub rays: BackgroundImage,
    pub ring_mask: BackgroundImage,
    pub ring_color: BackgroundImage,
}

/// 打包后的完整皮肤 Premultiplied RGBA8 图集 + 花火贴图。
#[derive(Debug, Clone)]
pub struct SkinAtlas {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA8 纹理像素数据
    pub pixels: Vec<u8>,
    pub entries: Vec<AtlasEntry>,
    pub loaded_sprites: usize,
    pub skin_key: String,
    /// Modern Firework 彩球贴图（512×512 Opaque RGB）
    pub firework_color_ball: Option<BackgroundImage>,
    /// Standard 官机烟花贴图集
    pub standard_firework: Option<StandardFireworkTextures>,
}

fn crop_non_transparent(rgba: &RgbaImage) -> (RgbaImage, u32, u32) {
    let (w, h) = rgba.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for y in 0..h {
        for x in 0..w {
            if rgba.get_pixel(x, y)[3] > 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                found = true;
            }
        }
    }
    if !found {
        return (rgba.clone(), w, h);
    }
    let cw = max_x - min_x + 1;
    let ch = max_y - min_y + 1;
    let cropped = image::imageops::crop_imm(rgba, min_x, min_y, cw, ch).to_image();
    (cropped, cw, ch)
}

fn tint_and_premultiply(mut raw: Vec<u8>, tint: Option<[f32; 3]>) -> Vec<u8> {
    for px in raw.as_chunks_mut::<4>().0 {
        let a = px[3] as f32 / 255.0;
        let (mut r, mut g, mut b) = (px[0] as f32, px[1] as f32, px[2] as f32);
        if let Some([tr, tg, tb]) = tint {
            r *= tr;
            g *= tg;
            b *= tb;
        }
        px[0] = (r * a).round().clamp(0.0, 255.0) as u8;
        px[1] = (g * a).round().clamp(0.0, 255.0) as u8;
        px[2] = (b * a).round().clamp(0.0, 255.0) as u8;
    }
    raw
}

impl SkinAtlas {
    /// 加载指定皮肤预设（DX/SD）与可选用户覆盖目录，将所有真实 PNG 打包进单张图集。
    pub fn load(preset: SkinPreset, custom_dir: Option<&Path>) -> Self {
        let assets_root = default_assets_root();
        let skin_root = assets_root.as_ref().map(|r| r.join("skin"));
        let preset_name = match preset {
            SkinPreset::Dx => "dx",
            SkinPreset::Sd => "sd",
        };
        let skin_key = format!(
            "{}:{}",
            preset_name,
            custom_dir
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );

        let mut skin_dirs: Vec<PathBuf> = Vec::new();
        if let Some(c) = custom_dir
            && c.is_dir()
        {
            skin_dirs.push(c.to_path_buf());
        }
        if let Some(root) = &skin_root {
            let p_dir = root.join(preset_name);
            if p_dir.is_dir() {
                skin_dirs.push(p_dir);
            }
            let dx_dir = root.join("dx");
            if dx_dir.is_dir() && preset != SkinPreset::Dx {
                skin_dirs.push(dx_dir);
            }
        }

        let find_file = |bucket: &str, fname: &str| -> Option<PathBuf> {
            match bucket {
                "skin" => {
                    for d in &skin_dirs {
                        let p = d.join(fname);
                        if p.is_file() {
                            return Some(p);
                        }
                    }
                    None
                }
                "background" | "noteguide" | "judge_effects" => {
                    if let Some(root) = &assets_root {
                        let p = root.join(bucket).join(fname);
                        if p.is_file() {
                            return Some(p);
                        }
                    }
                    for d in &skin_dirs {
                        let p = d.join(fname);
                        if p.is_file() {
                            return Some(p);
                        }
                    }
                    None
                }
                _ => None,
            }
        };

        let packable = SpriteId::all_packable();
        let jobs: Vec<(SpriteId, &'static str, PathBuf)> = packable
            .into_iter()
            .filter_map(|sprite| {
                let (bucket, fname) = sprite.source_spec()?;
                let path = find_file(bucket, &fname)?;
                Some((sprite, bucket, path))
            })
            .collect();

        // 并行解码 PNG 显著降低冷启动延迟（无额外 crate，纯 std::thread::scope）
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 8);
        let chunk_size = jobs.len().div_ceil(threads).max(1);
        let mut decoded: Vec<(SpriteId, u32, u32, f32, f32, Vec<u8>)> =
            std::thread::scope(|scope| {
                let handles: Vec<_> = jobs
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || {
                            let mut part = Vec::with_capacity(chunk.len());
                            for (sprite, bucket, path) in chunk {
                                let Ok(img) = image::open(path) else {
                                    continue;
                                };
                                let (rgba, src_w, src_h) = if sprite.crop_opaque_bounds() {
                                    let r = img.to_rgba8();
                                    let (cropped, cw, ch) = crop_non_transparent(&r);
                                    (cropped, cw as f32, ch as f32)
                                } else {
                                    let (ow, oh) = img.dimensions();
                                    let (eff_w, eff_h) = if *bucket == "noteguide" {
                                        (
                                            (ow as f32 * 0.5).round().max(1.0),
                                            (oh as f32 * 0.5).round().max(1.0),
                                        )
                                    } else {
                                        (ow as f32, oh as f32)
                                    };
                                    let packed_img = if let Some(max_d) = sprite.max_pack_dim() {
                                        if ow > max_d || oh > max_d {
                                            img.resize(max_d, max_d, FilterType::Triangle)
                                                .to_rgba8()
                                        } else {
                                            img.to_rgba8()
                                        }
                                    } else if *bucket == "noteguide"
                                        && (ow != eff_w as u32 || oh != eff_h as u32)
                                    {
                                        img.resize_exact(
                                            eff_w as u32,
                                            eff_h as u32,
                                            FilterType::Triangle,
                                        )
                                        .to_rgba8()
                                    } else {
                                        img.to_rgba8()
                                    };
                                    (packed_img, eff_w, eff_h)
                                };
                                let (pw, ph) = rgba.dimensions();
                                let premul =
                                    tint_and_premultiply(rgba.into_raw(), sprite.pre_tint());
                                part.push((*sprite, pw, ph, src_w, src_h, premul));
                            }
                            part
                        })
                    })
                    .collect();
                let mut all = Vec::with_capacity(jobs.len());
                for h in handles {
                    if let Ok(part) = h.join() {
                        all.extend(part);
                    }
                }
                all
            });
        decoded.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.1.cmp(&a.1)));

        let atlas_w = ATLAS_W;
        let atlas_h = ATLAS_H;
        let mut pixels = vec![0u8; (atlas_w * atlas_h * 4) as usize];
        let mut entries = vec![AtlasEntry::default(); SpriteId::COUNT];

        // 左上角放置 4×4 纯白像素块
        for y in 2..6 {
            for x in 2..6 {
                let off = ((y * atlas_w + x) * 4) as usize;
                pixels[off..off + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        entries[SpriteId::WhitePixel.index()] = AtlasEntry {
            u0: 3.0 / atlas_w as f32,
            v0: 3.0 / atlas_h as f32,
            u1: 5.0 / atlas_w as f32,
            v1: 5.0 / atlas_h as f32,
            width: 2,
            height: 2,
            source_width: 2.0,
            source_height: 2.0,
            loaded: true,
        };

        let pad = 8u32;
        let mut cur_x = 12u32;
        let mut cur_y = 8u32;
        let mut shelf_h = 8u32;
        let mut loaded_sprites = 0usize;

        for (sprite, sw, sh, src_w, src_h, raw) in decoded {
            if cur_x + sw + pad > atlas_w {
                cur_x = pad;
                cur_y += shelf_h + pad;
                shelf_h = 0;
            }
            if cur_y + sh + pad > atlas_h {
                log::warn!("皮肤图集空间不足，跳过精灵 {:?}", sprite);
                continue;
            }
            for row in 0..sh {
                let src_off = (row * sw * 4) as usize;
                let dst_off = (((cur_y + row) * atlas_w + cur_x) * 4) as usize;
                pixels[dst_off..dst_off + (sw * 4) as usize]
                    .copy_from_slice(&raw[src_off..src_off + (sw * 4) as usize]);
            }
            // 复制 2px 四边与四角边界（pad = 8），防止线性采样、Mipmap 与 4-sample footprint 渗入透明黑边
            let copy_px = |pixels: &mut [u8], sx: u32, sy: u32, dx: u32, dy: u32| {
                let s = ((sy * atlas_w + sx) * 4) as usize;
                let d = ((dy * atlas_w + dx) * 4) as usize;
                let px = [pixels[s], pixels[s + 1], pixels[s + 2], pixels[s + 3]];
                pixels[d..d + 4].copy_from_slice(&px);
            };
            for b in 1..=2u32 {
                for x in 0..sw {
                    copy_px(&mut pixels, cur_x + x, cur_y, cur_x + x, cur_y - b);
                    copy_px(&mut pixels, cur_x + x, cur_y + sh - 1, cur_x + x, cur_y + sh - 1 + b);
                }
                for y in 0..sh {
                    copy_px(&mut pixels, cur_x, cur_y + y, cur_x - b, cur_y + y);
                    copy_px(&mut pixels, cur_x + sw - 1, cur_y + y, cur_x + sw - 1 + b, cur_y + y);
                }
                for bx in 1..=2u32 {
                    copy_px(&mut pixels, cur_x, cur_y, cur_x - bx, cur_y - b);
                    copy_px(&mut pixels, cur_x + sw - 1, cur_y, cur_x + sw - 1 + bx, cur_y - b);
                    copy_px(&mut pixels, cur_x, cur_y + sh - 1, cur_x - bx, cur_y + sh - 1 + b);
                    copy_px(&mut pixels, cur_x + sw - 1, cur_y + sh - 1, cur_x + sw - 1 + bx, cur_y + sh - 1 + b);
                }
            }
            // 使用精确像素边界 [cur_x, cur_x + sw]（无 0.5px 内缩，确保 1:1 像素对齐无外扩！）
            entries[sprite.index()] = AtlasEntry {
                u0: cur_x as f32 / atlas_w as f32,
                v0: cur_y as f32 / atlas_h as f32,
                u1: (cur_x + sw) as f32 / atlas_w as f32,
                v1: (cur_y + sh) as f32 / atlas_h as f32,
                width: sw,
                height: sh,
                source_width: src_w,
                source_height: src_h,
                loaded: true,
            };
            cur_x += sw + pad;
            shelf_h = shelf_h.max(sh);
            loaded_sprites += 1;
        }

        // 加载 Modern Firework 彩球贴图（预乘透明通道：
        // 强制 alpha=255 保留全辐射亮度供 Mipmap 模糊采样）
        let firework_color_ball = assets_root
            .as_ref()
            .map(|r| r.join("fireworks/color_ball.png"))
            .filter(|p| p.is_file())
            .and_then(|p| image::open(p).ok())
            .map(|img| {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let mut raw = rgba.into_raw();
                for px in raw.as_chunks_mut::<4>().0 {
                    px[3] = 255;
                }
                BackgroundImage {
                    width: w,
                    height: h,
                    rgba: raw,
                }
            });

        // 加载官机 Standard 烟花 4 张贴图（Premultiplied RGBA8）
        let load_premul = |rel: &str| -> Option<BackgroundImage> {
            let p = assets_root.as_ref()?.join(rel);
            let img = image::open(p).ok()?.to_rgba8();
            let (w, h) = img.dimensions();
            Some(BackgroundImage {
                width: w,
                height: h,
                rgba: tint_and_premultiply(img.into_raw(), None),
            })
        };
        let standard_firework = (|| {
            Some(StandardFireworkTextures {
                star: load_premul("fireworks/standard/star.png")?,
                rays: load_premul("fireworks/standard/rays.png")?,
                ring_mask: load_premul("fireworks/standard/ring_mask.png")?,
                ring_color: load_premul("fireworks/standard/ring_color.png")?,
            })
        })();

        Self {
            width: atlas_w,
            height: atlas_h,
            pixels,
            entries,
            loaded_sprites,
            skin_key,
            firework_color_ball,
            standard_firework,
        }
    }

    #[inline]
    pub fn entry(&self, id: SpriteId) -> AtlasEntry {
        let e = self.entries[id.index()];
        if e.loaded {
            e
        } else {
            let fallback = match id {
                SpriteId::TapEach | SpriteId::TapBreak | SpriteId::TapMine => SpriteId::Tap,
                SpriteId::HoldOn
                | SpriteId::HoldOff
                | SpriteId::HoldEach
                | SpriteId::HoldEachOn
                | SpriteId::HoldBreak
                | SpriteId::HoldBreakOn
                | SpriteId::HoldMine => SpriteId::Hold,
                SpriteId::StarDouble
                | SpriteId::StarEach
                | SpriteId::StarEachDouble
                | SpriteId::StarBreak
                | SpriteId::StarBreakDouble
                | SpriteId::StarMine
                | SpriteId::StarMineDouble => SpriteId::Star,
                SpriteId::SlideEach | SpriteId::SlideBreak | SpriteId::SlideMine => SpriteId::Slide,
                SpriteId::WifiEach(k) | SpriteId::WifiBreak(k) | SpriteId::WifiMine(k) => {
                    SpriteId::Wifi(k)
                }
                SpriteId::TouchEach | SpriteId::TouchBreak | SpriteId::TouchMine => SpriteId::Touch,
                SpriteId::TouchPointEach | SpriteId::TouchBreakPoint => SpriteId::TouchPoint,
                SpriteId::TouchHoldBreak(k) | SpriteId::TouchHoldMine(k) => SpriteId::TouchHold(k),
                SpriteId::TouchHoldBreakBorder | SpriteId::TouchHoldBorderMine => {
                    SpriteId::TouchHoldBorder
                }
                SpriteId::NoteGuideEach
                | SpriteId::NoteGuideBreak
                | SpriteId::NoteGuideSlide
                | SpriteId::NoteGuideMine => SpriteId::NoteGuideNormal,
                SpriteId::HoldEachEnd | SpriteId::HoldBreakEnd => SpriteId::HoldEnd,
                SpriteId::JudgeLineMagical => SpriteId::Outline,
                _ => SpriteId::WhitePixel,
            };
            self.entries[fallback.index()]
        }
    }
}

/// 自动查找内置 `assets/` 根目录。
pub fn default_assets_root() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in ["assets", "../assets", "../../assets"] {
            let p = dir.join(rel);
            if p.join("skin").is_dir() {
                return Some(p);
            }
        }
    }
    let cwd = PathBuf::from("assets");
    if cwd.join("skin").is_dir() {
        return Some(cwd);
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    if manifest.join("skin").is_dir() {
        return Some(manifest);
    }
    None
}

/// 自动查找内置 `assets/skin` 根目录。
pub fn default_skin_root() -> Option<PathBuf> {
    default_assets_root().map(|r| r.join("skin"))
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

/// 扫描指定皮肤根目录下的皮肤文件夹（至少包含 `tap.png`/`hold.png`/`star.png` 之一）。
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

/// 加载曲目封面图片（PNG/JPEG）为 RGBA8 背景对象（自动限宽 1080px 保持轻量）。
pub fn load_rgba_image(path: &Path) -> Result<BackgroundImage, String> {
    let mut img = image::open(path).map_err(|e| format!("读取图像失败: {e}"))?;
    let (ow, oh) = img.dimensions();
    if ow > 1080 || oh > 1080 {
        img = img.resize(1080, 1080, FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(BackgroundImage {
        width,
        height,
        rgba: rgba.into_raw(),
    })
}
