//! 无头命令行工具入口（支持谱面校验、无理报告、编码器探测与批量视频导出）。

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use mapperdx_audio::{SfxBank, decode_audio_file};
use mapperdx_export::{
    AccelPreference, FfmpegBackend, VideoAspectRatio, VideoCodec, VideoExportConfig,
    VideoQualityTier, export_chart_video, probe_ffmpeg,
};
use mapperdx_muri::{MuriConfig, analyze_muri};
use mapperdx_player::{CenterDisplayMode, PlayerConfig, PreparedChart};
use mapperdx_simai::{
    Difficulty, MaidataDocument, ParseOptions, compute_stats, discover_chart_media, parse_chart,
};

/// 若命令行传入子命令则执行并退出；无参数时返回 `None` 以启动图形界面。
pub fn try_run_cli(args: &[String]) -> Option<ExitCode> {
    if args.len() <= 1 {
        return None;
    }
    match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_help();
            Some(ExitCode::SUCCESS)
        }
        "encoders" => {
            let probe = probe_ffmpeg("ffmpeg");
            println!(
                "FFmpeg 可用: {} | 当前后端: {} (动态库={}, 二进制={}) | 硬解加速: {:?}",
                probe.ffmpeg_available,
                probe.backend,
                probe.linked_available,
                probe.binary_available,
                probe.hwaccels
            );
            for enc in probe.encoders {
                println!(
                    "  {:18} | {:14} | {}",
                    enc.ffmpeg_name,
                    if enc.is_hardware { "硬件编码" } else { "软件编码" },
                    enc.backend_label
                );
            }
            Some(ExitCode::SUCCESS)
        }
        "check" => Some(cmd_check(&args[2..])),
        "export" => Some(cmd_export(&args[2..])),
        other if std::path::Path::new(other).is_file() => None,
        other => {
            eprintln!("未知子命令: {other}");
            print_help();
            Some(ExitCode::FAILURE)
        }
    }
}

fn print_help() {
    println!(
        "MapperDX - 高性能跨平台 maimaiDX 制谱器 (GPL-3.0)\n\n\
         用法:\n\
           mapperdx                                     启动图形界面\n\
           mapperdx encoders                            探测可用硬编/软编与硬解后端\n\
           mapperdx check <maidata.txt> [--diff 5] [--alpha]\n\
                                                        解析谱面、输出统计与无理分析报告\n\
           mapperdx export <maidata.txt> -o <out.mp4> [--diff 5] [--aspect 1:1|4:3|16:9|9:16] [--res 720p|1080p|1440p] [--width W --height H] [--fps 60] [--codec h264|h265|vp9|gif] [--accel auto|hw|sw] [--ffmpeg-backend auto|linked|binary] [--ffmpeg-bin PATH] [--alpha]\n\
                                                        离线渲染并导出带音频谱面视频"
    );
}

fn parse_diff_arg(args: &[String]) -> Option<Difficulty> {
    args.windows(2)
        .find(|w| w[0] == "--diff")
        .and_then(|w| w[1].parse::<usize>().ok())
        .and_then(Difficulty::from_slot)
}

fn cmd_check(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("请指定 maidata.txt 文件路径");
        return ExitCode::FAILURE;
    };
    let doc = match MaidataDocument::load_from_path(std::path::Path::new(path)) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("读取谱面失败: {e}");
            return ExitCode::FAILURE;
        }
    };
    let diff = parse_diff_arg(args).unwrap_or_else(|| doc.first_non_empty_difficulty());
    let enable_alpha = args.iter().any(|a| a == "--alpha");
    let parsed = parse_chart(
        &doc.slot(diff).chart_text,
        ParseOptions {
            enable_alpha,
            first_offset_sec: doc.first_offset_sec,
            default_bpm: doc.whole_bpm.unwrap_or(120.0),
        },
    );
    let stats = compute_stats(&parsed.chart, 1.0);
    let muri = analyze_muri(&parsed.chart, &MuriConfig::default());

    println!("曲目: {} - {} [{} Lv.{}]", doc.title, doc.artist, diff.label(), doc.slot(diff).level);
    println!(
        "物量: {} (Tap {} / Hold {} / Slide {} / Touch {} / Break {} / EX {}) | DX满分: {} | 峰值NPS: {:.1}",
        stats.total_notes,
        stats.tap_count,
        stats.hold_count,
        stats.slide_count,
        stats.touch_count + stats.touch_hold_count,
        stats.break_count,
        stats.ex_count,
        stats.max_dx_score,
        stats.peak_nps
    );
    println!("语法诊断: {} 条", parsed.diagnostics.len());
    for d in &parsed.diagnostics {
        println!("  [L{}:C{}] {}", d.span.line, d.span.col, d.message);
    }
    println!("{}", muri.format_text_report());
    ExitCode::SUCCESS
}

fn cmd_export(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("请指定 maidata.txt 文件路径");
        return ExitCode::FAILURE;
    };
    let maidata_path = PathBuf::from(path);
    let doc = match MaidataDocument::load_from_path(&maidata_path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("读取谱面失败: {e}");
            return ExitCode::FAILURE;
        }
    };
    let diff = parse_diff_arg(args).unwrap_or_else(|| doc.first_non_empty_difficulty());
    let enable_alpha = args.iter().any(|a| a == "--alpha");
    let mut cfg = VideoExportConfig::default();

    let mut req_aspect: Option<VideoAspectRatio> = None;
    let mut req_tier: Option<VideoQualityTier> = None;
    let mut explicit_width: Option<u32> = None;
    let mut explicit_height: Option<u32> = None;

    for w in args.windows(2) {
        match w[0].as_str() {
            "-o" | "--output" => cfg.output_path = PathBuf::from(&w[1]),
            "--aspect" | "--ratio" => {
                if let Some(a) = VideoAspectRatio::parse_str(&w[1]) {
                    req_aspect = Some(a);
                }
            }
            "--res" | "--quality" => {
                if let Some(t) = VideoQualityTier::parse_str(&w[1]) {
                    req_tier = Some(t);
                }
            }
            "--width" => {
                if let Ok(v) = w[1].parse() {
                    explicit_width = Some(v);
                }
            }
            "--height" => {
                if let Ok(v) = w[1].parse() {
                    explicit_height = Some(v);
                }
            }
            "--fps" => {
                if let Ok(v) = w[1].parse() {
                    cfg.fps = v;
                }
            }
            "--crf" => {
                if let Ok(v) = w[1].parse() {
                    cfg.crf = v;
                }
            }
            "--start" => {
                if let Ok(v) = w[1].parse() {
                    cfg.start_sec = v;
                }
            }
            "--end" => {
                if let Ok(v) = w[1].parse() {
                    cfg.end_sec = Some(v);
                }
            }
            "--codec" => {
                cfg.codec = match w[1].to_ascii_lowercase().as_str() {
                    "h265" | "hevc" => VideoCodec::H265,
                    "vp9" => VideoCodec::Vp9,
                    "av1" => VideoCodec::Av1,
                    "gif" => VideoCodec::Gif,
                    _ => VideoCodec::H264,
                };
            }
            "--accel" => {
                cfg.accel = match w[1].to_ascii_lowercase().as_str() {
                    "hw" => AccelPreference::HardwareOnly,
                    "sw" => AccelPreference::SoftwareOnly,
                    _ => AccelPreference::AutoHardwareThenSoftware,
                };
            }
            "--ffmpeg-backend" => {
                if let Some(b) = FfmpegBackend::parse_str(&w[1]) {
                    cfg.ffmpeg_backend = b;
                }
            }
            "--ffmpeg-bin" => {
                cfg.ffmpeg_bin = w[1].clone();
            }
            _ => {}
        }
    }

    if req_aspect.is_some() || req_tier.is_some() {
        let aspect = req_aspect.unwrap_or(VideoAspectRatio::Square1x1);
        let tier = req_tier.unwrap_or(VideoQualityTier::P1080);
        let (rw, rh) = aspect.resolution_for(tier);
        cfg.width = rw;
        cfg.height = rh;
    }
    if let Some(w) = explicit_width {
        cfg.width = w;
    }
    if let Some(h) = explicit_height {
        cfg.height = h;
    }

    let parsed = parse_chart(
        &doc.slot(diff).chart_text,
        ParseOptions {
            enable_alpha,
            first_offset_sec: doc.first_offset_sec,
            default_bpm: doc.whole_bpm.unwrap_or(120.0),
        },
    );
    let prepared = Arc::new(PreparedChart::new(parsed.chart));
    let media = maidata_path
        .parent()
        .map(discover_chart_media)
        .unwrap_or_default();
    let bgm = media
        .bgm
        .as_deref()
        .and_then(|p| decode_audio_file(p).ok());
    if cfg.pv_video_path.is_none() && !args.iter().any(|a| a == "--no-pv") {
        cfg.pv_video_path = media.pv_video;
    }
    if cfg.bg_image_path.is_none() && !args.iter().any(|a| a == "--no-bg") {
        cfg.bg_image_path = media.bg_image;
    }

    let bank = SfxBank::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut player_cfg = PlayerConfig {
        enable_alpha_effects: enable_alpha,
        ..Default::default()
    };
    if args.iter().any(|a| a == "--no-judge-text") {
        player_cfg.show_judge_text = false;
    }
    if args.iter().any(|a| a == "--no-slide-judge") {
        player_cfg.show_slide_judge = false;
    }
    if args.iter().any(|a| a == "--slide-shrink") {
        player_cfg.slide_shrink_animation = true;
    }
    for w in args.windows(2) {
        if w[0] == "--center" {
            player_cfg.center_display = match w[1].to_ascii_lowercase().as_str() {
                "off" | "none" => CenterDisplayMode::Off,
                "acc" | "achievement" => CenterDisplayMode::Achievement,
                "dx" | "dxscore" => CenterDisplayMode::DxScore,
                _ => CenterDisplayMode::Combo,
            };
        }
    }
    match export_chart_video(
        prepared,
        player_cfg,
        None,
        bgm.as_ref(),
        &bank,
        &cfg,
        cancel,
        |p| {
            eprint!(
                "\r[导出] {}/{} 帧 ({:.1} fps) [{}]   ",
                p.rendered_frames, p.total_frames, p.fps_throughput, p.encoder_name
            );
        },
    ) {
        Ok(done) => {
            eprintln!();
            println!(
                "导出成功: {} ({} 帧, {:.2}s, 编码器 {}, FFmpeg后端={}, 硬件编码={}, GPU渲染={})",
                done.output_path.display(),
                done.total_frames,
                done.elapsed_sec,
                done.encoder_name,
                if done.used_linked_ffmpeg { "动态链接" } else { "外部二进制" },
                done.used_hardware_encode,
                done.used_gpu_render
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("\n导出失败: {e}");
            ExitCode::FAILURE
        }
    }
}
