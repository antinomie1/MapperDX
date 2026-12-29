//! 现代简洁深/浅双主题系统与 `longbridge/nsh` 原生语义令牌同步。
//!
//! 全部基础色彩均以 `AdaptiveColor` 静态定义，配合 `set_color_scheme(Appearance::Dark / Light)` 与
//! 独立区分的 `popover` / `accent` / `secondary` / `muted` 语义令牌，使所有按钮、菜单栏与弹窗在
//! 悬停（`hover:`）、按下（`active:`）及选中（`selected:`）状态下均有清晰、流畅的视觉反馈。

use nsh_base::tokens_of;
use nsh_core::element::{AdaptiveColor, set_color_scheme, set_tokens};
use nsh_core::platform::Appearance;
use nsh_core::prelude::Hsla;

#[derive(Debug, Clone, Copy)]
pub struct UiPalette {
    pub id: &'static str,
    pub label: &'static str,
    pub dark: bool,

    pub bg_app_hex: &'static str,
    pub bg_panel_hex: &'static str,
    pub bg_activity_hex: &'static str,
    pub bg_elevated_hex: &'static str,
    pub bg_popover_hex: &'static str,
    pub bg_hover_hex: &'static str,
    pub bg_active_hex: &'static str,
    pub bg_input_hex: &'static str,
    pub border_hex: &'static str,
    pub border_hover_hex: &'static str,
    pub text_hex: &'static str,
    pub text_muted_hex: &'static str,
    pub accent_hex: &'static str,
    pub accent_hover_hex: &'static str,
    pub accent_fg_hex: &'static str,
    pub danger_hex: &'static str,
    pub warning_hex: &'static str,
    pub success_hex: &'static str,

    pub bg_app: Hsla,
    pub bg_panel: Hsla,
    pub bg_activity: Hsla,
    pub bg_elevated: Hsla,
    pub bg_popover: Hsla,
    pub bg_hover: Hsla,
    pub bg_active: Hsla,
    pub bg_input: Hsla,
    pub border: Hsla,
    pub border_hover: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_fg: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
    pub success: Hsla,
}

/// 静态自适应色彩集：直接传给 `.bg(...)` / `.hover(...)` / `.active(...)`，由 `nsh-core` 原生响应深浅切换，
/// 不产生内联样式覆盖，确保 `hover:` / `active:` / `selected:` 状态 100% 生效。
#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub bg_app: AdaptiveColor,
    pub bg_panel: AdaptiveColor,
    pub bg_activity: AdaptiveColor,
    pub bg_elevated: AdaptiveColor,
    pub bg_popover: AdaptiveColor,
    pub bg_hover: AdaptiveColor,
    pub bg_active: AdaptiveColor,
    pub bg_input: AdaptiveColor,
    pub border: AdaptiveColor,
    pub border_hover: AdaptiveColor,
    pub text: AdaptiveColor,
    pub text_muted: AdaptiveColor,
    pub accent: AdaptiveColor,
    pub accent_hover: AdaptiveColor,
    pub accent_active: AdaptiveColor,
    pub accent_fg: AdaptiveColor,
    pub danger: AdaptiveColor,
    pub danger_hover: AdaptiveColor,
    pub warning: AdaptiveColor,
    pub success: AdaptiveColor,
}

pub const UI: ThemeColors = ThemeColors {
    bg_app: AdaptiveColor::rgb(0xF8FAFC, 0x0E1117),
    bg_panel: AdaptiveColor::rgb(0xF1F5F9, 0x151922),
    bg_activity: AdaptiveColor::rgb(0xE8EEF5, 0x10141C),
    bg_elevated: AdaptiveColor::rgb(0xFFFFFF, 0x1E2430),
    bg_popover: AdaptiveColor::rgb(0xFFFFFF, 0x1A202B),
    bg_hover: AdaptiveColor::rgb(0xE2E8F0, 0x2A3242),
    bg_active: AdaptiveColor::rgb(0xCBD5E1, 0x354054),
    bg_input: AdaptiveColor::rgb(0xFFFFFF, 0x0C0F14),
    border: AdaptiveColor::rgb(0xD3DCE6, 0x273040),
    border_hover: AdaptiveColor::rgb(0x94A3B8, 0x414E66),
    text: AdaptiveColor::rgb(0x0F172A, 0xEEF2F7),
    text_muted: AdaptiveColor::rgb(0x475569, 0x94A3B8),
    accent: AdaptiveColor::rgb(0x2563EB, 0x3B82F6),
    accent_hover: AdaptiveColor::rgb(0x1D4ED8, 0x5294FF),
    accent_active: AdaptiveColor::rgb(0x1E40AF, 0x2563EB),
    accent_fg: AdaptiveColor::rgb(0xFFFFFF, 0xFFFFFF),
    danger: AdaptiveColor::rgb(0xDC2626, 0xEF4444),
    danger_hover: AdaptiveColor::rgb(0xB91C1C, 0xF87171),
    warning: AdaptiveColor::rgb(0xB45309, 0xF59E0B),
    success: AdaptiveColor::rgb(0x16A34A, 0x22C55E),
};

pub const THEME_IDS: &[(&str, &str)] = &[("dark", "深色"), ("light", "浅色")];

pub fn normalize_theme_id(id: &str) -> &'static str {
    if id.eq_ignore_ascii_case("light") {
        "light"
    } else {
        "dark"
    }
}

pub fn palette_by_id(id: &str) -> UiPalette {
    match normalize_theme_id(id) {
        "light" => build_palette(
            "light",
            "浅色",
            false,
            "#F8FAFC",
            "#F1F5F9",
            "#E8EEF5",
            "#FFFFFF",
            "#FFFFFF",
            "#E2E8F0",
            "#CBD5E1",
            "#FFFFFF",
            "#D3DCE6",
            "#94A3B8",
            "#0F172A",
            "#475569",
            "#2563EB",
            "#1D4ED8",
            "#FFFFFF",
            "#DC2626",
            "#B45309",
            "#16A34A",
        ),
        _ => build_palette(
            "dark",
            "深色",
            true,
            "#0E1117",
            "#151922",
            "#10141C",
            "#1E2430",
            "#1A202B",
            "#2A3242",
            "#354054",
            "#0C0F14",
            "#273040",
            "#414E66",
            "#EEF2F7",
            "#94A3B8",
            "#3B82F6",
            "#5294FF",
            "#FFFFFF",
            "#EF4444",
            "#F59E0B",
            "#22C55E",
        ),
    }
}

fn token_block(pal: &UiPalette) -> serde_json::Value {
    serde_json::json!({
        "background": pal.bg_app_hex,
        "foreground": pal.text_hex,
        "card": pal.bg_panel_hex,
        "card-foreground": pal.text_hex,
        "popover": pal.bg_popover_hex,
        "popover-foreground": pal.text_hex,
        "primary": pal.accent_hex,
        "primary-foreground": pal.accent_fg_hex,
        "secondary": pal.bg_elevated_hex,
        "secondary-foreground": pal.text_hex,
        "muted": pal.bg_activity_hex,
        "muted-foreground": pal.text_muted_hex,
        "accent": pal.bg_hover_hex,
        "accent-foreground": pal.text_hex,
        "destructive": pal.danger_hex,
        "border": pal.border_hex,
        "input": pal.bg_input_hex,
        "ring": pal.accent_hex,
        "sidebar": pal.bg_panel_hex,
        "sidebar-foreground": pal.text_hex,
        "sidebar-primary": pal.accent_hex,
        "sidebar-primary-foreground": pal.accent_fg_hex,
        "sidebar-accent": pal.bg_hover_hex,
        "sidebar-accent-foreground": pal.text_hex,
        "sidebar-border": pal.border_hex,
        "sidebar-ring": pal.accent_hex,
    })
}

/// 将深/浅主题同步到 `nsh-core` 原生外观与语义令牌，使 MenuBar / Editor / Slider / Switch 具备清晰悬停与高对比度。
pub fn apply_nsh_theme(theme_id: &str) {
    let dark = normalize_theme_id(theme_id) != "light";
    set_color_scheme(if dark {
        Appearance::Dark
    } else {
        Appearance::Light
    });

    let light_pal = palette_by_id("light");
    let dark_pal = palette_by_id("dark");

    let theme_json = serde_json::json!({
        "name": "MapperDX",
        "cssVars": {
            "theme": {
                "radius": "8px"
            },
            "light": token_block(&light_pal),
            "dark": token_block(&dark_pal)
        }
    });

    if let Ok(json_str) = serde_json::to_string(&theme_json)
        && let Ok(tokens) = tokens_of(Some(&json_str))
    {
        set_tokens(tokens);
    }
}

#[allow(clippy::too_many_arguments)]
fn build_palette(
    id: &'static str,
    label: &'static str,
    dark: bool,
    bg_app_hex: &'static str,
    bg_panel_hex: &'static str,
    bg_activity_hex: &'static str,
    bg_elevated_hex: &'static str,
    bg_popover_hex: &'static str,
    bg_hover_hex: &'static str,
    bg_active_hex: &'static str,
    bg_input_hex: &'static str,
    border_hex: &'static str,
    border_hover_hex: &'static str,
    text_hex: &'static str,
    text_muted_hex: &'static str,
    accent_hex: &'static str,
    accent_hover_hex: &'static str,
    accent_fg_hex: &'static str,
    danger_hex: &'static str,
    warning_hex: &'static str,
    success_hex: &'static str,
) -> UiPalette {
    UiPalette {
        id,
        label,
        dark,
        bg_app_hex,
        bg_panel_hex,
        bg_activity_hex,
        bg_elevated_hex,
        bg_popover_hex,
        bg_hover_hex,
        bg_active_hex,
        bg_input_hex,
        border_hex,
        border_hover_hex,
        text_hex,
        text_muted_hex,
        accent_hex,
        accent_hover_hex,
        accent_fg_hex,
        danger_hex,
        warning_hex,
        success_hex,
        bg_app: parse_hex(bg_app_hex),
        bg_panel: parse_hex(bg_panel_hex),
        bg_activity: parse_hex(bg_activity_hex),
        bg_elevated: parse_hex(bg_elevated_hex),
        bg_popover: parse_hex(bg_popover_hex),
        bg_hover: parse_hex(bg_hover_hex),
        bg_active: parse_hex(bg_active_hex),
        bg_input: parse_hex(bg_input_hex),
        border: parse_hex(border_hex),
        border_hover: parse_hex(border_hover_hex),
        text: parse_hex(text_hex),
        text_muted: parse_hex(text_muted_hex),
        accent: parse_hex(accent_hex),
        accent_hover: parse_hex(accent_hover_hex),
        accent_fg: parse_hex(accent_fg_hex),
        danger: parse_hex(danger_hex),
        warning: parse_hex(warning_hex),
        success: parse_hex(success_hex),
    }
}

pub fn hex(rgb: u32) -> Hsla {
    let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
    let b = (rgb & 0xFF) as f32 / 255.0;
    Hsla::from(nsh_core::Rgba { r, g, b, a: 1.0 })
}

fn parse_hex(s: &str) -> Hsla {
    let digits = s.trim_start_matches('#');
    let rgb = u32::from_str_radix(digits, 16).unwrap_or(0x0E1117);
    hex(rgb)
}
