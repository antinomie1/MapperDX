//! 真实皮肤与官机光效贴图图集加载器（直接打包上游 DX/SD/通用光效 PNG，零代码假绘）。

use std::path::{Path, PathBuf};

use image::GenericImageView;
use image::imageops::FilterType;
use serde::{Deserialize, Serialize};

use crate::config::SkinPreset;

/// 图集尺寸（4096×4096 容纳全部 130+ DX/SD 皮肤 + 官机光效 + JUST 判定贴图，pad=8 防 Mipmap 渗色）。
pub const ATLAS_W: u32 = 4096;
pub const ATLAS_H: u32 = 4096;

/// 曲目背景封面图（用于播放器圆盘背景暗化合成，对标 MiaCode / 官机）。
#[derive(Debug, Clone)]
pub struct BackgroundImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 精灵唯一 ID（一一对应上游 MajdataViewAlpha / MajdataPlay 真实贴图文件）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpriteId {
    WhitePixel,
    Outline,
    JudgeArea,
    JudgeLineMagical,

    Tap,
    TapEach,
    TapBreak,
    TapEx,
    TapMine,

    Hold,
    HoldOn,
    HoldEach,
    HoldEachOn,
    HoldBreak,
    HoldBreakOn,
    HoldEx,
    HoldMine,
    HoldEnd,
    HoldEachEnd,
    HoldBreakEnd,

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
    TouchBorder2,
    TouchBorder3,
    TouchBorder2Each,
    TouchBorder3Each,
    TouchBreakBorder2,
    TouchBreakBorder3,

    TouchHold(u8),
    TouchHoldBorder,
    TouchHoldBreak(u8),
    TouchHoldBreakBorder,
    TouchHoldMine(u8),
    TouchHoldBorderMine,

    // 判定文字 & Slide JUST 横幅
    JudgePerfect,
    JudgeBreak,
    TouchJust,
    JustStrL,
    JustStrR,
    JustCurvL,
    JustCurvR,
    JustWifiU,
    JustWifiD,

    // 同押连接金弧 & 引导圆
    EachLine1,
    EachLine2,
    EachLine3,
    EachLine4,
    CircleGlow,

    // 官机判定爆炸光效 & 花火粒子 & Alpha 噪域
    HexBurst,
    BreakRingFlash,
    FireworkColor,
    FireworkRays,
    StarWhite,
    TouchEffRing,
    TouchEffPart1,
    TouchEffPart2,
    TouchHover,
}

impl SpriteId {
    pub const COUNT: usize = 129;

    pub fn index(self) -> usize {
        match self {
            Self::WhitePixel => 0,
            Self::Outline => 1,
            Self::JudgeArea => 2,
            Self::JudgeLineMagical => 3,
            Self::Tap => 4,
            Self::TapEach => 5,
            Self::TapBreak => 6,
            Self::TapEx => 7,
            Self::TapMine => 8,
            Self::Hold => 9,
            Self::HoldOn => 10,
            Self::HoldEach => 11,
            Self::HoldEachOn => 12,
            Self::HoldBreak => 13,
            Self::HoldBreakOn => 14,
            Self::HoldEx => 15,
            Self::HoldMine => 16,
            Self::HoldEnd => 17,
            Self::HoldEachEnd => 18,
            Self::HoldBreakEnd => 19,
            Self::Star => 20,
            Self::StarDouble => 21,
            Self::StarEach => 22,
            Self::StarEachDouble => 23,
            Self::StarBreak => 24,
            Self::StarBreakDouble => 25,
            Self::StarEx => 26,
            Self::StarExDouble => 27,
            Self::StarMine => 28,
            Self::StarMineDouble => 29,
            Self::Slide => 30,
            Self::SlideEach => 31,
            Self::SlideBreak => 32,
            Self::SlideMine => 33,
            Self::Wifi(k) => 34 + (k.min(10) as usize),
            Self::WifiEach(k) => 45 + (k.min(10) as usize),
            Self::WifiBreak(k) => 56 + (k.min(10) as usize),
            Self::WifiMine(k) => 67 + (k.min(10) as usize),
            Self::Touch => 78,
            Self::TouchEach => 79,
            Self::TouchBreak => 80,
            Self::TouchMine => 81,
            Self::TouchPoint => 82,
            Self::TouchPointEach => 83,
            Self::TouchBreakPoint => 84,
            Self::TouchBorder2 => 85,
            Self::TouchBorder3 => 86,
            Self::TouchBorder2Each => 87,
            Self::TouchBorder3Each => 88,
            Self::TouchBreakBorder2 => 89,
            Self::TouchBreakBorder3 => 90,
            Self::TouchHold(k) => 91 + (k.min(3) as usize),
            Self::TouchHoldBorder => 95,
            Self::TouchHoldBreak(k) => 96 + (k.min(3) as usize),
            Self::TouchHoldBreakBorder => 100,
            Self::TouchHoldMine(k) => 101 + (k.min(3) as usize),
            Self::TouchHoldBorderMine => 105,
            Self::JudgePerfect => 106,
            Self::JudgeBreak => 107,
            Self::TouchJust => 108,
            Self::JustStrL => 109,
            Self::JustStrR => 110,
            Self::JustCurvL => 111,
            Self::JustCurvR => 112,
            Self::JustWifiU => 113,
            Self::JustWifiD => 114,
            Self::EachLine1 => 115,
            Self::EachLine2 => 116,
            Self::EachLine3 => 117,
            Self::EachLine4 => 118,
            Self::CircleGlow => 119,
            Self::HexBurst => 120,
            Self::BreakRingFlash => 121,
            Self::FireworkColor => 122,
            Self::FireworkRays => 123,
            Self::StarWhite => 124,
            Self::TouchEffRing => 125,
            Self::TouchEffPart1 => 126,
            Self::TouchEffPart2 => 127,
            Self::TouchHover => 128,
        }
    }

    pub fn filename(self) -> Option<String> {
        let s = match self {
            Self::WhitePixel => return None,
            Self::Outline => "outline.png".into(),
            Self::JudgeArea => "judge_area.png".into(),
            Self::JudgeLineMagical => "JudgeLine_Magical.png".into(),
            Self::Tap => "tap.png".into(),
            Self::TapEach => "tap_each.png".into(),
            Self::TapBreak => "tap_break.png".into(),
            Self::TapEx => "tap_ex.png".into(),
            Self::TapMine => "tap_mine.png".into(),
            Self::Hold => "hold.png".into(),
            Self::HoldOn => "hold_on.png".into(),
            Self::HoldEach => "hold_each.png".into(),
            Self::HoldEachOn => "hold_each_on.png".into(),
            Self::HoldBreak => "hold_break.png".into(),
            Self::HoldBreakOn => "hold_break_on.png".into(),
            Self::HoldEx => "hold_ex.png".into(),
            Self::HoldMine => "hold_mine.png".into(),
            Self::HoldEnd => "Hold_End.png".into(),
            Self::HoldEachEnd => "Hold_Each_End.png".into(),
            Self::HoldBreakEnd => "Hold_Break_End.png".into(),
            Self::Star => "star.png".into(),
            Self::StarDouble => "star_double.png".into(),
            Self::StarEach => "star_each.png".into(),
            Self::StarEachDouble => "star_each_double.png".into(),
            Self::StarBreak => "star_break.png".into(),
            Self::StarBreakDouble => "star_break_double.png".into(),
            Self::StarEx => "star_ex.png".into(),
            Self::StarExDouble => "star_ex_double.png".into(),
            Self::StarMine => "star_mine.png".into(),
            Self::StarMineDouble => "star_mine_double.png".into(),
            Self::Slide => "slide.png".into(),
            Self::SlideEach => "slide_each.png".into(),
            Self::SlideBreak => "slide_break.png".into(),
            Self::SlideMine => "slide_mine.png".into(),
            Self::Wifi(k) => format!("wifi_{k}.png"),
            Self::WifiEach(k) => format!("wifi_each_{k}.png"),
            Self::WifiBreak(k) => format!("wifi_break_{k}.png"),
            Self::WifiMine(k) => format!("wifi_mine_{k}.png"),
            Self::Touch => "touch.png".into(),
            Self::TouchEach => "touch_each.png".into(),
            Self::TouchBreak => "touch_break.png".into(),
            Self::TouchMine => "touch_mine.png".into(),
            Self::TouchPoint => "touch_point.png".into(),
            Self::TouchPointEach => "touch_point_each.png".into(),
            Self::TouchBreakPoint => "touch_break_point.png".into(),
            Self::TouchBorder2 => "touch_border_2.png".into(),
            Self::TouchBorder3 => "touch_border_3.png".into(),
            Self::TouchBorder2Each => "touch_border_2_each.png".into(),
            Self::TouchBorder3Each => "touch_border_3_each.png".into(),
            Self::TouchBreakBorder2 => "touch_break_border_2.png".into(),
            Self::TouchBreakBorder3 => "touch_break_border_3.png".into(),
            Self::TouchHold(k) => format!("touchhold_{k}.png"),
            Self::TouchHoldBorder => "touchhold_border.png".into(),
            Self::TouchHoldBreak(k) => format!("touchhold_break_{k}.png"),
            Self::TouchHoldBreakBorder => "touchhold_break_border.png".into(),
            Self::TouchHoldMine(k) => format!("touchhold_{k}_mine.png"),
            Self::TouchHoldBorderMine => "touchhold_border_mine.png".into(),
            Self::JudgePerfect => "judge_text_cPerfect.png".into(),
            Self::JudgeBreak => "judge_text_break.png".into(),
            Self::TouchJust => "touch_just.png".into(),
            Self::JustStrL => "just_str_l.png".into(),
            Self::JustStrR => "just_str_r.png".into(),
            Self::JustCurvL => "just_curv_l.png".into(),
            Self::JustCurvR => "just_curv_r.png".into(),
            Self::JustWifiU => "just_wifi_u.png".into(),
            Self::JustWifiD => "just_wifi_d.png".into(),
            Self::EachLine1 => "EachLine1.png".into(),
            Self::EachLine2 => "EachLine2.png".into(),
            Self::EachLine3 => "EachLine3.png".into(),
            Self::EachLine4 => "EachLine4.png".into(),
            Self::CircleGlow => "Circle.png".into(),
            Self::HexBurst => "Hex.png".into(),
            Self::BreakRingFlash => "Break.png".into(),
            Self::FireworkColor => "Firework.png".into(),
            Self::FireworkRays => "Firework_new.png".into(),
            Self::StarWhite => "StarWhite.png".into(),
            Self::TouchEffRing => "TouchEff.png".into(),
            Self::TouchEffPart1 => "TouchEffparts_01.png".into(),
            Self::TouchEffPart2 => "TouchEffparts_02.png".into(),
            Self::TouchHover => "TouchHover.png".into(),
        };
        Some(s)
    }

    /// 针对超大尺寸柔光/花火贴图设定最优打包上限，保证单张 4096×4096 图集零遗漏容纳全部 128 张精灵。
    fn max_pack_dim(self) -> Option<u32> {
        match self {
            Self::BreakRingFlash
            | Self::FireworkColor
            | Self::FireworkRays
            | Self::JudgeLineMagical => Some(512),
            Self::TouchEffRing => Some(256),
            Self::EachLine1 | Self::EachLine2 | Self::EachLine3 | Self::EachLine4 => Some(768),
            Self::JustWifiU | Self::JustWifiD => Some(440),
            _ => None,
        }
    }

    pub fn all_packable() -> Vec<SpriteId> {
        let mut v = vec![
            Self::Outline,
            Self::JudgeArea,
            Self::JudgeLineMagical,
            Self::EachLine1,
            Self::EachLine2,
            Self::EachLine3,
            Self::EachLine4,
            Self::CircleGlow,
            Self::HexBurst,
            Self::BreakRingFlash,
            Self::FireworkColor,
            Self::FireworkRays,
            Self::StarWhite,
            Self::TouchEffRing,
            Self::TouchEffPart1,
            Self::TouchEffPart2,
            Self::TouchHover,
            Self::Tap,
            Self::TapEach,
            Self::TapBreak,
            Self::TapEx,
            Self::TapMine,
            Self::Hold,
            Self::HoldOn,
            Self::HoldEach,
            Self::HoldEachOn,
            Self::HoldBreak,
            Self::HoldBreakOn,
            Self::HoldEx,
            Self::HoldMine,
            Self::HoldEnd,
            Self::HoldEachEnd,
            Self::HoldBreakEnd,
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
            Self::TouchBorder2,
            Self::TouchBorder3,
            Self::TouchBorder2Each,
            Self::TouchBorder3Each,
            Self::TouchBreakBorder2,
            Self::TouchBreakBorder3,
            Self::TouchHoldBorder,
            Self::TouchHoldBreakBorder,
            Self::TouchHoldBorderMine,
            Self::JudgePerfect,
            Self::JudgeBreak,
            Self::TouchJust,
            Self::JustStrL,
            Self::JustStrR,
            Self::JustCurvL,
            Self::JustCurvR,
            Self::JustWifiU,
            Self::JustWifiD,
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

/// 精灵在 GPU 图集中的归一化 UV 矩形与原始宽高比。
#[derive(Debug, Clone, Copy, Default)]
pub struct AtlasEntry {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub width: u32,
    pub height: u32,
    pub loaded: bool,
}

impl AtlasEntry {
    pub fn aspect(&self) -> f32 {
        if self.height == 0 {
            1.0
        } else {
            self.width as f32 / self.height as f32
        }
    }
}

/// 打包后的完整皮肤 RGBA8 图集。
#[derive(Debug, Clone)]
pub struct SkinAtlas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub entries: Vec<AtlasEntry>,
    pub loaded_sprites: usize,
    pub skin_key: String,
}

impl SkinAtlas {
    /// 加载指定皮肤预设（DX/SD）与可选用户覆盖目录，将所有真实 PNG 打包进单张图集。
    pub fn load(preset: SkinPreset, custom_dir: Option<&Path>) -> Self {
        let builtin_root = default_skin_root();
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

        let mut search_dirs: Vec<PathBuf> = Vec::new();
        if let Some(c) = custom_dir
            && c.is_dir()
        {
            search_dirs.push(c.to_path_buf());
        }
        if let Some(root) = &builtin_root {
            let p_dir = root.join(preset_name);
            if p_dir.is_dir() {
                search_dirs.push(p_dir);
            }
            let dx_dir = root.join("dx");
            if dx_dir.is_dir() && preset != SkinPreset::Dx {
                search_dirs.push(dx_dir);
            }
            let common_dir = root.join("common");
            if common_dir.is_dir() {
                search_dirs.push(common_dir);
            }
        }

        let mut decoded: Vec<(SpriteId, u32, u32, Vec<u8>)> = Vec::new();
        for sprite in SpriteId::all_packable() {
            let Some(fname) = sprite.filename() else {
                continue;
            };
            for dir in &search_dirs {
                let p = dir.join(&fname);
                if p.is_file()
                    && let Ok(mut img) = image::open(&p)
                {
                    if let Some(max_d) = sprite.max_pack_dim() {
                        let (ow, oh) = img.dimensions();
                        if ow > max_d || oh > max_d {
                            img = img.resize(max_d, max_d, FilterType::Triangle);
                        }
                    }
                    let (w, h) = img.dimensions();
                    let rgba = img.to_rgba8();
                    decoded.push((sprite, w, h, rgba.into_raw()));
                    break;
                }
            }
        }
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
            loaded: true,
        };

        let pad = 8u32;
        let mut cur_x = 12u32;
        let mut cur_y = 8u32;
        let mut shelf_h = 8u32;
        let mut loaded_sprites = 0usize;

        for (sprite, sw, sh, raw) in decoded {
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
            entries[sprite.index()] = AtlasEntry {
                u0: (cur_x as f32 + 0.5) / atlas_w as f32,
                v0: (cur_y as f32 + 0.5) / atlas_h as f32,
                u1: ((cur_x + sw) as f32 - 0.5) / atlas_w as f32,
                v1: ((cur_y + sh) as f32 - 0.5) / atlas_h as f32,
                width: sw,
                height: sh,
                loaded: true,
            };
            cur_x += sw + pad;
            shelf_h = shelf_h.max(sh);
            loaded_sprites += 1;
        }

        Self {
            width: atlas_w,
            height: atlas_h,
            pixels,
            entries,
            loaded_sprites,
            skin_key,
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
                SpriteId::JudgeLineMagical => SpriteId::Outline,
                _ => SpriteId::WhitePixel,
            };
            self.entries[fallback.index()]
        }
    }
}

/// 自动查找内置 `assets/skin` 根目录（按可执行文件同级 -> 工作目录 -> 开发工作区探测）。
pub fn default_skin_root() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in ["assets/skin", "../assets/skin", "../../assets/skin"] {
            let p = dir.join(rel);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    let cwd = PathBuf::from("assets/skin");
    if cwd.is_dir() {
        return Some(cwd);
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skin");
    if manifest.is_dir() {
        return Some(manifest);
    }
    None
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
