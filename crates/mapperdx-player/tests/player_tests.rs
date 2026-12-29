use mapperdx_muri::{MuriConfig, analyze_muri};
use mapperdx_player::center_hud::{build_center_hud_key, rasterize_caption, rasterize_center_hud};
use mapperdx_player::slide_geom::{bake_slide_segment, bake_wifi, bake_wifi_ex, slide_geom_table};
use mapperdx_player::{
    CenterDisplayMode, CpuChartRenderer, OffscreenGpuTarget, PlayerConfig, PreparedChart,
    SkinAtlas, SkinPreset, evaluate_scene,
};
use mapperdx_simai::{ParseOptions, SlideEndpoint, SlideSegment, SlideShape, parse_chart};

#[test]
fn default_combo_is_off_and_sd_dedup_loads() {
    let cfg = PlayerConfig::default();
    assert_eq!(cfg.center_display, CenterDisplayMode::Off);
    assert!(!cfg.show_muri_overlay);

    // DX 与 SD（去重后自动回退 DX）均应完整加载全部核心贴图
    let dx = SkinAtlas::load(SkinPreset::Dx, None);
    let sd = SkinAtlas::load(SkinPreset::Sd, None);
    assert!(dx.loaded_sprites >= 130, "DX 贴图数: {}", dx.loaded_sprites);
    assert_eq!(
        dx.loaded_sprites, sd.loaded_sprites,
        "SD 自动回退后应与 DX 加载完全相同数量的精灵"
    );
}

#[test]
fn textured_atlas_and_gpu_cpu_rendering() {
    let atlas = SkinAtlas::load(SkinPreset::Dx, None);
    assert!(
        atlas.firework_color_ball.is_some(),
        "应成功加载 Modern Firework color_ball.png"
    );
    assert!(
        atlas.standard_firework.is_some(),
        "应成功加载官机 Standard Firework 4 张贴图"
    );

    let table = slide_geom_table();
    assert_eq!(table.slides.len(), 76);
    assert_eq!(table.wifi_1w5.areas.len(), 4);
    let seg_1_5 = bake_slide_segment(&SlideSegment {
        shape: SlideShape::Straight,
        start: SlideEndpoint::Button(1),
        end: SlideEndpoint::Button(5),
        duration_sec: None,
    });
    assert!(seg_1_5.total_arrows >= 15);
    let w2 = bake_wifi(2);
    assert_eq!(w2.end_lane, 6);
    assert_eq!(w2.total_arrows, 11);
    let w2_d = bake_wifi_ex(2, true, true);
    assert_eq!(w2_d.total_arrows, 11);

    let test_chart = concat!(
        "(150){4}\n",
        "1,2,3,4,\n",
        "5/6,7/8,1b/5b,2x/6x,\n",
        "{8}\n",
        "1h[4:1],,3h[4:1],,5-8[8:1],,7^2[8:1],,\n",
        "1p5[4:1]/5p1[4:1],,,,A1/B2,C1f,D5/E4,Ch[4:1],,\n",
        "1w5[4:1],,3V57[4:1],,\n",
        "E\n"
    );
    let parsed = parse_chart(test_chart, ParseOptions::default());
    let muri = analyze_muri(&parsed.chart, &MuriConfig::default());
    let prepared = PreparedChart::new(parsed.chart);

    let cfg = PlayerConfig {
        show_muri_overlay: true,
        show_touch_grid: true,
        center_display: CenterDisplayMode::Combo,
        ..Default::default()
    };

    let scene = evaluate_scene(&prepared, 1.8, &cfg, Some(&muri), None);
    assert!(!scene.sprites.is_empty(), "活动时刻应生成真实精灵批次");
    assert!(!scene.backdrop_sprites.is_empty(), "应生成判定圈底图精灵");
    assert!(scene.hud.total_judgements > 0);

    let mut hud = scene.hud.clone();
    hud.combo = 128;
    let key = build_center_hud_key(CenterDisplayMode::Combo, &hud, 1024).unwrap();
    let bmp = rasterize_center_hud(&key).expect("应成功使用 XiaolaiMono 光栅化中央 Combo HUD");
    assert!(bmp.rgba_premul.iter().any(|&b| b > 0));

    let cpu = CpuChartRenderer::new(std::sync::Arc::new(atlas));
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

    if let Some(mut gpu) = OffscreenGpuTarget::try_new(256, 256, SkinPreset::Dx, None) {
        let mut gpu_rgba = Vec::new();
        gpu.render_to_rgba(&scene, &mut gpu_rgba);
        assert_eq!(gpu_rgba.len(), 256 * 256 * 4);
    }

    // Alpha 延迟外圈压暗遮罩必须在 Layer 17 按键判定特效之前绘制，不得遮蔽特效
    let fx_chart = parse_chart("(120){4}\n1,,,,\nE\n", ParseOptions::default());
    let fx_prepared = PreparedChart::new(fx_chart.chart);
    let fx_cfg = PlayerConfig {
        enable_alpha_effects: true,
        ..Default::default()
    };
    let fx_scene = evaluate_scene(&fx_prepared, 0.12, &fx_cfg, None, None);
    assert!(
        fx_scene.judge_effect_start < fx_scene.sprites.len(),
        "Tap 命中后应产生 Layer 17 按键特效"
    );
    assert!(
        fx_scene.sprites[fx_scene.judge_effect_start..]
            .iter()
            .any(|s| s.sprite == mapperdx_player::SpriteId::JudgeEffectTap),
        "judge_effect_start 之后应包含 JudgeEffectTap"
    );
}

#[test]
fn alpha_full_rendering_features_end_to_end() {
    // 覆盖：外圈进入(SPAWN=7.5)、弹跳回缩(BOUNCE)、SV反转回缩、FAKE、D区、
    // TouchSlide、P/Q绕行圆、SlideCode、借用轨迹载体、Voronoi噪域、MOVE/ROTATE/FLIP、
    // JUDGELINEEXPAND 与 TEXT 字幕
    let src = concat!(
        "(120){4}\n",
        "<JUDGELINEEXPAND*(True,0.5,CW)>\n",
        "<TEXT*(\"Alpha Subtitle\nLine 2\",4.0,0.0,-0.35,44,,0,Fade,0.1,00DDFF,Center)>\n",
        "<SPAWN*7.5>\n",
        "1,\n",
        "<SPAWN*NULL><BOUNCE*0.5>\n",
        "2,\n",
        "<BOUNCE*NULL><SV*-1.5>\n",
        "3,\n",
        "<SV*1.5><FAKE*tap=true>\n",
        "4,\n",
        "<FAKE*tap=false>\n",
        "1d/A1-E5[4:1]/1P05[4:1]/1A3B5P0K7[4:1],\n",
        "1~[1-5[4:1]]/1h[4:1]~[1>5[2:1]]/A1~[3.2],\n",
        "<MOVE*(True,0.08,-0.04,0.2)><ROTATE*(True,15,0.2)><FLIP*(True,90)>\n",
        "XD1[2:1]/XC[2:1]/XA1[2:1],\n",
        "E\n"
    );

    let out = parse_chart(
        src,
        ParseOptions {
            enable_alpha: true,
            ..Default::default()
        },
    );
    assert!(out.diagnostics.is_empty(), "解析不应报错: {:?}", out.diagnostics);

    let prepared = PreparedChart::new(out.chart);
    let cfg = PlayerConfig {
        enable_alpha_effects: true,
        ..Default::default()
    };

    // 1. 验证外圈进入音符（t = -0.15s 时 note 0 半径应大于判定圈 240）
    let alpha_scene = prepared.alpha_scene(&cfg).expect("应激活 AlphaScene");
    let outer_sample = alpha_scene.ring(&prepared.chart.notes[0], 0, -0.15, false);
    assert!(
        outer_sample.distance > 240.0,
        "SPAWN=7.5 音符应从判定圈外侧飞入，实际半径: {}",
        outer_sample.distance
    );

    // 2. 验证 BOUNCE 音符回缩弹跳（note 1 在 t=0.5s 判定，t=0.25s 处于抛物线内凹顶点 < 240）
    let bounce_apex = alpha_scene.ring(&prepared.chart.notes[1], 1, 0.25, false);
    let bounce_end = alpha_scene.ring(&prepared.chart.notes[1], 1, 0.50, false);
    assert!(
        bounce_apex.scale > 0.0 && bounce_apex.distance < 100.0 && bounce_end.distance > 235.0,
        "BOUNCE 应先向内回缩再弹回判定圈: apex={:?}, end={:?}",
        bounce_apex,
        bounce_end
    );

    // 3. 验证 JUDGELINEEXPAND 双判定环、TEXT 字幕、Voronoi 噪域、镜头变换与载体渲染
    let s_early = evaluate_scene(&prepared, 0.3, &cfg, None, None);
    assert!(
        s_early.backdrop_sprites.len() >= 2,
        "JUDGELINEEXPAND 应叠加第二圈旋转判定环"
    );
    assert_eq!(s_early.captions.len(), 1);
    assert!(rasterize_caption(&s_early.captions[0], 512, 512).is_some());

    // 借用轨迹载体在 t=2.7s 处于运动中
    let s_carrier = evaluate_scene(&prepared, 2.7, &cfg, None, None);
    assert!(!s_carrier.sprites.is_empty());

    // Voronoi 噪域 + MOVE/ROTATE/FLIP 在 t=3.2s 激活
    let s_noise = evaluate_scene(&prepared, 3.2, &cfg, None, None);
    assert!(!s_noise.noise.is_empty(), "应生成 33 区 Voronoi 噪域顶点");
    assert!(s_noise.alpha_filter.mirrored);
    assert!((s_noise.alpha_filter.rotation - 15.0).abs() < 1e-3);

    // 验证 GPU 完整执行 4×MSAA 噪域 + 变换 + 后处理 + 顶层字幕 Pass 无崩溃且产生有效像素
    if let Some(mut gpu) = OffscreenGpuTarget::try_new(512, 512, SkinPreset::Dx, None) {
        let mut rgba = Vec::new();
        gpu.render_to_rgba(&s_noise, &mut rgba);
        assert_eq!(rgba.len(), 512 * 512 * 4);
        assert!(rgba.iter().any(|&v| v > 40));
    }
}

#[test]
fn memory_atlas_and_asset_manifest_match_disk() {
    use std::collections::HashMap;
    use mapperdx_player::skin::default_assets_root;

    let root = default_assets_root().expect("应能定位内置 assets/ 目录");
    for preset in [SkinPreset::Dx, SkinPreset::Sd] {
        let paths = SkinAtlas::required_asset_paths(preset);
        assert!(!paths.is_empty());
        let mut mem = HashMap::new();
        for rel in &paths {
            let full = root.join(rel);
            assert!(
                full.is_file(),
                "required_asset_paths 列出但磁盘缺失资源: {}",
                full.display()
            );
            mem.insert(rel.clone(), std::fs::read(&full).unwrap());
        }
        let disk_atlas = SkinAtlas::load(preset, None);
        let mem_atlas = SkinAtlas::from_memory(preset, &mem);
        assert_eq!(
            mem_atlas.loaded_sprites, disk_atlas.loaded_sprites,
            "内存图集精灵数应与磁盘加载完全一致 ({preset:?})"
        );
        assert!(mem_atlas.firework_color_ball.is_some());
        assert!(mem_atlas.standard_firework.is_some());
    }
}
