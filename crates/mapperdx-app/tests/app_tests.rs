//! 应用层主题色板、设置兼容性与 Alpha 模式下无理禁用行为测试。

use mapperdx_app::settings::AppSettings;
use mapperdx_app::theme::{THEME_IDS, normalize_theme_id, palette_by_id};

#[test]
fn theme_system_only_exposes_dark_and_light_with_distinct_hover_surfaces() {
    assert_eq!(THEME_IDS.len(), 2);
    assert_eq!(THEME_IDS[0].0, "dark");
    assert_eq!(THEME_IDS[1].0, "light");

    // 历史遗留配色方案 ID 均安全回退到深色主题
    assert_eq!(normalize_theme_id("catppuccin_mocha"), "dark");
    assert_eq!(normalize_theme_id("nord"), "dark");
    assert_eq!(normalize_theme_id("dracula"), "dark");
    assert_eq!(normalize_theme_id("tokyo_night"), "dark");
    assert_eq!(normalize_theme_id("light"), "light");
    assert_eq!(normalize_theme_id("LIGHT"), "light");

    // 深/浅两套主题均确保菜单弹窗底色与悬停高亮色清晰区分
    for id in ["dark", "light"] {
        let pal = palette_by_id(id);
        assert_ne!(pal.bg_popover_hex, pal.bg_hover_hex);
        assert_ne!(pal.bg_elevated_hex, pal.bg_hover_hex);
        assert_ne!(pal.bg_hover_hex, pal.bg_active_hex);
        assert_ne!(pal.bg_panel_hex, pal.bg_hover_hex);
        assert_ne!(pal.border_hex, pal.border_hover_hex);
    }
}

#[test]
fn default_settings_typography_and_alpha_defaults() {
    let cfg = AppSettings::default();
    assert_eq!(cfg.theme_id, "dark");
    assert!(!cfg.enable_alpha_syntax);
    assert!(cfg.editor_font_size >= 14.0);
    assert!(!cfg.player.show_muri_overlay);
}
