use mapperdx_muri::{MuriConfig, analyze_muri};
use mapperdx_player::{
    CpuChartRenderer, OffscreenGpuTarget, PlayerConfig, PreparedChart, evaluate_scene,
};
use mapperdx_simai::{MaidataDocument, ParseOptions, parse_chart};

#[test]
fn scene_evaluation_and_cpu_gpu_rendering() {
    let doc = MaidataDocument::sample();
    let parsed = parse_chart(
        &doc.slot(mapperdx_simai::Difficulty::Master).chart_text,
        ParseOptions::default(),
    );
    let muri = analyze_muri(&parsed.chart, &MuriConfig::default());
    let prepared = PreparedChart::new(parsed.chart);

    let cfg = PlayerConfig {
        show_muri_overlay: true,
        show_touch_grid: true,
        ..Default::default()
    };

    let scene = evaluate_scene(&prepared, 1.8, &cfg, Some(&muri), None);
    assert!(!scene.primitives.is_empty(), "活动时刻应生成渲染图元");
    assert_eq!(scene.hud.total_notes, prepared.total_score_notes);

    // 验证 CPU 软件渲染器输出有效非全黑帧
    let cpu = CpuChartRenderer::new();
    let mut rgba = Vec::new();
    cpu.render_to_rgba(256, 256, &scene, &mut rgba);
    assert_eq!(rgba.len(), 256 * 256 * 4);
    let non_bg_pixels = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] > 30 || px[1] > 30 || px[2] > 35)
        .count();
    assert!(non_bg_pixels > 200, "渲染帧应包含清晰可见的盘面与音符");

    // 若当前环境具备 GPU，验证 wgpu 离屏渲染与回读同样工作
    if let Some(mut gpu) = OffscreenGpuTarget::try_new(256, 256) {
        let mut gpu_rgba = Vec::new();
        gpu.render_to_rgba(&scene, &mut gpu_rgba);
        assert_eq!(gpu_rgba.len(), 256 * 256 * 4);
    }
}
