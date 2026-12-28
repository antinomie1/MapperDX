use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use mapperdx_audio::SfxBank;
use mapperdx_export::{
    AccelPreference, RenderBackendPreference, VideoCodec, VideoExportConfig, export_chart_video,
    probe_ffmpeg,
};
use mapperdx_player::{PlayerConfig, PreparedChart};
use mapperdx_simai::{Difficulty, MaidataDocument, ParseOptions, parse_chart};

#[test]
fn probe_and_export_short_mp4_video() {
    let probe = probe_ffmpeg("ffmpeg");
    assert!(probe.ffmpeg_available, "当前测试环境应安装 FFmpeg");
    assert!(!probe.encoders.is_empty(), "应探测到至少一个可用编码器");

    let doc = MaidataDocument::sample();
    let parsed = parse_chart(
        &doc.slot(Difficulty::Master).chart_text,
        ParseOptions::default(),
    );
    let prepared = Arc::new(PreparedChart::new(parsed.chart));
    let out_path = std::env::temp_dir().join("mapperdx_export_smoke.mp4");
    let _ = std::fs::remove_file(&out_path);

    let cfg = VideoExportConfig {
        width: 320,
        height: 320,
        fps: 30,
        codec: VideoCodec::H264,
        accel: AccelPreference::AutoHardwareThenSoftware,
        render_backend: RenderBackendPreference::AutoGpuThenCpu,
        crf: 24,
        start_sec: 0.0,
        end_sec: Some(1.0),
        output_path: out_path.clone(),
        ..Default::default()
    };

    let sfx_bank = SfxBank::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut progress_ticks = 0usize;

    let res = export_chart_video(
        prepared,
        PlayerConfig::default(),
        None,
        None,
        &sfx_bank,
        &cfg,
        cancel,
        |_| {
            progress_ticks += 1;
        },
    )
    .expect("应成功导出 1 秒 MP4 视频");

    assert!(out_path.is_file());
    let meta = std::fs::metadata(&out_path).unwrap();
    assert!(meta.len() > 2048, "生成的 MP4 文件大小应合理: {}", meta.len());
    assert_eq!(res.total_frames, 30);
    assert!(progress_ticks > 0);
    let _ = std::fs::remove_file(&out_path);
}
