//! 静态与动态 180 TPS 无理分析核心算法。

use std::collections::HashSet;

use mapperdx_simai::geometry::{
    PadId, SampledPath, Vec2, button_pos, hit_pads, pad_center, sample_slide_track,
};
use mapperdx_simai::{Chart, Note, NoteKind, SlideEndpoint};

use crate::config::MuriConfig;
use crate::types::{MuriAlertLevel, MuriDiagnostic, MuriKind, MuriReport, PadWindow};

/// 执行完整无理分析（静态检查 + 180 TPS 动态模拟）。
pub fn analyze_muri(chart: &Chart, config: &MuriConfig) -> MuriReport {
    let mut report = MuriReport::default();

    let active_notes: Vec<&Note> = chart
        .notes
        .iter()
        .filter(|n| n.counts_for_score())
        .collect();

    if active_notes.is_empty() {
        return report;
    }

    // 1. 静态检查：叠键无理、撞尾无理、外键无理
    run_static_checks(&active_notes, config, &mut report.diagnostics);

    // 2. 构建全谱面 33 触控区激活时间窗，执行动态内屏无理与多押无理检测
    if config.enable_dynamic {
        let mut pad_timelines: [Vec<PadWindow>; 33] = std::array::from_fn(|_| Vec::new());
        let mut slide_paths: Vec<(usize, usize, Vec<SampledPath>)> = Vec::new();
        build_pad_timelines(&active_notes, config, &mut pad_timelines, &mut slide_paths);

        for list in &mut pad_timelines {
            list.sort_by(|a, b| {
                a.start_sec
                    .partial_cmp(&b.start_sec)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }

        // 内屏无理检测（Slide 轨迹被其他操作提前蹭掉）
        run_slide_too_fast_check(
            &active_notes,
            &slide_paths,
            &pad_timelines,
            config,
            &mut report.diagnostics,
        );

        // 多押无理检测（>2 手并发操作）
        run_multi_touch_check(&active_notes, &slide_paths, config, &mut report.diagnostics);

        // 汇总所有触控区窗口供播放器可视化覆盖
        let conflict_notes: HashSet<usize> = report
            .diagnostics
            .iter()
            .flat_map(|d| [Some(d.note_id), d.cause_note_id])
            .flatten()
            .collect();

        for mut list in pad_timelines {
            for w in &mut list {
                if conflict_notes.contains(&w.source_note_id) {
                    w.is_muri_conflict = true;
                }
            }
            report.pad_windows.extend(list);
        }
        report.pad_windows.sort_by(|a, b| {
            a.start_sec
                .partial_cmp(&b.start_sec)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }

    // 排序并去重相似诊断
    report.diagnostics.sort_by(|a, b| {
        a.time_sec
            .partial_cmp(&b.time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.span.byte_start.cmp(&b.span.byte_start))
    });
    report.recompute_summary();
    report
}

/// 静态检测：叠键、撞尾、外键无理。
fn run_static_checks(notes: &[&Note], cfg: &MuriConfig, out: &mut Vec<MuriDiagnostic>) {
    let overlap_sec = cfg.overlap_threshold_ms / 1000.0;
    let collide_sec = cfg.static_tap_on_slide_ms / 1000.0;
    let collide_warn_sec = cfg.tap_on_slide_warning_ms / 1000.0;
    let head_tap_sec = cfg.slide_head_tap_ms / 1000.0;

    // 按外圈键位 1..=8 分组所有外键事件（Tap / Hold / 有头 Slide 星星头）
    let mut lane_events: [Vec<&Note>; 8] = std::array::from_fn(|_| Vec::new());
    // 按 33 触控区分组 Touch / TouchHold
    let mut pad_events: [Vec<&Note>; 33] = std::array::from_fn(|_| Vec::new());

    for &n in notes {
        match n.kind {
            NoteKind::Tap | NoteKind::Hold => {
                if (1..=8).contains(&n.lane) && !n.is_d_lane {
                    lane_events[(n.lane - 1) as usize].push(n);
                }
            }
            NoteKind::Slide => {
                if !n.is_slide_no_head && (1..=8).contains(&n.lane) && !n.is_d_lane {
                    lane_events[(n.lane - 1) as usize].push(n);
                }
            }
            NoteKind::Touch | NoteKind::TouchHold => {
                if let Some(pad) = n.touch_pad {
                    pad_events[pad.dense_index()].push(n);
                }
            }
            NoteKind::NoiseZone => {}
        }
    }

    // 1A. 外圈叠键无理（同键 Tap/Hold/StarHead 重叠）
    for (lane_idx, evs) in lane_events.iter().enumerate() {
        let lane = (lane_idx + 1) as u8;
        let pad = PadId::new('A', lane);
        for i in 0..evs.len() {
            let a = evs[i];
            let a_end = if a.kind == NoteKind::Hold {
                a.time_sec + a.hold_sec
            } else {
                a.time_sec
            };
            for &b in &evs[i + 1..] {
                let dt = b.time_sec - a.time_sec;
                let inside_hold = a.kind == NoteKind::Hold
                    && a.hold_sec > 1.0 / 60.0
                    && b.time_sec < a_end + overlap_sec;
                if dt <= overlap_sec || inside_hold {
                    let delta_ms = (b.time_sec - a.time_sec) * 1000.0;
                    out.push(MuriDiagnostic {
                        kind: MuriKind::Overlap,
                        level: MuriAlertLevel::Muri,
                        time_sec: b.time_sec,
                        note_id: b.id,
                        cause_note_id: Some(a.id),
                        span: b.span,
                        delta_ms: Some(delta_ms),
                        pad,
                        title: format!("键位 {lane} 叠键无理"),
                        detail: format!(
                            "\"{}\" (L{},C{}) 与 \"{}\" (L{},C{}) 在 {} 号键重叠 ({:+.0} ms)",
                            b.raw, b.span.line, b.span.col, a.raw, a.span.line, a.span.col, lane, delta_ms
                        ),
                    });
                } else if b.time_sec > a_end + overlap_sec {
                    break;
                }
            }
        }
    }

    // 1B. Touch / TouchHold 同区叠键无理
    for (pad_idx, evs) in pad_events.iter().enumerate() {
        let pad = PadId::from_dense_index(pad_idx);
        for i in 0..evs.len() {
            let a = evs[i];
            let a_end = if a.kind == NoteKind::TouchHold {
                a.time_sec + a.hold_sec
            } else {
                a.time_sec
            };
            for &b in &evs[i + 1..] {
                let dt = b.time_sec - a.time_sec;
                let inside_hold = a.kind == NoteKind::TouchHold
                    && a.hold_sec > 1.0 / 60.0
                    && b.time_sec < a_end + overlap_sec;
                if dt <= overlap_sec || inside_hold {
                    let delta_ms = dt * 1000.0;
                    out.push(MuriDiagnostic {
                        kind: MuriKind::Overlap,
                        level: MuriAlertLevel::Muri,
                        time_sec: b.time_sec,
                        note_id: b.id,
                        cause_note_id: Some(a.id),
                        span: b.span,
                        delta_ms: Some(delta_ms),
                        pad,
                        title: format!("触控区 {} 叠键无理", pad.map(|p| p.to_string()).unwrap_or_default()),
                        detail: format!(
                            "\"{}\" (L{},C{}) 与 \"{}\" (L{},C{}) 在触控区重叠 ({:+.0} ms)",
                            b.raw, b.span.line, b.span.col, a.raw, a.span.line, a.span.col, delta_ms
                        ),
                    });
                } else if b.time_sec > a_end + overlap_sec {
                    break;
                }
            }
        }
    }

    // 1C. 撞尾无理（TapOnSlide）与 外键无理（SlideHeadTap）
    for &slide_note in notes {
        if slide_note.kind != NoteKind::Slide {
            continue;
        }
        for track in &slide_note.slides {
            let slide_start = track.start_time(slide_note.time_sec);
            let slide_end = track.end_time(slide_note.time_sec);

            // 外键无理：检查滑星起点对应外键在 slide_start 附近是否有其他 Tap/Hold/StarHead
            if let Some(start_lane) = track.segments.first().and_then(|s| s.start.as_button())
                && (1..=8).contains(&start_lane)
            {
                for &target in &lane_events[(start_lane - 1) as usize] {
                    if target.id == slide_note.id {
                        continue;
                    }
                    // delta = slide_start - target.time_sec
                    let delta = slide_start - target.time_sec;
                    if delta.abs() <= head_tap_sec {
                        let level = if delta.abs() <= 0.050 {
                            MuriAlertLevel::Muri
                        } else {
                            MuriAlertLevel::Warning
                        };
                        let delta_ms = delta * 1000.0;
                        out.push(MuriDiagnostic {
                            kind: MuriKind::SlideHeadTap,
                            level,
                            time_sec: target.time_sec,
                            note_id: target.id,
                            cause_note_id: Some(slide_note.id),
                            span: target.span,
                            delta_ms: Some(delta_ms),
                            pad: PadId::new('A', start_lane),
                            title: format!("键位 {start_lane} 外键无理"),
                            detail: format!(
                                "\"{}\" (L{},C{}) 可能被滑星 \"{}\" (L{},C{}) 启动蹭到 ({:+.0} ms)",
                                target.raw,
                                target.span.line,
                                target.span.col,
                                slide_note.raw,
                                slide_note.span.line,
                                slide_note.span.col,
                                delta_ms
                            ),
                        });
                    }
                }
            }

            // 撞尾无理：检查滑星终点对应外键在 slide_end 附近是否有 Tap/Hold/StarHead
            let end_lanes: Vec<u8> = if track.is_wifi() {
                if let Some(el) = track.end_endpoint().and_then(SlideEndpoint::as_button) {
                    vec![
                        mapperdx_simai::geometry::wrap_lane(el as i32 - 1),
                        el,
                        mapperdx_simai::geometry::wrap_lane(el as i32 + 1),
                    ]
                } else {
                    Vec::new()
                }
            } else {
                track
                    .end_endpoint()
                    .and_then(SlideEndpoint::as_button)
                    .into_iter()
                    .collect()
            };

            for end_lane in end_lanes {
                if !(1..=8).contains(&end_lane) {
                    continue;
                }
                for &target in &lane_events[(end_lane - 1) as usize] {
                    if target.id == slide_note.id {
                        continue;
                    }
                    let delta = slide_end - target.time_sec;
                    if delta.abs() <= collide_sec {
                        let level = if delta.abs() <= collide_warn_sec {
                            MuriAlertLevel::Muri
                        } else {
                            MuriAlertLevel::Warning
                        };
                        let delta_ms = delta * 1000.0;
                        out.push(MuriDiagnostic {
                            kind: MuriKind::TapOnSlide,
                            level,
                            time_sec: target.time_sec,
                            note_id: target.id,
                            cause_note_id: Some(slide_note.id),
                            span: target.span,
                            delta_ms: Some(delta_ms),
                            pad: PadId::new('A', end_lane),
                            title: format!("键位 {end_lane} 撞尾无理"),
                            detail: format!(
                                "\"{}\" (L{},C{}) 可能被滑星 \"{}\" (L{},C{}) 尾端蹭到 ({:+.0} ms)",
                                target.raw,
                                target.span.line,
                                target.span.col,
                                slide_note.raw,
                                slide_note.span.line,
                                slide_note.span.col,
                                delta_ms
                            ),
                        });
                    }
                }
            }
        }
    }
}

/// 生成所有音符在 33 触控区上的手部接触窗口（并缓存采样轨迹供后续检测复用）。
fn build_pad_timelines(
    notes: &[&Note],
    cfg: &MuriConfig,
    timelines: &mut [Vec<PadWindow>; 33],
    slide_paths: &mut Vec<(usize, usize, Vec<SampledPath>)>,
) {
    let hand_r = cfg.hand_radius_norm();
    let rel = cfg.release_delay_sec;

    for (note_idx, &n) in notes.iter().enumerate() {
        match n.kind {
            NoteKind::Tap => {
                if (1..=8).contains(&n.lane) {
                    if let Some(pad) = PadId::new('A', n.lane) {
                        timelines[pad.dense_index()].push(PadWindow {
                            pad,
                            start_sec: n.time_sec,
                            end_sec: n.time_sec + rel,
                            source_note_id: n.id,
                            is_muri_conflict: false,
                        });
                    }
                }
            }
            NoteKind::Hold => {
                if (1..=8).contains(&n.lane) {
                    if let Some(pad) = PadId::new('A', n.lane) {
                        timelines[pad.dense_index()].push(PadWindow {
                            pad,
                            start_sec: n.time_sec,
                            end_sec: n.time_sec + n.hold_sec.max(rel) + rel,
                            source_note_id: n.id,
                            is_muri_conflict: false,
                        });
                    }
                }
            }
            NoteKind::Touch => {
                if let Some(pad) = n.touch_pad {
                    timelines[pad.dense_index()].push(PadWindow {
                        pad,
                        start_sec: n.time_sec,
                        end_sec: n.time_sec + rel,
                        source_note_id: n.id,
                        is_muri_conflict: false,
                    });
                }
            }
            NoteKind::TouchHold => {
                if let Some(pad) = n.touch_pad {
                    timelines[pad.dense_index()].push(PadWindow {
                        pad,
                        start_sec: n.time_sec,
                        end_sec: n.time_sec + n.hold_sec.max(rel) + rel,
                        source_note_id: n.id,
                        is_muri_conflict: false,
                    });
                }
            }
            NoteKind::Slide => {
                // 有头 Slide 星星头本身按下对应 A 区
                if !n.is_slide_no_head && (1..=8).contains(&n.lane) {
                    if let Some(pad) = PadId::new('A', n.lane) {
                        timelines[pad.dense_index()].push(PadWindow {
                            pad,
                            start_sec: n.time_sec,
                            end_sec: n.time_sec + rel,
                            source_note_id: n.id,
                            is_muri_conflict: false,
                        });
                    }
                }

                // 沿每条 Slide 轨迹以 60Hz 步进采样手部扫过的触控区
                for (tr_idx, track) in n.slides.iter().enumerate() {
                    let paths = sample_slide_track(track);
                    let t_start = track.start_time(n.time_sec);
                    let dur = track.duration_sec.max(1.0 / 60.0);
                    let radius = if track.is_wifi() {
                        cfg.wifi_radius_norm()
                    } else {
                        hand_r
                    };
                    let steps = ((dur * 60.0).ceil() as usize).clamp(8, 120);
                    let dt = dur / steps as f64;

                    for path in &paths {
                        let mut active_start: [Option<f64>; 33] = [None; 33];
                        for s in 0..=steps {
                            let frac = s as f64 / steps as f64;
                            let t = t_start + frac * dur;
                            let (pos, _) = path.sample(frac);
                            let mut now_hit = [false; 33];
                            for pad in hit_pads(pos, radius) {
                                now_hit[pad.dense_index()] = true;
                            }
                            for idx in 0..33 {
                                if now_hit[idx] {
                                    if active_start[idx].is_none() {
                                        active_start[idx] = Some(t);
                                    }
                                } else if let Some(st) = active_start[idx].take()
                                    && let Some(pad) = PadId::from_dense_index(idx)
                                {
                                    timelines[idx].push(PadWindow {
                                        pad,
                                        start_sec: st,
                                        end_sec: t + dt + rel,
                                        source_note_id: n.id,
                                        is_muri_conflict: false,
                                    });
                                }
                            }
                        }
                        for (idx, st_opt) in active_start.into_iter().enumerate() {
                            if let Some(st) = st_opt
                                && let Some(pad) = PadId::from_dense_index(idx)
                            {
                                timelines[idx].push(PadWindow {
                                    pad,
                                    start_sec: st,
                                    end_sec: t_start + dur + rel,
                                    source_note_id: n.id,
                                    is_muri_conflict: false,
                                });
                            }
                        }
                    }

                    slide_paths.push((note_idx, tr_idx, paths));
                }
            }
            NoteKind::NoiseZone => {}
        }
    }
}

/// 动态内屏无理检测：追踪 Slide 检查点是否被其他音符提前蹭完。
fn run_slide_too_fast_check(
    notes: &[&Note],
    slide_paths: &[(usize, usize, Vec<SampledPath>)],
    timelines: &[Vec<PadWindow>; 33],
    cfg: &MuriConfig,
    out: &mut Vec<MuriDiagnostic>,
) {
    for &(note_idx, tr_idx, ref paths) in slide_paths {
        let note = notes[note_idx];
        let track = &note.slides[tr_idx];
        let t_start = track.start_time(note.time_sec);
        let t_end = track.end_time(note.time_sec);
        let earliest_accept = (t_start - cfg.slide_leading_sec).max(note.time_sec - 0.15);
        // 如果滑星完成时间早于 `expected_end - slide_critical_sec`，即判定为提前蹭掉（内屏无理）
        let early_cutoff = t_end - cfg.slide_critical_sec;
        if early_cutoff <= earliest_accept + 0.02 {
            continue;
        }

        // 对每条子轨迹（普通 Slide 1 条，Wifi 3 条）提取有序检查点序列
        let mut all_lanes_early = true;
        let mut latest_lane_finish = 0.0_f64;
        let mut culprit_note_id: Option<usize> = None;
        let mut last_pad: Option<PadId> = None;

        for path in paths {
            let checkpoints = extract_path_checkpoints(path, cfg.wifi_need_c && track.is_wifi());
            if checkpoints.len() < 2 {
                all_lanes_early = false;
                break;
            }
            let Some((finish_t, cause_id)) = simulate_checkpoints_other_notes(
                &checkpoints,
                earliest_accept,
                early_cutoff,
                note.id,
                timelines,
            ) else {
                all_lanes_early = false;
                break;
            };
            if finish_t > latest_lane_finish {
                latest_lane_finish = finish_t;
                culprit_note_id = cause_id;
                last_pad = checkpoints.last().copied();
            }
        }

        if all_lanes_early && culprit_note_id.is_some() {
            let delta_ms = (latest_lane_finish - t_end) * 1000.0;
            let cause_desc = culprit_note_id
                .and_then(|cid| notes.iter().find(|n| n.id == cid))
                .map(|cn| format!("\"{}\" (L{},C{})", cn.raw, cn.span.line, cn.span.col))
                .unwrap_or_else(|| "其他并发操作".to_owned());

            out.push(MuriDiagnostic {
                kind: MuriKind::SlideTooFast,
                level: MuriAlertLevel::Muri,
                time_sec: latest_lane_finish,
                note_id: note.id,
                cause_note_id: culprit_note_id,
                span: note.span,
                delta_ms: Some(delta_ms),
                pad: last_pad,
                title: "内屏无理（滑星被提前蹭掉）".to_owned(),
                detail: format!(
                    "\"{}\" (L{},C{}) 可能被 {} 提前蹭完 ({:+.0} ms)",
                    note.raw, note.span.line, note.span.col, cause_desc, delta_ms
                ),
            });
        }
    }
}

/// 沿采样路径提取去重后的有序触控区检查点列表。
fn extract_path_checkpoints(path: &SampledPath, force_c: bool) -> Vec<PadId> {
    let mut seq = Vec::new();
    let samples = 36;
    for i in 0..=samples {
        let t = i as f64 / samples as f64;
        let (pos, _) = path.sample(t);
        // 选取距离最近的触控区作为该处主检查点
        let mut best_pad = None;
        let mut best_d = f64::INFINITY;
        for pad in PadId::all() {
            let d = pos.dist(pad_center(pad));
            if d < best_d {
                best_d = d;
                best_pad = Some(pad);
            }
        }
        if let Some(p) = best_pad
            && seq.last().copied() != Some(p)
        {
            seq.push(p);
        }
    }
    if force_c && !seq.contains(&PadId::C) && seq.len() >= 2 {
        let mid = seq.len() / 2;
        seq.insert(mid, PadId::C);
    }
    seq
}

/// 仅利用“其他音符”的触控区窗口模拟滑星是否会在 `cutoff` 之前被完整蹭通。
/// 支持真实 maimai 规则：允许跳过最多 1 个中间检查点（相邻两区可直接触发下一区）。
fn simulate_checkpoints_other_notes(
    checkpoints: &[PadId],
    start_after: f64,
    cutoff: f64,
    self_note_id: usize,
    timelines: &[Vec<PadWindow>; 33],
) -> Option<(f64, Option<usize>)> {
    let mut cur_time = start_after;
    let mut cp_idx = 0usize;
    let mut last_cause: Option<usize> = None;

    while cp_idx < checkpoints.len() {
        let cur_pad = checkpoints[cp_idx];
        let mut best_hit = earliest_other_hit(&timelines[cur_pad.dense_index()], cur_time, cutoff, self_note_id)
            .map(|(t, cid)| (t, cid, cp_idx + 1));

        // 若不是最后一个检查点，允许跳过当前检查点直接命中下一个
        if cp_idx + 1 < checkpoints.len() {
            let next_pad = checkpoints[cp_idx + 1];
            if let Some((t2, cid2)) =
                earliest_other_hit(&timelines[next_pad.dense_index()], cur_time, cutoff, self_note_id)
            {
                let take_skip = match best_hit {
                    Some((t1, _, _)) => t2 < t1,
                    None => true,
                };
                if take_skip {
                    best_hit = Some((t2, cid2, cp_idx + 2));
                }
            }
        }

        let (hit_t, cid, next_idx) = best_hit?;
        cur_time = hit_t;
        last_cause = Some(cid);
        cp_idx = next_idx;
    }

    Some((cur_time, last_cause))
}

fn earliest_other_hit(
    windows: &[PadWindow],
    min_time: f64,
    max_time: f64,
    self_note_id: usize,
) -> Option<(f64, usize)> {
    for w in windows {
        if w.source_note_id == self_note_id {
            continue;
        }
        if w.start_sec > max_time {
            break;
        }
        if w.end_sec >= min_time {
            let hit_t = w.start_sec.max(min_time);
            if hit_t <= max_time {
                return Some((hit_t, w.source_note_id));
            }
        }
    }
    None
}

/// 动态多押无理检测：在每个音符时刻统计同时活跃且无法单手合并的独立手部位置数，超过 2 只手即报错。
fn run_multi_touch_check(
    notes: &[&Note],
    slide_paths: &[(usize, usize, Vec<SampledPath>)],
    cfg: &MuriConfig,
    out: &mut Vec<MuriDiagnostic>,
) {
    let cluster_dist = cfg.hand_cluster_max_norm();
    let mut sampled_times: Vec<f64> = Vec::with_capacity(notes.len());
    for &n in notes {
        if sampled_times
            .last()
            .is_none_or(|&prev| (n.time_sec - prev).abs() > 0.005)
        {
            sampled_times.push(n.time_sec);
        }
    }

    // 记录每个时间点的并发动作位置
    for &t in &sampled_times {
        let mut actions: Vec<(Vec2, &Note)> = Vec::new();

        for &n in notes {
            match n.kind {
                NoteKind::Tap => {
                    if (n.time_sec - t).abs() <= 0.018 && (1..=8).contains(&n.lane) {
                        actions.push((button_pos(n.lane), n));
                    }
                }
                NoteKind::Hold => {
                    // Hold 释放前 33ms 允许提前松手
                    let hold_active_end = n.time_sec + (n.hold_sec - 0.033).max(0.0);
                    if t >= n.time_sec - 0.015 && t <= hold_active_end + 0.005 && (1..=8).contains(&n.lane) {
                        actions.push((button_pos(n.lane), n));
                    }
                }
                NoteKind::Touch => {
                    if (n.time_sec - t).abs() <= 0.018
                        && let Some(pad) = n.touch_pad
                    {
                        actions.push((pad_center(pad), n));
                    }
                }
                NoteKind::TouchHold => {
                    let hold_active_end = n.time_sec + (n.hold_sec - 0.033).max(0.0);
                    if t >= n.time_sec - 0.015
                        && t <= hold_active_end + 0.005
                        && let Some(pad) = n.touch_pad
                    {
                        actions.push((pad_center(pad), n));
                    }
                }
                NoteKind::Slide => {
                    if !n.is_slide_no_head
                        && (n.time_sec - t).abs() <= 0.018
                        && (1..=8).contains(&n.lane)
                    {
                        actions.push((button_pos(n.lane), n));
                    }
                }
                NoteKind::NoiseZone => {}
            }
        }

        // 加入此时正在滑动中的 Slide 手部当前位置
        for &(note_idx, tr_idx, ref paths) in slide_paths {
            let n = notes[note_idx];
            let tr = &n.slides[tr_idx];
            let ts = tr.start_time(n.time_sec);
            let te = tr.end_time(n.time_sec);
            if t > ts + 0.02 && t < te - 0.02 && tr.duration_sec > 0.05 {
                let frac = ((t - ts) / tr.duration_sec).clamp(0.0, 1.0);
                let (pos, _) = paths[0].sample(frac);
                actions.push((pos, n));
            }
        }

        if actions.len() <= 2 {
            continue;
        }

        // 贪心连通聚类：距离 <= hand_cluster_max_norm 的相邻触控可视为单手兼顾
        let mut clusters: Vec<Vec<usize>> = Vec::new();
        for (i, &(pos, _)) in actions.iter().enumerate() {
            let mut placed = false;
            for cl in &mut clusters {
                let fits = cl.iter().all(|&j| actions[j].0.dist(pos) <= cluster_dist);
                if fits {
                    cl.push(i);
                    placed = true;
                    break;
                }
            }
            if !placed {
                clusters.push(vec![i]);
            }
        }

        if clusters.len() > 2 {
            let lead = actions[0].1;
            let involved: Vec<String> = actions
                .iter()
                .map(|(_, n)| format!("\"{}\"(L{},C{})", n.raw, n.span.line, n.span.col))
                .collect();
            out.push(MuriDiagnostic {
                kind: MuriKind::MultiTouch,
                level: MuriAlertLevel::Muri,
                time_sec: t,
                note_id: lead.id,
                cause_note_id: None,
                span: lead.span,
                delta_ms: None,
                pad: lead.touch_pad.or_else(|| PadId::new('A', lead.lane)),
                title: format!("多押无理（需 {} 只手）", clusters.len()),
                detail: format!(
                    "该时刻可能形成 {} 押：{}",
                    clusters.len(),
                    involved.join(" ")
                ),
            });
        }
    }
}
