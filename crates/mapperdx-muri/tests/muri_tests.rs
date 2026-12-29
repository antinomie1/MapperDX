use mapperdx_muri::{MuriConfig, MuriKind, analyze_muri};
use mapperdx_simai::{ParseOptions, parse_chart};

#[test]
fn detects_overlap_muri() {
    let src = "(120){4}\n1h[2:1],1,,\nE\n";
    let parsed = parse_chart(src, ParseOptions::default());
    let report = analyze_muri(&parsed.chart, &MuriConfig::default());
    assert!(
        report.diagnostics.iter().any(|d| d.kind == MuriKind::Overlap),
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
        let parsed = parse_chart(src, ParseOptions { enable_alpha, ..Default::default() });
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
