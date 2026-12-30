use mapperdx_muri::{MuriConfig, MuriKind, analyze_muri};
use mapperdx_simai::{ParseOptions, parse_chart};

#[test]
fn detects_overlap_muri() {
    let src = "(120){4}\n1h[2:1],1,,\nE\n";
    let parsed = parse_chart(src, ParseOptions::default());
    let report = analyze_muri(&parsed.chart, &MuriConfig::default());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.kind == MuriKind::Overlap),
        "应检测到同键 Hold 期间的叠键无理: {:?}",
        report.diagnostics
    );
}

#[test]
fn detects_tap_on_slide_tail_collision() {
    // 120 BPM 下 1-5[4:1] 等待 0.5s，滑动 0.5s，于 t=1.0s 到达 5 号键；同拍 t=1.0s 出现 5 号 Tap
    let src = "(120){4}\n1-5[4:1],,5,,\nE\n";
    let parsed = parse_chart(src, ParseOptions::default());
    let report = analyze_muri(&parsed.chart, &MuriConfig::default());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.kind == MuriKind::TapOnSlide),
        "应检测到撞尾无理: {:?}",
        report.diagnostics
    );
}

#[test]
fn detects_slide_head_tap_muri() {
    // 120 BPM 下 1-5[4:1] 于 t=0.5s 启动；同键 Tap 晚 125ms
    let src = "(120){16}\n1-5[4:1],,,,,1,,\nE\n";
    let parsed = parse_chart(src, ParseOptions::default());
    let report = analyze_muri(&parsed.chart, &MuriConfig::default());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.kind == MuriKind::SlideHeadTap),
        "应检测到外键无理: {:?}",
        report.diagnostics
    );
}

#[test]
fn detects_multi_touch_3_hands() {
    // 同时在 1 / 4 / 7 号键三押（互为远端，无法单手兼顾）
    let src = "(120){4}\n1/4/7,,\nE\n";
    let parsed = parse_chart(src, ParseOptions::default());
    let report = analyze_muri(&parsed.chart, &MuriConfig::default());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.kind == MuriKind::MultiTouch),
        "应检测到三押多押无理: {:?}",
        report.diagnostics
    );
}

#[test]
fn detects_slide_too_fast_inner_muri() {
    // 慢速直线 1-5[1:2]（120 BPM 下 0.5s 启动，持续 4s 至 4.5s）途径 A1->B1->C->B5->A5
    // 期间在 t=1.0s..2.0s 依次触发 A1, B1, C, B5, A5，提前蹭掉整条滑星
    let src = "(120){4}\n1-5[1:2],,A1,B1,C,B5,A5,,,,\nE\n";
    let parsed = parse_chart(src, ParseOptions::default());
    let report = analyze_muri(&parsed.chart, &MuriConfig::default());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.kind == MuriKind::SlideTooFast),
        "应检测到内屏无理（滑星被提前蹭掉）: {:?}",
        report.diagnostics
    );
}

#[test]
fn clean_chart_has_no_muri() {
    let src = "(120){4}\n1,3,5,7,2/6,,\nE\n";
    let parsed = parse_chart(src, ParseOptions::default());
    let report = analyze_muri(&parsed.chart, &MuriConfig::default());
    assert!(
        report.diagnostics.is_empty(),
        "合理配置不应误报无理: {:?}",
        report.diagnostics
    );
    assert!(!report.pad_windows.is_empty());
}

#[test]
fn simultaneous_tap_can_start_a_slide() {
    let src = "(150){16}4-8[8:1],8,,2,4,,3,,{12}8-2[8:1],7,7,68,,,\nE\n";
    for enable_alpha in [false, true] {
        let parsed = parse_chart(
            src,
            ParseOptions {
                enable_alpha,
                ..Default::default()
            },
        );
        assert!(parsed.diagnostics.is_empty());
        let report = analyze_muri(&parsed.chart, &MuriConfig::default());
        assert_eq!(report.summary.slide_head_tap, 0);
    }
}

fn analyze_alpha(body: &str) -> mapperdx_muri::MuriReport {
    let parsed = parse_chart(
        &format!("(120){{4}}\n{body},,\nE\n"),
        ParseOptions {
            enable_alpha: true,
            ..Default::default()
        },
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    analyze_muri(&parsed.chart, &MuriConfig::default())
}

#[test]
fn alpha_slide_head_and_track_are_independent() {
    for body in ["<FAKE*slide=true>1-5[4:1],1,5", "1-5m[4:1],1,5"] {
        let report = analyze_alpha(body);
        assert!(report.diagnostics.is_empty(), "{body}");
        assert_eq!(report.pad_windows.len(), 3);
    }
    for body in ["<FAKE*star=true>1-5[4:1],1,5", "1m-5[4:1],1,5"] {
        let report = analyze_alpha(body);
        assert_eq!(report.summary.slide_head_tap, 0, "{body}");
        assert_eq!(report.summary.tap_on_slide, 1, "{body}");
        assert!(report.pad_windows.iter().all(|w| w.start_sec >= 0.5));
    }
}

#[test]
fn alpha_d_buttons_and_touch_slides_use_their_own_positions() {
    let report = analyze_alpha("1dh[2:1],1/1d");
    assert_eq!(report.summary.overlap, 1);
    let hit = &report.diagnostics[0];
    assert_eq!(hit.pad, mapperdx_simai::PadId::new('D', 1));
    assert_eq!((hit.span.line, hit.span.col), (2, 12));
    assert_eq!(Some(report.pad_windows[0].pad), hit.pad);

    for body in ["1d-5d[4:1],1d,5d", "A1-E5[4:1],A1,E5"] {
        let report = analyze_alpha(body);
        assert_eq!(report.summary.slide_head_tap, 0, "{body}");
        assert_eq!(report.summary.tap_on_slide, 1, "{body}");
    }
}

#[test]
fn alpha_only_counts_playable_actions() {
    let report = analyze_alpha("1m/4m/XD1[8:1]/1~[1-5[4:1]],<FAKE*true>1/4/7/1-5[4:1]");
    assert!(report.diagnostics.is_empty());
    assert!(report.pad_windows.is_empty());
    assert_eq!(analyze_alpha("<SV*2>1/4/7").summary.multi_touch, 1);
}

#[test]
fn alpha_returning_touch_slide_does_not_collide_with_own_head() {
    // 同表达式生成的 Touch 头不应被视作撞尾对象
    let isolated = analyze_alpha("A1pA1[0##0.125]");
    assert!(
        isolated.diagnostics.is_empty(),
        "独立回环 TouchSlide 不应与自身头部报无理: {:?}",
        isolated.diagnostics
    );

    // 若滑轨尾端确实存在另一颗独立 Touch，仍应报撞尾无理
    let parsed = parse_chart(
        "(120){16}\nA1pA1[0##0.125],A1,,\nE\n",
        ParseOptions {
            enable_alpha: true,
            ..Default::default()
        },
    );
    assert!(parsed.diagnostics.is_empty());
    let collided = analyze_muri(&parsed.chart, &MuriConfig::default());
    assert_eq!(collided.summary.tap_on_slide, 1);

    // 显式独立的 A1 与无头回环 TouchSlide 仍应检测撞尾
    let explicit_separate = analyze_alpha("A1/A1?pA1[0##0.125]");
    assert_eq!(explicit_separate.summary.tap_on_slide, 1);

    // 自身生成的 Touch 头也不应在动态内屏检测中被当作“其他音符”提前蹭掉首区
    // A1-C 检查点为 [A1, B1, C]；排除自身 A1 头后，单独一颗 C 无法跳过 B1 蹭完滑轨
    let touch_slide_inner = analyze_alpha("A1-C[0##1.0],C");
    assert_eq!(
        touch_slide_inner.summary.slide_too_fast, 0,
        "TouchSlide 自身头部不应触发内屏无理: {:?}",
        touch_slide_inner.diagnostics
    );
}

#[test]
fn alpha_d_button_wifi_samples_d_endpoints() {
    // 4dw8d 终点为 7d/8d/1d，旧实现因 as_button() 退化到 4/5/6 会完全偏到另一侧
    let report = analyze_alpha("4dw8d[4:1]");
    let pads: std::collections::HashSet<_> = report.pad_windows.iter().map(|w| w.pad).collect();
    for expected in [
        mapperdx_simai::PadId::new('D', 7).unwrap(),
        mapperdx_simai::PadId::new('D', 8).unwrap(),
        mapperdx_simai::PadId::new('D', 1).unwrap(),
    ] {
        assert!(
            pads.contains(&expected),
            "4dw8d 采样窗口应覆盖 {expected}，实际: {pads:?}"
        );
    }
    assert!(
        !pads.contains(&mapperdx_simai::PadId::new('D', 6).unwrap()),
        "4dw8d 不应错误采样到旧默认 5 号键侧的 D6: {pads:?}"
    );

    // 动态内屏无理也应沿真实 D 区终点轨迹（D4 -> D7/D8/D1）触发
    let inner = analyze_alpha("4dw8d[1:2],,D4,E4,B3/B4,B2/C/B5,B1/B6,E1/E8/E7,D1/D8/D7,,");
    assert_eq!(
        inner.summary.slide_too_fast, 1,
        "4dw8d 应按 D 区终点轨迹检出内屏无理: {:?}",
        inner.diagnostics
    );
}

fn analyze(body: &str) -> mapperdx_muri::MuriReport {
    let parsed = parse_chart(
        &format!("(120){{4}}{body},,,,\nE\n"),
        ParseOptions::default(),
    );
    assert!(
        parsed.diagnostics.is_empty(),
        "{body}: {:?}",
        parsed.diagnostics
    );
    analyze_muri(&parsed.chart, &MuriConfig::default())
}

#[test]
fn touch_groups_keep_pad_windows_without_extra_hands() {
    let report = analyze("C/B3/B7,1/A7f/E7/B7,1/2/Ch[4:1],E8f/B8/A8/D8/A7/B7/E4f/B3/A4/B4/D4/A3");
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(report.pad_windows.len(), 22);
    assert_eq!(analyze("1/4/7/C").summary.multi_touch, 1);
    assert_eq!(analyze("1/A1").summary.overlap, 1);
    assert_eq!(analyze("1/1/1/2").summary.total, 1);
}

#[test]
fn multi_touch_follows_press_and_trace_intervals() {
    for body in ["1-5[4:1],1/2", "1-5[4:1],1h[128:1]/2", "1w5[4:1],1"] {
        assert_eq!(analyze(body).summary.multi_touch, 0, "{body}");
    }
    for body in [
        "1h[4:1],2/3",
        "1-5[4:1],1h[4:1]/2",
        "1-5[4:1],2/3",
        "1-5[4:1],,2/3",
        "1w5[4:1],2",
        "1-5[4:1]*-4[4:1],2",
    ] {
        assert_eq!(analyze(body).summary.multi_touch, 1, "{body}");
    }
    // 三条轨道同时启动，即使启动拍没有新的音符，也应单独报告。
    let report = analyze("1-5[4:1]/3-7[4:1]/5-1[4:1]");
    assert_eq!(report.summary.multi_touch, 2);
    assert_eq!(report.diagnostics[1].time_sec, 0.5);
    assert_eq!(analyze("1-5[4:1]*-5[4:1],2").summary.warning_count, 1);
}

#[test]
fn slide_collisions_use_pad_entry_and_protection() {
    for body in ["1>5[4:1],{16},2", "3<7[4:1],{16},4"] {
        let report = analyze(body);
        assert_eq!(report.summary.tap_on_slide, 1, "{body}");
        assert!((report.diagnostics[0].delta_ms.unwrap() + 37.6).abs() < 0.1);
    }
    assert_eq!(analyze("1-5[4:1],{16},,,,,5").summary.total, 0);
    assert_eq!(analyze("1-5[4:1],,5x").summary.warning_count, 1);
    let slow = analyze("1-5[1:1],,,,,5");
    assert_eq!((slow.summary.overlap, slow.summary.tap_on_slide), (1, 0));
}

#[test]
fn slide_start_warning_depends_on_tap_delay_and_protection() {
    for (body, warnings) in [
        ("1-5[4:1],{64},1", 1),
        ("1-5[4:1],{64}1,1", 0),
        ("1-5[4:1],{16},1", 0),
        ("1-5[4:1],{16},1x", 1),
        ("1-5[4:1],{32},,,1", 1),
    ] {
        let report = analyze(body);
        assert_eq!(report.summary.slide_head_tap, 1, "{body}");
        assert_eq!(report.summary.warning_count, warnings, "{body}");
    }
}
