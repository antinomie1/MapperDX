//! MapperDX 程序入口（支持桌面原生 GUI 及无头 CLI 校验/视频导出）。

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::process::ExitCode;

use mapperdx_app::backend::AppBackend;
use mapperdx_app::settings::AppSettings;

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

struct SimpleLogger(log::LevelFilter);

impl log::Log for SimpleLogger {
    fn enabled(&self, meta: &log::Metadata<'_>) -> bool {
        meta.level() <= self.0
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("[{} {}] {}", record.level(), record.target(), record.args());
        }
    }
    fn flush(&self) {}
}

fn init_logger() {
    let filter = std::env::var("RUST_LOG")
        .ok()
        .and_then(|s| s.parse::<log::LevelFilter>().ok())
        .unwrap_or(log::LevelFilter::Warn);
    let logger: &'static SimpleLogger = Box::leak(Box::new(SimpleLogger(filter)));
    let _ = log::set_logger(logger);
    log::set_max_level(filter);
}

fn main() -> ExitCode {
    init_logger();

    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = mapperdx_app::cli::try_run_cli(&args) {
        return code;
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        let settings = AppSettings::load();
        let initial_chart = args
            .get(1)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file());
        let backend = AppBackend::start(settings, initial_chart);

        platform::set_ui_sets(mapperdx_app::build_ui_sets(backend.render_shared));

        // SAFETY: `APP_BYTECODE` 由本 crate `build.rs` 使用同一版本 `nsh-js` 编译生成。
        let mut caps = nsh_engine::Capabilities::all();
        caps.host = vec!["*".to_owned()];
        let bundle = unsafe { platform::Bundle::bytecode(mapperdx_app::APP_BYTECODE.to_vec()) }
            .with_policy(nsh_engine::Policy {
                declared: Some(caps),
                ..Default::default()
            });

        let _ = platform::run_app(
            platform::AppSource::Bundle(bundle),
            platform::AppOptions {
                title: "MapperDX".to_owned(),
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                app_id: "io.mapperdx.editor".to_owned(),
                size: (1440, 880),
                appearance: backend.appearance,
                host: backend.channel,
                limits: platform::Limits::standalone(),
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
