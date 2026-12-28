use mapperdx_muri::{MuriConfig, analyze_muri};
use mapperdx_player::{
    CpuChartRenderer, OffscreenGpuTarget, PlayerConfig, PreparedChart, SkinAtlas, SkinPreset,
    evaluate_scene,
};
use mapperdx_simai::{MaidataDocument, ParseOptions, parse_chart};

#[test]
fn textured_atlas_and_gpu_cpu_rendering() {
    let atlas = SkinAtlas::load(SkinPreset::Dx, None);
    assert!(
        atlas.loaded_sprites >= 100,
        "应成功从 assets/skin/dx 无跳过加载全部真实皮肤 PNG 图集，实际加载: {}",
        atlas.loaded_sprites
    );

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
    assert!(!scene.sprites.is_empty(), "活动时刻应生成真实精灵批次");
    assert_eq!(scene.hud.total_notes, prepared.total_score_notes);

    // 验证 CPU 纹理精灵渲染器输出有效帧
    let cpu = CpuChartRenderer::new(atlas);
    let mut rgba = Vec::new();
    cpu.render_to_rgba(256, 256, &scene, &mut rgba);
    assert_eq!(rgba.len(), 256 * 256 * 4);
    let non_bg_pixels = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] > 30 || px[1] > 30 || px[2] > 35)
        .count();
    assert!(non_bg_pixels > 400, "渲染帧应包含清晰可见的真实贴图盘面与音符");

    // 验证 wgpu GPU 离屏纹理渲染与回读
    if let Some(mut gpu) = OffscreenGpuTarget::try_new(256, 256, SkinPreset::Dx, None) {
        let mut gpu_rgba = Vec::new();
        gpu.render_to_rgba(&scene, &mut gpu_rgba);
        assert_eq!(gpu_rgba.len(), 256 * 256 * 4);
    }
}
