//! 谱面物量统计、DX 分数与时间密度曲线。

use serde::{Deserialize, Serialize};

use crate::model::{Chart, NoteKind};

/// 密度直方图单个时间桶（默认每秒 1 桶）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DensityBucket {
    pub time_sec: f64,
    pub tap: u32,
    pub hold: u32,
    pub slide: u32,
    pub touch: u32,
    pub break_notes: u32,
    pub total: u32,
}

/// 谱面完整统计快照。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChartStats {
    pub total_notes: u32,
    pub tap_count: u32,
    pub hold_count: u32,
    pub slide_count: u32,
    pub touch_count: u32,
    pub touch_hold_count: u32,
    pub break_count: u32,
    pub ex_count: u32,
    pub each_count: u32,
    pub mine_count: u32,
    pub noise_zone_count: u32,
    /// DX 满分（每物量 3 分）
    pub max_dx_score: u32,
    /// 基础达成率权重总分（Tap=500, Hold=1000, Slide=1500, Touch=500, Break=2500）
    pub base_score_weight: u64,
    /// Break 绝赞总额外分（100 * break_count，折算 1.0000% 额外达成率）
    pub break_bonus_weight: u64,
    pub duration_sec: f64,
    pub avg_nps: f64,
    pub peak_nps: f64,
    pub min_bpm: f64,
    pub max_bpm: f64,
    pub bpm_change_count: usize,
    pub hs_change_count: usize,
    pub density_buckets: Vec<DensityBucket>,
}

/// 计算给定谱面的完整统计数据（`bucket_sec` 建议 `1.0` 秒）。
pub fn compute_stats(chart: &Chart, bucket_sec: f64) -> ChartStats {
    let bucket_w = bucket_sec.max(0.25);
    let mut stats = ChartStats {
        duration_sec: chart.duration_sec,
        bpm_change_count: chart.bpm_changes.len(),
        hs_change_count: chart.hs_changes.len(),
        ..Default::default()
    };

    if !chart.bpm_changes.is_empty() {
        let mut min_b = f64::INFINITY;
        let mut max_b = 0.0_f64;
        for bc in &chart.bpm_changes {
            min_b = min_b.min(bc.bpm);
            max_b = max_b.max(bc.bpm);
        }
        stats.min_bpm = if min_b.is_finite() { min_b } else { 0.0 };
        stats.max_bpm = max_b;
    }

    let bucket_count = ((chart.duration_sec.max(1.0) / bucket_w).ceil() as usize).max(1);
    let mut buckets = (0..bucket_count)
        .map(|i| DensityBucket {
            time_sec: i as f64 * bucket_w,
            tap: 0,
            hold: 0,
            slide: 0,
            touch: 0,
            break_notes: 0,
            total: 0,
        })
        .collect::<Vec<_>>();

    for note in &chart.notes {
        if note.kind == NoteKind::NoiseZone {
            stats.noise_zone_count += 1;
            continue;
        }
        if note.is_mine {
            stats.mine_count += 1;
            continue;
        }
        if note.is_fake {
            continue;
        }

        let b_idx = ((note.time_sec.max(0.0) / bucket_w).floor() as usize).min(bucket_count - 1);

        if note.is_each {
            stats.each_count += 1;
        }
        if note.is_ex {
            stats.ex_count += 1;
        }

        match note.kind {
            NoteKind::Tap => {
                stats.tap_count += 1;
                stats.total_notes += 1;
                buckets[b_idx].tap += 1;
                buckets[b_idx].total += 1;
                if note.is_break {
                    stats.break_count += 1;
                    stats.base_score_weight += 2500;
                    buckets[b_idx].break_notes += 1;
                } else {
                    stats.base_score_weight += 500;
                }
            }
            NoteKind::Hold => {
                stats.hold_count += 1;
                stats.total_notes += 1;
                buckets[b_idx].hold += 1;
                buckets[b_idx].total += 1;
                if note.is_break {
                    stats.break_count += 1;
                    stats.base_score_weight += 2500;
                    buckets[b_idx].break_notes += 1;
                } else {
                    stats.base_score_weight += 1000;
                }
            }
            NoteKind::Touch => {
                stats.touch_count += 1;
                stats.total_notes += 1;
                buckets[b_idx].touch += 1;
                buckets[b_idx].total += 1;
                if note.is_break {
                    stats.break_count += 1;
                    stats.base_score_weight += 2500;
                    buckets[b_idx].break_notes += 1;
                } else {
                    stats.base_score_weight += 500;
                }
            }
            NoteKind::TouchHold => {
                stats.touch_hold_count += 1;
                stats.total_notes += 1;
                buckets[b_idx].touch += 1;
                buckets[b_idx].total += 1;
                if note.is_break {
                    stats.break_count += 1;
                    stats.base_score_weight += 2500;
                    buckets[b_idx].break_notes += 1;
                } else {
                    stats.base_score_weight += 1000;
                }
            }
            NoteKind::Slide => {
                // 星星头（若非无头）计入 Tap/Break
                if !note.is_slide_no_head {
                    stats.tap_count += 1;
                    stats.total_notes += 1;
                    buckets[b_idx].tap += 1;
                    buckets[b_idx].total += 1;
                    if note.is_break {
                        stats.break_count += 1;
                        stats.base_score_weight += 2500;
                        buckets[b_idx].break_notes += 1;
                    } else {
                        stats.base_score_weight += 500;
                    }
                }
                // 每条滑星轨道单独计入 Slide 物量
                for tr in &note.slides {
                    if tr.is_mine {
                        stats.mine_count += 1;
                        continue;
                    }
                    stats.slide_count += 1;
                    stats.total_notes += 1;
                    let s_idx = ((tr.start_time(note.time_sec).max(0.0) / bucket_w).floor() as usize)
                        .min(bucket_count - 1);
                    buckets[s_idx].slide += 1;
                    buckets[s_idx].total += 1;
                    if tr.is_break {
                        stats.break_count += 1;
                        stats.base_score_weight += 2500;
                        buckets[s_idx].break_notes += 1;
                    } else {
                        stats.base_score_weight += 1500;
                    }
                }
            }
            NoteKind::NoiseZone => {}
        }
    }

    stats.max_dx_score = stats.total_notes * 3;
    stats.break_bonus_weight = stats.break_count as u64 * 100;
    if stats.duration_sec > 0.1 {
        stats.avg_nps = stats.total_notes as f64 / stats.duration_sec;
    }
    stats.peak_nps = buckets
        .iter()
        .map(|b| b.total as f64 / bucket_w)
        .fold(0.0_f64, f64::max);
    stats.density_buckets = buckets;
    stats
}
