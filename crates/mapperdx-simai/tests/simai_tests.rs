use mapperdx_simai::{
    AlphaEffectKind, Difficulty, MaidataDocument, MirrorAxis, NoteKind, ParseOptions, SlideShape,
    compute_stats, cursor_to_time, mirror_chart_text, parse_chart, rotate_chart_text,
    strip_alpha_syntax, time_to_cursor,
};
use mapperdx_simai::geometry::{PadId, sample_slide_track};

#[test]
fn maidata_roundtrip() {
    let doc = MaidataDocument::sample();
    let text = doc.serialize();
    let parsed = MaidataDocument::parse(&text);
    assert_eq!(parsed.title, doc.title);
    assert_eq!(parsed.artist, doc.artist);
    assert_eq!(parsed.designer, doc.designer);
    assert_eq!(parsed.whole_bpm, doc.whole_bpm);
    assert_eq!(
        parsed.slot(Difficulty::Master).level,
        doc.slot(Difficulty::Master).level
    );
    assert!(parsed.slot(Difficulty::Master).chart_text.contains("1w5[4:1]"));
}

#[test]
fn parse_standard_simai_full_coverage() {
    let src = concat!(
        "|| 注释行测试\n",
        "(120){4}\n",
        "1,2b,3x,4bx,\n",
        "15,1/5,2`6,1h[4:1],\n",
        "<HS*1.5>\n",
        "1-5[8:1],2^4[120#8:1],3<7[#0.5],4>8[0.2##8:1],\n",
        "1v5[8:1],2p6[8:1],3q7[8:1],4s8[8:1],5z1[8:1],\n",
        "1pp5[4:1],2qq6[4:1],3V57[4:1],4w8[4:1],\n",
        "1-4-7[4:1],1-4[8:1]*-6[8:1]b,1?-5[8:1],2!-6[8:1],\n",
        "A1,B2f,C1,D3,E4,Chf[4:1],\n",
        "E\n"
    );

    let out = parse_chart(src, ParseOptions::default());
    assert!(
        out.diagnostics.is_empty(),
        "标准 Simai 解析不应报错: {:?}",
        out.diagnostics
    );
    assert!(!out.chart.alpha_enabled);
    assert_eq!(out.chart.bpm_changes.len(), 1);
    assert_eq!(out.chart.hs_changes.len(), 1);

    // 验证多滑星与链式滑星
    let multi = out
        .chart
        .notes
        .iter()
        .find(|n| n.raw.contains("*-6"))
        .expect("应解析出同头多滑星");
    assert_eq!(multi.slides.len(), 2);
    assert!(multi.slides[1].is_break);

    let chain = out
        .chart
        .notes
        .iter()
        .find(|n| n.raw == "1-4-7[4:1]")
        .expect("应解析出链式滑星");
    assert_eq!(chain.slides[0].segments.len(), 2);

    let wifi = out
        .chart
        .notes
        .iter()
        .find(|n| n.raw == "4w8[4:1]")
        .expect("应解析出 Wifi");
    assert_eq!(sample_slide_track(&wifi.slides[0]).len(), 3);

    // 统计与 DX 满分验证
    let stats = compute_stats(&out.chart, 1.0);
    assert!(stats.total_notes > 20);
    assert_eq!(stats.max_dx_score, stats.total_notes * 3);
    assert!(stats.break_count >= 3);
    assert!(stats.touch_count >= 5);
    assert_eq!(stats.touch_hold_count, 1);
}

#[test]
fn parse_alpha_toggle_off_vs_on() {
    let src = concat!(
        "(150){4}\n",
        "|* Alpha 块注释 *|\n",
        "@4/4\n",
        "<SV*2>\n",
        "<SHATTER*(True,0.45,8:1)>\n",
        "<TEXT*(\"第一行\n第二行\",4:1,color=00BBFF,style=Typewriter)>\n",
        "<JUDGELINEEXPAND*(True,8:1,CW)>\n",
        "XD1[8:1]/XC[4:1],\n",
        "1d,1<<5[4:1],1A3B5K7[8:1],1~[custom.png],\n",
        "@{8}2,3,4,5,\n",
        "E\n"
    );

    // 默认关闭 Alpha：不生成 Alpha 特效和噪域，并给出警告
    let off = parse_chart(src, ParseOptions::default());
    assert!(off.chart.alpha_effects.is_empty());
    assert!(off.chart.alpha_subtitles.is_empty());
    assert!(off
        .chart
        .notes
        .iter()
        .all(|n| n.kind != NoteKind::NoiseZone));
    assert!(!off.diagnostics.is_empty());

    // 开启 Alpha：完整解析所有扩展语法
    let on = parse_chart(
        src,
        ParseOptions {
            enable_alpha: true,
            ..Default::default()
        },
    );
    assert!(
        on.diagnostics.is_empty(),
        "开启 Alpha 后不应报错: {:?}",
        on.diagnostics
    );
    assert_eq!(on.chart.alpha_effects.len(), 1);
    assert_eq!(on.chart.alpha_effects[0].kind, AlphaEffectKind::Shatter);
    assert_eq!(on.chart.alpha_subtitles.len(), 1);
    assert!(on.chart.alpha_subtitles[0].text.contains('\n'));
    assert_eq!(on.chart.alpha_display_events.len(), 1);
    assert_eq!(on.chart.time_signatures.len(), 1);

    let noise_count = on
        .chart
        .notes
        .iter()
        .filter(|n| n.kind == NoteKind::NoiseZone)
        .count();
    assert_eq!(noise_count, 2);

    let slidecode = on
        .chart
        .notes
        .iter()
        .find(|n| matches!(n.slides.first().and_then(|s| s.segments.first()).map(|g| &g.shape), Some(SlideShape::SlideCode { .. })))
        .expect("应解析 SlideCode");
    let sampled = sample_slide_track(&slidecode.slides[0]);
    assert!(sampled[0].total_len > 1.0);

    // 去除 Alpha 特效保留纯净 Simai
    let stripped = strip_alpha_syntax(src);
    assert!(!stripped.contains("SHATTER"));
    assert!(!stripped.contains("块注释"));
    assert!(!stripped.contains("~[custom.png]"));
}

#[test]
fn transforms_and_cursor_sync() {
    let src = "(120){4}\n1-5[8:1],2p6[8:1],D2,";
    let mirrored = mirror_chart_text(src, MirrorAxis::Horizontal);
    assert!(mirrored.contains("8-4[8:1]"));
    assert!(mirrored.contains("7q3[8:1]"));
    assert!(mirrored.contains("D8"));

    let rotated = rotate_chart_text("(120){4}\n1,8,", 1);
    assert!(rotated.contains("2,1,"));

    let out = parse_chart("(120){4}\n1,2,3,4,", ParseOptions::default());
    let pos_of_3 = "(120){4}\n1,2,3,4,".find('3').unwrap();
    let t = cursor_to_time(&out.chart, pos_of_3);
    assert!((t - 1.0).abs() < 1e-6);
    let (back_off, back_line) = time_to_cursor(&out.chart, 1.0).unwrap();
    assert_eq!(back_off, pos_of_3);
    assert_eq!(back_line, 2);
}

#[test]
fn pad_id_dense_roundtrip() {
    for pad in PadId::all() {
        let idx = pad.dense_index();
        assert_eq!(PadId::from_dense_index(idx), Some(pad));
    }
}
