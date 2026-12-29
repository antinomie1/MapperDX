use mapperdx_simai::geometry::{PadId, sample_slide_track};
use mapperdx_simai::{
    AlphaKind, AlphaTarget, Difficulty, MaidataDocument, MirrorAxis, NoteKind, ParseOptions,
    SlideEndpoint, SlideShape, compute_stats, cursor_to_time, mirror_chart_text, parse_chart,
    rotate_chart_text, strip_alpha_syntax, time_to_cursor,
};

#[test]
fn maidata_roundtrip() {
    let mut doc = MaidataDocument {
        title: "Roundtrip Track".to_owned(),
        artist: "Composer".to_owned(),
        designer: "Charter".to_owned(),
        whole_bpm: Some(150.0),
        ..Default::default()
    };
    doc.slot_mut(Difficulty::Master).level = "13+".to_owned();
    doc.slot_mut(Difficulty::Master).chart_text = "(150){4}\n1,2,3,4,\n1w5[4:1],,,,\nE\n".to_owned();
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
        "0,1,2b,3x,4bx,\n",
        "15,1/5,2`6,1h[4:1],1h,\n",
        "<HS*1.5>\n",
        "1-5[8:1],2^4[120#8:1],3<7[#0.5],4>8[0.2##8:1],\n",
        "1v5[8:1],2p6[8:1],3q7[8:1],4s8[8:1],5z1[8:1],\n",
        "1pp5[4:1],2qq6[4:1],3V57[4:1],4w8[4:1],\n",
        "1-4-7[4:1],1-4[8:1]-7[8:1],1-4[8:1]*-6[8:1]b,1?-5[8:1],2!-6[8:1],\n",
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
    assert!(chain.slides[0].segments[0].duration_sec.is_none());

    let per_seg = out
        .chart
        .notes
        .iter()
        .find(|n| n.raw == "1-4[8:1]-7[8:1]")
        .expect("应解析出分段计时链式滑星");
    assert_eq!(per_seg.slides[0].segments.len(), 2);
    assert!(per_seg.slides[0].segments[0].duration_sec.is_some());
    assert!(per_seg.slides[0].segments[1].duration_sec.is_some());

    let wifi = out
        .chart
        .notes
        .iter()
        .find(|n| n.raw == "4w8[4:1]")
        .expect("应解析出 Wifi");
    assert_eq!(sample_slide_track(&wifi.slides[0]).len(), 3);

    let stats = compute_stats(&out.chart, 1.0);
    assert!(stats.total_notes > 20);
    assert_eq!(stats.max_dx_score, stats.total_notes * 3);
    assert!(stats.break_count >= 3);
    assert!(stats.touch_count >= 5);
    assert_eq!(stats.touch_hold_count, 1);
}

#[test]
fn parse_alpha_full_coverage_and_toggle() {
    let src = concat!(
        "(150){4}\n",
        "|* Alpha 块注释 *|\n",
        "@4/4\n",
        "<SV*2>\n",
        "<SPAWN*7.5>\n",
        "<BOUNCE*4:1>\n",
        "<SPAWNMODE*Once>\n",
        "<SHATTER*(True,0.45,8:1)>\n",
        "<TEXT*(\"第一行\n第二行\",4:1,color=00BBFF,style=Typewriter)>\n",
        "<JUDGELINEEXPAND*(True,8:1,CW)>\n",
        "<JUDGELINE*(True)>\n",
        "XD1[8:1]/XC[4:1],\n",
        "1d,1<<5[4:1],1<<<5[4:1],1P05[4:1],1Q37[4:1],1rp5[4:1],1rq5[4:1],\n",
        "1A3B5P0K7[8:1],A1-E5[4:1],1~[custom.png],A1~[3.5],\n",
        "1~[1-5[4:1]],1h[4:1]~[1>5[2:1]],\n",
        "<FAKE*tap=true,slide=true>\n",
        "2,3-7[4:1],\n",
        "<FAKE*tap=false,slide=false>\n",
        "@{8}2,3,4,5,\n",
        "E\n"
    );

    // 默认关闭 Alpha：不生成 Alpha 事件和噪域，并给出警告且 detected_alpha = true
    let off = parse_chart(src, ParseOptions::default());
    assert!(off.detected_alpha);
    assert!(off.chart.alpha_events.is_empty());
    assert!(off
        .chart
        .notes
        .iter()
        .all(|n| n.kind != NoteKind::NoiseZone));
    assert!(!off.diagnostics.is_empty());

    // 标准谱面不应误报 Alpha 语法
    let plain = parse_chart("(120){4}\n1,2,3,4,1-5[4:1],,,,\nE\n", ParseOptions::default());
    assert!(!plain.detected_alpha);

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
    assert!(on
        .chart
        .alpha_events
        .iter()
        .any(|e| e.kind == AlphaKind::Filter && e.name == "SHATTER"));
    assert!(on
        .chart
        .alpha_events
        .iter()
        .any(|e| e.kind == AlphaKind::Text && e.subtitle.text.contains('\n')));
    assert!(on
        .chart
        .alpha_events
        .iter()
        .any(|e| e.kind == AlphaKind::Expand));
    assert!(on
        .chart
        .alpha_events
        .iter()
        .any(|e| e.kind == AlphaKind::Fake && e.target == AlphaTarget::Tap));
    assert_eq!(on.chart.time_signatures.len(), 1);

    let noise_count = on
        .chart
        .notes
        .iter()
        .filter(|n| n.kind == NoteKind::NoiseZone)
        .count();
    assert_eq!(noise_count, 2);

    // 验证 D 区、Orbit P/Q、rp/rq、多圈螺旋、SlideCode
    assert!(on.chart.notes.iter().any(|n| n.is_d_lane && n.lane == 1));
    assert!(on.chart.notes.iter().any(|n| {
        n.slides.first().is_some_and(|s| {
            matches!(s.segments[0].shape, SlideShape::OrbitP { orbit: 0 })
        })
    }));
    assert!(on.chart.notes.iter().any(|n| {
        n.slides.first().is_some_and(|s| {
            matches!(s.segments[0].shape, SlideShape::OrbitQ { orbit: 3 })
        })
    }));
    assert!(on.chart.notes.iter().any(|n| {
        n.slides
            .first()
            .is_some_and(|s| matches!(s.segments[0].shape, SlideShape::RevLoopP))
    }));
    assert!(on.chart.notes.iter().any(|n| {
        n.slides
            .first()
            .is_some_and(|s| matches!(s.segments[0].shape, SlideShape::SpiralLeft { loops: 3 }))
    }));

    // 验证 Touch Slide 拆出 Touch 头 + 无头 Slide
    let touch_slide = on
        .chart
        .notes
        .iter()
        .find(|n| n.kind == NoteKind::Slide && n.raw == "A1-E5[4:1]")
        .expect("应解析 Touch Slide");
    assert!(touch_slide.is_slide_no_head);
    assert!(matches!(
        touch_slide.slides[0].segments[0].start,
        SlideEndpoint::Touch(p) if p.ring == 'A' && p.index == 1
    ));
    assert!(on
        .chart
        .notes
        .iter()
        .any(|n| n.kind == NoteKind::Touch && n.raw == "A1-E5[4:1]"));

    // 验证自定义距离 & 借用轨迹载体
    assert!(on
        .chart
        .notes
        .iter()
        .any(|n| n.raw == "A1~[3.5]" && n.touch_radius == Some(3.5)));
    let carrier_tap = on
        .chart
        .notes
        .iter()
        .find(|n| n.raw == "1~[1-5[4:1]]")
        .expect("应解析 Tap 借用轨迹载体");
    assert!(carrier_tap.borrowed_track.is_some());
    assert!(carrier_tap.is_fake);
    let carrier_hold = on
        .chart
        .notes
        .iter()
        .find(|n| n.raw == "1h[4:1]~[1>5[2:1]]")
        .expect("应解析 Hold 借用轨迹载体");
    assert!(carrier_hold.borrowed_track.is_some());
    assert!(carrier_hold.hold_sec > 0.0);

    // 验证目标级 FAKE 标志：tap=true 命中 2；slide=true 命中 3-7 轨但不把 3 的星星头标假
    let fake_tap = on
        .chart
        .notes
        .iter()
        .find(|n| n.raw == "2" && n.stream == 0)
        .expect("应找到假 Tap 2");
    assert!(fake_tap.is_fake);
    let fake_slide = on
        .chart
        .notes
        .iter()
        .find(|n| n.raw == "3-7[4:1]")
        .expect("应找到滑条 3-7");
    assert!(!fake_slide.is_fake);
    assert!(fake_slide.slides[0].is_fake);

    let slidecode = on
        .chart
        .notes
        .iter()
        .find(|n| {
            matches!(
                n.slides
                    .first()
                    .and_then(|s| s.segments.first())
                    .map(|g| &g.shape),
                Some(SlideShape::SlideCode { .. })
            )
        })
        .expect("应解析 SlideCode");
    let sampled = sample_slide_track(&slidecode.slides[0]);
    assert!(sampled[0].total_len > 1.0);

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

#[test]
fn miacode_authoring_transforms_and_bookmarks() {
    use mapperdx_simai::{
        auto_complete_durations, extract_bookmarks, normalize_chart_text, normalize_fullwidth,
        reset_to_lane_one, selection_beat_summary,
    };

    assert_eq!(
        normalize_fullwidth("（１５０）｛４｝１，２，３，４，"),
        "(150){4}1,2,3,4,"
    );
    assert_eq!(reset_to_lane_one("3,4,5-7[4:1],"), "1,2,3-5[4:1],");
    assert_eq!(auto_complete_durations("{8}1h,Ch,"), "{8}1h[8:1],Ch[8:1],");

    let norm = normalize_chart_text("|| #Intro\n(150){4}１,２,３,４,５,６,");
    assert!(norm.contains("|| #Intro\n"));
    assert!(norm.contains("1,2,3,4,\n"));

    let src = "|| #Intro\n(120){4}\n1,2,3,4,\n|| #Chorus\n5,6,7,8,\nE\n";
    let parsed = parse_chart(src, ParseOptions::default());
    let bms = extract_bookmarks(src, &parsed.chart);
    assert_eq!(bms.len(), 2);
    assert_eq!(bms[0].title, "Intro");
    assert_eq!(bms[1].title, "Chorus");
    assert!(bms[1].time_sec > 1.0);

    let (commas, beats) = selection_beat_summary("{8}1,2,3,4,", 4.0);
    assert_eq!(commas, 4);
    assert!((beats - 2.0).abs() < 1e-6);
}

#[test]
fn sample_alpha_d_button_wifi_preserves_d_endpoints() {
    use mapperdx_simai::geometry::d_button_pos;

    let out = parse_chart(
        "(120){4}\n2dw6d[4:1],,\nE\n",
        ParseOptions {
            enable_alpha: true,
            ..Default::default()
        },
    );
    assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
    let wifi = out
        .chart
        .notes
        .iter()
        .find(|n| n.raw == "2dw6d[4:1]")
        .expect("应解析出 Alpha D 区 Wifi");
    let paths = sample_slide_track(&wifi.slides[0]);
    assert_eq!(paths.len(), 3);

    let expected_start = d_button_pos(2);
    let expected_ends = [d_button_pos(6), d_button_pos(5), d_button_pos(7)];
    for (path, expected_end) in paths.iter().zip(expected_ends) {
        let (start, _) = path.sample(0.0);
        let (end, _) = path.sample(1.0);
        assert!(
            start.dist(expected_start) < 1e-6,
            "起点应为 2d: got={start:?}, expected={expected_start:?}"
        );
        assert!(
            end.dist(expected_end) < 1e-6,
            "终点应保留 D 键坐标: got={end:?}, expected={expected_end:?}"
        );
    }
}

#[test]
fn build_sfx_events_deduplicates_simultaneous_notes_and_respects_alpha_flags() {
    use mapperdx_simai::{SfxKind, build_sfx_events};

    // 同拍 4 押 Tap + 多分支 Slide + 双烟花 Touch，不应产生重复同类音效叠加
    let src = "(120){4}\n1/3/5/7,1-3[4:1]*-5[4:1]*-7[4:1],B1f/B5f,1h[4:1],1,\nE\n";
    let parsed = parse_chart(src, ParseOptions::default());
    let events = build_sfx_events(&parsed.chart);

    // t=0.0: 4 押 Tap 只产出 1 次 Answer + 1 次 Tap
    let t0: Vec<_> = events.iter().filter(|e| e.time_sec.abs() < 1e-6).collect();
    assert_eq!(t0.iter().filter(|e| e.kind == SfxKind::Answer).count(), 1);
    assert_eq!(t0.iter().filter(|e| e.kind == SfxKind::Tap).count(), 1);

    // t=1.0: 三分支滑星同拍启动只产出 1 次 Slide
    let slide_at_1 = events
        .iter()
        .filter(|e| (e.time_sec - 1.0).abs() < 1e-6 && e.kind == SfxKind::Slide)
        .count();
    assert_eq!(slide_at_1, 1);

    // t=1.0: 双烟花 Touch 只产出 1 次 Touch + 1 次 Hanabi
    let t1_touch = events
        .iter()
        .filter(|e| (e.time_sec - 1.0).abs() < 1e-6 && e.kind == SfxKind::Touch)
        .count();
    let t1_hanabi = events
        .iter()
        .filter(|e| (e.time_sec - 1.0).abs() < 1e-6 && e.kind == SfxKind::Hanabi)
        .count();
    assert_eq!(t1_touch, 1);
    assert_eq!(t1_hanabi, 1);

    // t=2.0: Hold 释放 Answer(0.58) 与同拍 Tap Answer(0.68) 合并后应保留较大增益
    let t2_answer = events
        .iter()
        .find(|e| (e.time_sec - 2.0).abs() < 1e-6 && e.kind == SfxKind::Answer)
        .expect("t=2.0 应有 Answer");
    assert!(t2_answer.gain >= 0.67);

    // Alpha: 假星头+真滑轨仅出滑轨声，假滑轨/地雷/借用载体不出声
    let alpha = parse_chart(
        "(120){4}\n<FAKE*star=true>1-5[4:1],<FAKE*star=false,slide=true>1-5[4:1],<FAKE*false>1~[1-5[4:1]],\nE\n",
        ParseOptions {
            enable_alpha: true,
            ..Default::default()
        },
    );
    let aev = build_sfx_events(&alpha.chart);
    assert!(!aev.iter().any(|e| e.time_sec.abs() < 1e-6));
    assert!(
        aev.iter()
            .any(|e| (e.time_sec - 0.5).abs() < 1e-6 && e.kind == SfxKind::Slide)
    );
    assert!(
        aev.iter()
            .any(|e| (e.time_sec - 0.5).abs() < 1e-6 && e.kind == SfxKind::Tap)
    );
    assert!(!aev.iter().any(|e| (e.time_sec - 1.0).abs() < 1e-6));
}
