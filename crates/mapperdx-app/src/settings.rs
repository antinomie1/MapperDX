//! 应用设置持久化（自动读写系统标准配置目录，零硬编码路径）。

use std::path::PathBuf;

use mapperdx_audio::AudioSettings;
use mapperdx_export::VideoExportConfig;
use mapperdx_muri::MuriConfig;
use mapperdx_player::PlayerConfig;
use serde::{Deserialize, Serialize};

/// 持久化到系统配置目录的完整应用设置。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    /// UI 主题 ID：`dark` / `light`
    pub theme_id: String,
    /// 是否开启 Alpha 扩展语法（默认关闭）
    pub enable_alpha_syntax: bool,
    /// 编辑谱面时是否自动运行无理检测
    pub auto_muri_analysis: bool,
    /// 编辑器字号（pt）
    pub editor_font_size: f32,
    /// 编辑器自动换行
    pub editor_soft_wrap: bool,
    /// 自定义 SFX 音效目录（可选）
    pub custom_sfx_dir: Option<PathBuf>,
    /// 谱面播放器配置
    pub player: PlayerConfig,
    /// 实时音频配置
    pub audio: AudioSettings,
    /// 无理检测配置
    pub muri: MuriConfig,
    /// 视频导出默认配置
    pub export: VideoExportConfig,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme_id: "dark".to_owned(),
            enable_alpha_syntax: false,
            auto_muri_analysis: true,
            editor_font_size: 14.5,
            editor_soft_wrap: false,
            custom_sfx_dir: None,
            player: PlayerConfig::default(),
            audio: AudioSettings::default(),
            muri: MuriConfig::default(),
            export: VideoExportConfig::default(),
        }
    }
}

impl AppSettings {
    pub fn config_path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("MapperDX").join("settings.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let mut cfg: Self = serde_json::from_str(&raw).unwrap_or_default();
        cfg.theme_id = crate::theme::normalize_theme_id(&cfg.theme_id).to_owned();
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path().ok_or_else(|| "无法定位系统配置目录".to_owned())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, json).map_err(|e| e.to_string())
    }
}
