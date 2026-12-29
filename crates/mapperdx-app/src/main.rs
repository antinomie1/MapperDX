//! MapperDX 程序入口（支持桌面原生 GUI 及无头 CLI 校验/视频导出）。

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::process::ExitCode;

use mapperdx_app::settings::AppSettings;
use mapperdx_app::theme::palette_by_id;
use nsh_core::platform::Appearance;

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = mapperdx_app::cli::try_run_cli(&args) {
        return code;
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        let settings = AppSettings::load();
        let pal = palette_by_id(&settings.theme_id);
        let appearance = if pal.dark {
            Appearance::Dark
        } else {
            Appearance::Light
        };

        let _ = platform::run_app(
            platform::AppSource::Rust(platform::Root::of::<mapperdx_app::App>()),
            platform::AppOptions {
                title: "MapperDX - maimaiDX 制谱器".to_owned(),
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                app_id: "io.mapperdx.editor".to_owned(),
                size: (1520, 900),
                appearance,
                ..Default::default()
            },
        );
        ExitCode::SUCCESS
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        eprintln!("请使用 Linux / macOS / Windows 桌面平台启动图形界面，或使用 CLI 子命令。");
        ExitCode::FAILURE
    }
}
