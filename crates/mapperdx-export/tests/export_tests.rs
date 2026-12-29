use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use mapperdx_audio::SfxBank;
use mapperdx_export::{
    AccelPreference, FfmpegBackend, RenderBackendPreference, VideoAspectRatio, VideoCodec,
    VideoExportConfig, VideoQualityTier, export_chart_video, probe_ffmpeg,
    probe_ffmpeg_with_backend,
};
use mapperdx_player::{PlayerConfig, PreparedChart};
use mapperdx_simai::{ParseOptions, parse_chart};

#[test]
fn probe_and_export_short_mp4_video() {
    let probe = probe_ffmpeg("ffmpeg");
    assert!(probe.ffmpeg_available, "当前测试环境应安装 FFmpeg");
    assert!(!probe.encoders.is_empty(), "应探测到至少一个可用编码器");

    let parsed = parse_chart(
        "(150){4}\n1,2,3,4,\n5/6,7/8,1b/5b,2x/6x,\n1w5[4:1],,,,\nE\n",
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
    if probe.linked_available {
        assert!(res.used_linked_ffmpeg, "默认应优先使用动态链接 FFmpeg (libav*)");
    }
    let _ = std::fs::remove_file(&out_path);
}

#[test]
fn binary_backend_remains_functional() {
    let probe = probe_ffmpeg_with_backend("ffmpeg", FfmpegBackend::Binary);
    if !probe.binary_available {
        return;
    }
    let parsed = parse_chart(
        "(140){4}\n1,2,3,4,\nE\n",
        ParseOptions::default(),
    );
    let prepared = Arc::new(PreparedChart::new(parsed.chart));
    let out_path = std::env::temp_dir().join("mapperdx_export_binary_smoke.mp4");
    let _ = std::fs::remove_file(&out_path);

    let cfg = VideoExportConfig {
        width: 320,
        height: 320,
        fps: 30,
        codec: VideoCodec::H264,
        accel: AccelPreference::SoftwareOnly,
        render_backend: RenderBackendPreference::CpuOnly,
        ffmpeg_backend: FfmpegBackend::Binary,
        crf: 26,
        start_sec: 0.0,
        end_sec: Some(0.5),
        output_path: out_path.clone(),
        ..Default::default()
    };

    let sfx_bank = SfxBank::default();
    let res = export_chart_video(
        prepared,
        PlayerConfig::default(),
        None,
        None,
        &sfx_bank,
        &cfg,
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .expect("外部 ffmpeg 二进制后端应可正常导出");

    assert!(!res.used_linked_ffmpeg);
    assert!(out_path.is_file());
    assert!(std::fs::metadata(&out_path).unwrap().len() > 1024);
    let _ = std::fs::remove_file(&out_path);
}

#[test]
fn aspect_ratio_presets_roundtrip() {
    for aspect in VideoAspectRatio::ALL {
        for tier in VideoQualityTier::ALL {
            let (w, h) = aspect.resolution_for(tier);
            assert_eq!(w % 2, 0);
            assert_eq!(h % 2, 0);
            let (inferred_a, inferred_t) = VideoAspectRatio::infer_from_dimensions(w, h);
            assert_eq!(inferred_a, aspect);
            assert_eq!(inferred_t, tier);
        }
    }
    assert_eq!(VideoAspectRatio::Square1x1.resolution_for(VideoQualityTier::P1080), (1080, 1080));
    assert_eq!(VideoAspectRatio::Classic4x3.resolution_for(VideoQualityTier::P1080), (1440, 1080));
    assert_eq!(VideoAspectRatio::Wide16x9.resolution_for(VideoQualityTier::P1080), (1920, 1080));
    assert_eq!(VideoAspectRatio::Wide16x9.resolution_for(VideoQualityTier::P1440), (2560, 1440));
    assert_eq!(VideoAspectRatio::Vertical9x16.resolution_for(VideoQualityTier::P1080), (1080, 1920));
}
