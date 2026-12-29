//! 应用层配置、国际化词典一致性与预编译 TSX 字节码完整性测试。

use std::collections::BTreeSet;
use std::path::Path;

use mapperdx_app::APP_BYTECODE;
use mapperdx_app::settings::{AppSettings, SUPPORTED_LOCALES, normalize_locale, normalize_theme_id};

fn extract_locale_keys(ts_source: &str) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for line in ts_source.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('"')
            && let Some(end) = rest.find("\":")
        {
            keys.insert(rest[..end].to_owned());
        }
    }
    keys
}

#[test]
fn theme_and_locale_normalization_are_strict() {
    assert_eq!(normalize_theme_id("light"), "light");
    assert_eq!(normalize_theme_id("LIGHT"), "light");
    assert_eq!(normalize_theme_id("dark"), "dark");
    assert_eq!(normalize_theme_id("legacy_theme"), "dark");

    assert_eq!(SUPPORTED_LOCALES.len(), 2);
    assert_eq!(normalize_locale("en"), "en-US");
    assert_eq!(normalize_locale("en_US.UTF-8"), "en-US");
    assert_eq!(normalize_locale("zh_CN.UTF-8"), "zh-CN");
    assert_eq!(normalize_locale("zh"), "zh-CN");
}

#[test]
fn default_settings_typography_and_alpha_defaults() {
    let cfg = AppSettings::default();
    assert_eq!(cfg.theme_id, "dark");
    assert!(!cfg.enable_alpha_syntax);
    assert!(cfg.editor_font_size >= 14.0);
    assert!(!cfg.player.show_muri_overlay);
}

#[test]
fn embedded_tsx_bytecode_is_non_empty() {
    assert!(
        APP_BYTECODE.len() > 256,
        "预编译的 QuickJS 字节码体积异常过小: {} bytes",
        APP_BYTECODE.len()
    );
}

#[test]
fn i18n_dictionaries_have_identical_key_sets() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let zh = std::fs::read_to_string(manifest_dir.join("ui/locales/zh_CN.ts"))
        .expect("读取 zh_CN.ts 失败");
    let en = std::fs::read_to_string(manifest_dir.join("ui/locales/en_US.ts"))
        .expect("读取 en_US.ts 失败");
    let zh_keys = extract_locale_keys(&zh);
    let en_keys = extract_locale_keys(&en);
    assert!(!zh_keys.is_empty());
    let missing_in_en: Vec<_> = zh_keys.difference(&en_keys).collect();
    let missing_in_zh: Vec<_> = en_keys.difference(&zh_keys).collect();
    assert!(
        missing_in_en.is_empty() && missing_in_zh.is_empty(),
        "词典键不一致: missing_in_en={missing_in_en:?}, missing_in_zh={missing_in_zh:?}"
    );
}
