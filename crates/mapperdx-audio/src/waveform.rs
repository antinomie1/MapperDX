//! 高密度单声道波形包络提取（毫秒级峰值 + RMS，零 FFT 开销）。

use crate::decode::AudioTrack;

/// 高密度单声道波形包络数据（毫秒级峰值 + RMS，零 FFT 开销）。
#[derive(Debug, Clone)]
pub struct WaveformData {
    /// 总时长（秒）
    pub duration_sec: f64,
    /// 每列覆盖的音频时长（秒）
    pub seconds_per_col: f64,
    /// 每列真实最小/最大振幅 `(min, max)`，范围 `[-1.0, 1.0]`
    pub peaks: Vec<(f32, f32)>,
    /// 每列均方根能量 `rms`，范围 `[0.0, 1.0]`
    pub rms: Vec<f32>,
}

impl WaveformData {
    /// 聚合时间区间 `[t0, t1]` 内的真实最小峰值、最大峰值与最大 RMS（支持任意倍率无损缩放）。
    pub fn sample_range(&self, t0: f64, t1: f64) -> (f32, f32, f32) {
        if self.peaks.is_empty()
            || self.seconds_per_col <= 0.0
            || t1 <= 0.0
            || t0 >= self.duration_sec
        {
            return (0.0, 0.0, 0.0);
        }
        let n = self.peaks.len();
        let i0 = ((t0.max(0.0) / self.seconds_per_col).floor() as usize).min(n - 1);
        let i1 = ((t1.max(t0) / self.seconds_per_col).ceil() as usize).clamp(i0 + 1, n);
        let mut mn = 0.0_f32;
        let mut mx = 0.0_f32;
        let mut rms_max = 0.0_f32;
        for i in i0..i1 {
            let (a, b) = self.peaks[i];
            if a < mn {
                mn = a;
            }
            if b > mx {
                mx = b;
            }
            let r = self.rms[i];
            if r > rms_max {
                rms_max = r;
            }
        }
        (mn.clamp(-1.0, 1.0), mx.clamp(-1.0, 1.0), rms_max.clamp(0.0, 1.0))
    }
}

/// 高速线性遍历 PCM 生成高密度波形包络（默认约 250 列/秒，单次扫描 < 2ms）。
pub fn compute_waveform(track: &AudioTrack, cols_per_sec: f64) -> WaveformData {
    let total_frames = track.frame_count();
    let duration_sec = track.duration_sec();
    if total_frames == 0 || track.sample_rate == 0 || duration_sec <= 0.0 {
        return WaveformData {
            duration_sec: 0.0,
            seconds_per_col: 0.004,
            peaks: Vec::new(),
            rms: Vec::new(),
        };
    }

    let target_cols = ((duration_sec * cols_per_sec.clamp(50.0, 1000.0)).ceil() as usize)
        .clamp(256, 65_536)
        .min(total_frames);
    let seconds_per_col = duration_sec / target_cols as f64;
    let mut peaks = Vec::with_capacity(target_cols);
    let mut rms = Vec::with_capacity(target_cols);
    let pairs = track.samples.as_chunks::<2>().0;

    for col in 0..target_cols {
        let f_start = (col * total_frames) / target_cols;
        let f_end = (((col + 1) * total_frames) / target_cols)
            .max(f_start + 1)
            .min(total_frames);
        let mut mn = 0.0_f32;
        let mut mx = 0.0_f32;
        let mut sq_sum = 0.0_f64;
        for pair in &pairs[f_start..f_end] {
            let s = 0.5 * (pair[0] + pair[1]);
            if s < mn {
                mn = s;
            }
            if s > mx {
                mx = s;
            }
            sq_sum += (s as f64) * (s as f64);
        }
        let count = (f_end - f_start).max(1) as f64;
        peaks.push((mn.clamp(-1.0, 1.0), mx.clamp(-1.0, 1.0)));
        rms.push((sq_sum / count).sqrt().clamp(0.0, 1.0) as f32);
    }

    WaveformData {
        duration_sec,
        seconds_per_col,
        peaks,
        rms,
    }
}
