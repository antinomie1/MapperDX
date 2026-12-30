//! 静态与动态 180 TPS 无理分析核心算法。

use std::collections::{BTreeMap, HashMap, HashSet};

use mapperdx_simai::geometry::{
    PadId, SampledPath, Vec2, hit_pads, pad_center, pad_radius, sample_slide_track, wifi_endpoints,
    wrap_lane,
};
use mapperdx_simai::slide_geom::{
    CanonicalSlide, StarSample, canonical_slide, segment_fractions, slide_geom_table,
};
use mapperdx_simai::{Chart, Note, NoteKind, SlideEndpoint, SlideTrack};

use crate::config::{JUDGE_TPS, MuriConfig};
use crate::types::{MuriAlertLevel, MuriDiagnostic, MuriKind, MuriReport, PadWindow};

// 星星头和每条滑轨可分别设置 FAKE 或 Mine，不能按头部状态过滤整颗 Slide。
fn head_endpoint(n: &Note) -> Option<SlideEndpoint> {
    if !n.counts_for_score() || n.is_slide_no_head {
        return None;
    }
    match n.kind {
        NoteKind::Touch | NoteKind::TouchHold => n.touch_pad.map(SlideEndpoint::Touch),
        NoteKind::NoiseZone => None,
        _ if n.is_d_lane => Some(SlideEndpoint::DButton(n.lane)),
        _ => Some(SlideEndpoint::Button(n.lane)),
    }
}

fn playable_tracks(n: &Note) -> impl Iterator<Item = (usize, &SlideTrack)> {
    n.slides
        .iter()
        .enumerate()
        .filter(|(_, tr)| !tr.is_fake && !tr.is_mine)
}

fn endpoint_pad(ep: SlideEndpoint) -> Option<PadId> {
    match ep {
        SlideEndpoint::Button(lane) => PadId::new('A', lane),
        SlideEndpoint::DButton(lane) => PadId::new('D', lane),
        SlideEndpoint::Touch(pad) => Some(pad),
    }
}

fn endpoint_label(ep: SlideEndpoint) -> String {
    match ep {
        SlideEndpoint::Button(lane) => format!("键位 {lane}"),
        SlideEndpoint::DButton(lane) => format!("键位 {lane}d"),
        SlideEndpoint::Touch(pad) => format!("触控区 {pad}"),
    }
}

/// 为 TouchSlide（拆分为独立 Touch 头 + 无头 Slide 体）映射 `slide.id -> head.id`。
fn map_touch_slide_heads(notes: &[&Note]) -> HashMap<usize, usize> {
    let mut touch_heads: HashMap<(i32, usize, PadId, usize, usize), usize> = HashMap::new();
    for &n in notes {
        if n.kind == NoteKind::Touch
            && let Some(pad) = n.touch_pad
            && n.span.byte_start < n.span.byte_end
        {
            touch_heads.insert(
                (
                    n.stream,
                    n.group_index,
                    pad,
                    n.span.byte_start,
                    n.span.byte_end,
                ),
                n.id,
            );
        }
    }
    let mut map = HashMap::new();
    for &n in notes {
        if n.kind == NoteKind::Slide
            && n.is_slide_no_head
            && let Some(pad) = n.touch_pad
            && n.span.byte_start < n.span.byte_end
            && let Some(&head_id) = touch_heads.get(&(
                n.stream,
                n.group_index,
                pad,
                n.span.byte_start,
                n.span.byte_end,
            ))
        {
            map.insert(n.id, head_id);
        }
    }
    map
}

/// 执行完整无理分析（静态检查 + 180 TPS 动态模拟）。
pub fn analyze_muri(chart: &Chart, config: &MuriConfig) -> MuriReport {
    let mut report = MuriReport::default();

    let active_notes: Vec<&Note> = chart
        .notes
        .iter()
        .filter(|n| head_endpoint(n).is_some() || playable_tracks(n).next().is_some())
        .collect();

    if active_notes.is_empty() {
        return report;
    }

    let touch_slide_heads = map_touch_slide_heads(&active_notes);

    // 1. 静态检查：叠键无理、撞尾无理、外键无理
    run_static_checks(
        &active_notes,
        &touch_slide_heads,
        config,
        &mut report.diagnostics,
    );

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
            &touch_slide_heads,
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
    let mut last_overlap = None;
    report.diagnostics.retain(|d| {
        if d.kind != MuriKind::Overlap {
            return true;
        }
        let time = (d.time_sec * 1e6).round() as i64;
        last_overlap.replace(time) != Some(time)
    });
    report.recompute_summary();
    report
}

const EPS: f64 = 1e-9;
const TAP_WINDOW: f64 = 27.0 / JUDGE_TPS;

/// 滑轨分区阈值同时包含内外圈，只取沿切线进入 A 区的点，排除离开原区的动作。
fn button_at_entry(slide: &CanonicalSlide, threshold: f32, start: u8) -> Option<SlideEndpoint> {
    let index = threshold as f64 * (slide.samples.len() - 1) as f64;
    let i = (index as usize).min(slide.samples.len() - 2);
    let point = |s: &StarSample| Vec2::new(s.x as f64, s.y as f64).scale(1.0 / 240.0);
    let a = point(&slide.samples[i]);
    let b = point(&slide.samples[i + 1]);
    let pos = a.lerp(b, index - i as f64);
    for lane in 1..=8 {
        let pad = PadId {
            ring: 'A',
            index: lane,
        };
        let offset = pad_center(pad).sub(pos);
        if offset.dot(b.sub(a)) > 0.0
            && offset.len() <= pad_radius(pad) + MuriConfig::px_to_norm(30.0)
        {
            return Some(SlideEndpoint::Button(wrap_lane(
                i32::from(start) + i32::from(lane) - 1,
            )));
        }
    }
    None
}

/// 返回各外键入区时间和末段临界时刻。扩展轨迹没有标准分区，沿用实际终点。
fn slide_entries(track: &SlideTrack, start: f64) -> (Vec<(SlideEndpoint, f64)>, f64) {
    let mut entries = Vec::new();
    let end = start + track.duration_sec;
    let Some(ep) = track.end_endpoint() else {
        return (entries, end);
    };
    if track.is_wifi() {
        let critical =
            start + track.duration_sec * slide_geom_table().wifi_1w5.critical_proportion as f64;
        entries.extend(
            wifi_endpoints(ep)
                .into_iter()
                .flatten()
                .map(|e| (e, critical)),
        );
        return (entries, critical);
    }
    let Some(slides) = track
        .segments
        .iter()
        .map(canonical_slide)
        .collect::<Option<Vec<_>>>()
    else {
        return (vec![(ep, end)], end);
    };
    let parts = segment_fractions(track, slides.iter().map(|s| s.samples.as_slice()));
    let mut critical = end;
    for ((seg, slide), (offset, duration)) in track.segments.iter().zip(slides).zip(parts) {
        let time =
            |fraction: f32| start + (offset + duration * fraction as f64) * track.duration_sec;
        critical = time(slide.critical_proportion);
        for area in slide.areas.iter().skip(1) {
            if let Some(button) = button_at_entry(slide, area.threshold, seg.start.lane_or_zero()) {
                entries.push((button, time(area.threshold)));
            }
        }
    }
    (entries, critical)
}

fn overlap(target: &Note, cause: &Note, pad: PadId) -> MuriDiagnostic {
    let delta_ms = (target.time_sec - cause.time_sec) * 1000.0;
    MuriDiagnostic {
        kind: MuriKind::Overlap,
        level: MuriAlertLevel::Muri,
        time_sec: target.time_sec,
        note_id: target.id,
        cause_note_id: Some(cause.id),
        span: target.span,
        delta_ms: Some(delta_ms),
        pad: Some(pad),
        title: format!("{pad} 叠键无理"),
        detail: format!(
            "\"{}\" (L{},C{}) 与 \"{}\" (L{},C{}) 在 {pad} 重叠",
            target.raw,
            target.span.line,
            target.span.col,
            cause.raw,
            cause.span.line,
            cause.span.col
        ),
    }
}

/// 叠键按传感器判断，滑轨碰撞则区分外键和 Touch。
fn run_static_checks(
    notes: &[&Note],
    touch_slide_heads: &HashMap<usize, usize>,
    cfg: &MuriConfig,
    out: &mut Vec<MuriDiagnostic>,
) {
    let overlap_sec = cfg.overlap_threshold_ms / 1000.0;
    let collide_sec = cfg.static_tap_on_slide_ms / 1000.0;
    let extra = (collide_sec - TAP_WINDOW).max(0.0);
    let collide_warn_sec = cfg.tap_on_slide_warning_ms / 1000.0;
    let head_tap_sec = cfg.slide_head_tap_ms / 1000.0;
    let mut events: HashMap<SlideEndpoint, Vec<&Note>> = HashMap::new();
    let mut occupied: [Option<(&Note, f64)>; 33] = [None; 33];
    for &n in notes {
        let Some(ep) = head_endpoint(n) else { continue };
        events.entry(ep).or_default().push(n);
        let Some(pad) = endpoint_pad(ep) else {
            continue;
        };
        let prev = &mut occupied[pad.dense_index()];
        if let Some((cause, end)) = *prev
            && n.time_sec <= end + overlap_sec + EPS
        {
            out.push(overlap(n, cause, pad));
        }
        let end = n.time_sec + n.hold_sec;
        if prev.is_none_or(|(_, old)| end > old) {
            *prev = Some((n, end));
        }
    }

    for &slide in notes {
        let companion = touch_slide_heads.get(&slide.id).copied();
        for (_, track) in playable_tracks(slide) {
            let Some(first) = track.segments.first() else {
                continue;
            };
            let start = track.start_time(slide.time_sec);
            let end = track.end_time(slide.time_sec);
            let (entries, critical) = slide_entries(track, start);
            let head = first.start;
            let extended = track.uses_extended_geometry();
            let has_tap = events.get(&head).is_some_and(|targets| {
                let i = targets.partition_point(|n| n.time_sec < start - EPS);
                targets[i..]
                    .iter()
                    .take_while(|n| n.time_sec <= start + EPS)
                    .any(|n| matches!(n.kind, NoteKind::Tap | NoteKind::Slide))
            });
            let last_index = entries.len();
            let contacts = std::iter::once((head, start)).chain(entries);
            for (i, (ep, enter)) in contacts.enumerate() {
                let Some(targets) = events.get(&ep) else {
                    continue;
                };
                let is_head = i == 0;
                let from = if is_head {
                    start + 1.0 / JUDGE_TPS
                } else if extended {
                    enter - collide_sec
                } else {
                    (enter - extra).max(start + 1.0 / JUDGE_TPS)
                };
                let until = enter + if is_head { head_tap_sec } else { collide_sec };
                let last = !is_head && (track.is_wifi() || i == last_index);
                let occupied_until = if last { end + extra } else { until };
                let begin = targets.partition_point(|n| n.time_sec + EPS < from);
                for &target in &targets[begin..] {
                    if target.time_sec > until.max(occupied_until) + EPS {
                        break;
                    }
                    if target.id == slide.id || companion == Some(target.id) {
                        continue;
                    }
                    let delay = target.time_sec - enter;
                    if target.time_sec > until + EPS {
                        if target.time_sec > critical + collide_sec + EPS
                            && let Some(pad) = endpoint_pad(ep)
                        {
                            out.push(overlap(target, slide, pad));
                        }
                        continue;
                    }
                    let (kind, source, warn) = if is_head {
                        (
                            MuriKind::SlideHeadTap,
                            "启动",
                            (!has_tap && delay <= 0.050 + EPS) || delay + EPS >= TAP_WINDOW,
                        )
                    } else {
                        (
                            MuriKind::TapOnSlide,
                            "轨迹",
                            delay.abs() > collide_warn_sec + EPS,
                        )
                    };
                    let level = if target.is_ex || warn {
                        MuriAlertLevel::Warning
                    } else {
                        MuriAlertLevel::Muri
                    };
                    let delta_ms = -delay * 1000.0;
                    out.push(MuriDiagnostic {
                        kind,
                        level,
                        time_sec: target.time_sec,
                        note_id: target.id,
                        cause_note_id: Some(slide.id),
                        span: target.span,
                        delta_ms: Some(delta_ms),
                        pad: endpoint_pad(ep),
                        title: format!("{} {}", endpoint_label(ep), kind.label_zh()),
                        detail: format!(
                            "\"{}\" (L{},C{}) 可能被滑星 \"{}\" (L{},C{}) {}蹭到 ({:+.0} ms)",
                            target.raw,
                            target.span.line,
                            target.span.col,
                            slide.raw,
                            slide.span.line,
                            slide.span.col,
                            source,
                            delta_ms
                        ),
                    });
                }
            }
        }
    }
}

fn press_duration(n: &Note) -> f64 {
    match n.kind {
        NoteKind::Hold if n.hold_sec > 3.0 / JUDGE_TPS + EPS => n.hold_sec,
        NoteKind::TouchHold => n.hold_sec,
        _ => 0.0,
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
        if let Some(pad) = head_endpoint(n).and_then(endpoint_pad) {
            let hold = press_duration(n);
            timelines[pad.dense_index()].push(PadWindow {
                pad,
                start_sec: n.time_sec,
                end_sec: n.time_sec + hold + rel,
                source_note_id: n.id,
                is_muri_conflict: false,
            });
        }

        // 沿每条 Slide 轨迹以 60Hz 步进采样手部扫过的触控区
        for (tr_idx, track) in playable_tracks(n) {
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
}

/// 动态内屏无理检测：追踪 Slide 检查点是否被其他音符提前蹭完。
fn run_slide_too_fast_check(
    notes: &[&Note],
    touch_slide_heads: &HashMap<usize, usize>,
    slide_paths: &[(usize, usize, Vec<SampledPath>)],
    timelines: &[Vec<PadWindow>; 33],
    cfg: &MuriConfig,
    out: &mut Vec<MuriDiagnostic>,
) {
    for &(note_idx, tr_idx, ref paths) in slide_paths {
        let note = notes[note_idx];
        let companion_head = touch_slide_heads.get(&note.id).copied();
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
                companion_head,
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
    self_head_id: Option<usize>,
    timelines: &[Vec<PadWindow>; 33],
) -> Option<(f64, Option<usize>)> {
    let mut cur_time = start_after;
    let mut cp_idx = 0usize;
    let mut last_cause: Option<usize> = None;

    while cp_idx < checkpoints.len() {
        let cur_pad = checkpoints[cp_idx];
        let mut best_hit = earliest_other_hit(
            &timelines[cur_pad.dense_index()],
            cur_time,
            cutoff,
            self_note_id,
            self_head_id,
        )
        .map(|(t, cid)| (t, cid, cp_idx + 1));

        // 若不是最后一个检查点，允许跳过当前检查点直接命中下一个
        if cp_idx + 1 < checkpoints.len() {
            let next_pad = checkpoints[cp_idx + 1];
            if let Some((t2, cid2)) = earliest_other_hit(
                &timelines[next_pad.dense_index()],
                cur_time,
                cutoff,
                self_note_id,
                self_head_id,
            ) {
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
    self_head_id: Option<usize>,
) -> Option<(f64, usize)> {
    for w in windows {
        if w.source_note_id == self_note_id || self_head_id == Some(w.source_note_id) {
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

#[derive(Clone, Copy)]
enum Hand<'a> {
    Press(SlideEndpoint),
    Trace(&'a SlideTrack, &'a SampledPath),
}

struct Action<'a> {
    note: &'a Note,
    start: f64,
    end: f64,
    hand: Hand<'a>,
}

/// 多押只统计外键和滑轨；Touch / TouchHold 仍参与触控区判定。
fn run_multi_touch_check(
    notes: &[&Note],
    slide_paths: &[(usize, usize, Vec<SampledPath>)],
    cfg: &MuriConfig,
    out: &mut Vec<MuriDiagnostic>,
) {
    let mut starts: HashMap<SlideEndpoint, Vec<f64>> = HashMap::new();
    for &(i, j, _) in slide_paths {
        let track = &notes[i].slides[j];
        if let Some(seg) = track.segments.first() {
            starts
                .entry(seg.start)
                .or_default()
                .push(track.start_time(notes[i].time_sec));
        }
    }
    for times in starts.values_mut() {
        times.sort_by(f64::total_cmp);
    }
    let starts_at = |ep: SlideEndpoint, t: f64| {
        starts.get(&ep).is_some_and(|times| {
            let i = times.partition_point(|&s| s <= t - 1.0 / JUDGE_TPS);
            times.get(i).is_some_and(|&s| s < t + 1.0 / JUDGE_TPS)
        })
    };

    let mut actions = Vec::with_capacity(notes.len() + slide_paths.len());
    for &note in notes {
        let Some(ep @ (SlideEndpoint::Button(_) | SlideEndpoint::DButton(_))) = head_endpoint(note)
        else {
            continue;
        };
        let start = note.time_sec;
        let hold = press_duration(note);
        // 同键的点按、头星和一帧以内的短 Hold 可复用滑轨启动动作。
        if hold == 0.0 && starts_at(ep, start) {
            continue;
        }
        let tail = start + hold;
        let end = if hold > 0.0 && starts_at(ep, tail) {
            tail
        } else {
            tail + cfg.release_delay_sec
        };
        actions.push(Action {
            note,
            start,
            end,
            hand: Hand::Press(ep),
        });
    }
    for &(i, j, ref paths) in slide_paths {
        let note = notes[i];
        let track = &note.slides[j];
        let start = track.start_time(note.time_sec);
        let tail = track.end_time(note.time_sec);
        let connected = track.end_endpoint().is_some_and(|ep| starts_at(ep, tail));
        let end = if connected || track.is_wifi() {
            tail
        } else {
            tail + cfg.release_delay_sec
        };
        // Wifi 用左右两条轨迹计算手数，中线只参与判定。
        let paths = match paths.as_slice() {
            [_, sides @ ..] if track.is_wifi() && paths.len() == 3 => sides,
            paths => paths,
        };
        for path in paths {
            actions.push(Action {
                note,
                start,
                end,
                hand: Hand::Trace(track, path),
            });
        }
    }
    actions.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.note.id.cmp(&b.note.id)));

    // 占用区间左闭右开。只有并发滑轨可能在两个动作边界之间分开或合并。
    let tick = |t: f64| ((t - EPS) * JUDGE_TPS).ceil() as i64;
    let mut active: Vec<usize> = Vec::new();
    let mut conflicts = BTreeMap::new();
    let mut next = 0;
    let mut now = actions.first().map_or(0, |a| tick(a.start));
    while next < actions.len() || !active.is_empty() {
        while next < actions.len() && tick(actions[next].start) <= now {
            active.push(next);
            next += 1;
        }
        active.retain(|&i| tick(actions[i].end) > now);
        let mut boundary = actions.get(next).map_or(i64::MAX, |a| tick(a.start));
        for &i in &active {
            boundary = boundary.min(tick(actions[i].end));
        }
        if active.len() < 3 {
            now = boundary;
            continue;
        }

        let t = now as f64 / JUDGE_TPS;
        let mut presses = HashSet::new();
        let mut traces: Vec<(usize, bool, Vec2, Vec2)> = Vec::new();
        let mut trace_count = 0;
        let mut sources = Vec::new();
        let mut shared = Vec::new();
        for &i in &active {
            let a = &actions[i];
            match a.hand {
                Hand::Press(ep) => {
                    if !presses.insert(ep) {
                        continue;
                    }
                }
                Hand::Trace(track, path) => {
                    let (pos, dir) = path.sample((t - a.start) / track.duration_sec.max(1e-9));
                    trace_count += 1;
                    if let Some(&(j, _, _, _)) = traces.iter().find(|&&(_, wifi, p, d)| {
                        wifi == track.is_wifi()
                            && p.dist(pos) < MuriConfig::px_to_norm(20.0)
                            && d.dot(dir) > 3.0_f64.to_radians().cos()
                    }) {
                        let other = &actions[j];
                        if !track.is_wifi()
                            && a.note.id == other.note.id
                            && (a.start - other.start).abs() < EPS
                        {
                            shared.push(i);
                        }
                        continue;
                    }
                    traces.push((i, track.is_wifi(), pos, dir));
                }
            }
            sources.push(i);
        }

        now = if trace_count >= 2 { now + 1 } else { boundary };
        let count = sources.len();
        let level = if count > 2 {
            MuriAlertLevel::Muri
        } else if count == 2 && !presses.is_empty() && !shared.is_empty() {
            sources.extend(shared);
            sources.sort_unstable();
            MuriAlertLevel::Warning
        } else {
            continue;
        };
        // 同一组动作只报告一次，分岔后确实需要三只手时升级为无理。
        if level == MuriAlertLevel::Muri {
            conflicts.insert(sources, level);
        } else {
            conflicts.entry(sources).or_insert(level);
        }
    }

    for (sources, level) in conflicts {
        let lead = &actions[sources[0]];
        let mut seen = HashSet::new();
        let involved: Vec<_> = sources
            .iter()
            .map(|&i| actions[i].note)
            .filter(|n| seen.insert(n.id))
            .map(|n| format!("\"{}\"(L{},C{})", n.raw, n.span.line, n.span.col))
            .collect();
        out.push(MuriDiagnostic {
            kind: MuriKind::MultiTouch,
            level,
            time_sec: lead.start,
            note_id: lead.note.id,
            cause_note_id: None,
            span: lead.note.span,
            delta_ms: None,
            pad: head_endpoint(lead.note).and_then(endpoint_pad),
            title: format!("多押无理（需 {} 只手）", sources.len()),
            detail: format!(
                "该时刻可能形成 {} 押：{}",
                sources.len(),
                involved.join(" ")
            ),
        });
    }
}
