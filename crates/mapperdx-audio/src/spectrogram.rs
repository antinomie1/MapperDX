//! 基于 `rustfft` 的高速 STFT 频谱图与波形峰值提取。

use std::f32::consts::TAU;

use rustfft::{FftPlanner, num_complex::Complex};

use crate::decode::AudioTrack;

/// 提取后的频谱图与波形数据（可直接上传 GPU 纹理或绘制至时间轴）。
#[derive(Debug, Clone)]
pub struct SpectrogramData {
    /// 频谱时间帧列数
    pub width: u32,
    /// 频率通道行数（低频在下，高频在上）
    pub height: u32,
    pub duration_sec: f64,
    /// 与 `width` 等长的波形振幅包络 `(min, max)`
    pub waveform_peaks: Vec<(f32, f32)>,
    /// RGBA8 频谱像素缓冲（`width * height * 4` 字节）
    pub pixels_rgba: Vec<u8>,
}

/// 从立体声音轨高速生成对数频率 STFT 频谱图与波形峰值包络。
pub fn compute_spectrogram(track: &AudioTrack, target_cols: u32, freq_bins: u32) -> SpectrogramData {
    let width = target_cols.clamp(32, 4096);
    let height = freq_bins.clamp(16, 256);
    let total_frames = track.frame_count();
    let duration_sec = track.duration_sec();

    if total_frames == 0 || track.sample_rate == 0 {
        return SpectrogramData {
            width,
            height,
            duration_sec: 0.0,
            waveform_peaks: vec![(0.0, 0.0); width as usize],
            pixels_rgba: vec![0; (width * height * 4) as usize],
        };
    }

    // 混合为单声道做 FFT 与峰值统计
    let mut mono = Vec::with_capacity(total_frames);
    for pair in track.samples.as_chunks::<2>().0 {
        mono.push(0.5 * (pair[0] + pair[1]));
    }

    let fft_size = 1024usize;
    let half_fft = fft_size / 2;
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(fft_size);

    // 预计算 Hann 窗
    let window: Vec<f32> = (0..fft_size)
        .map(|i| 0.5 * (1.0 - (TAU * i as f32 / (fft_size - 1) as f32).cos()))
        .collect();

    // 预计算对数频率映射（40Hz .. 16kHz）
    let sr = track.sample_rate as f32;
    let min_hz = 40.0_f32;
    let max_hz = (sr * 0.45).clamp(1000.0, 16_000.0);
    let log_ratio = (max_hz / min_hz).ln();
    let row_bin_ranges: Vec<(usize, usize)> = (0..height)
        .map(|row| {
            // row=0 为图像顶行（高频），row=height-1 为底行（低频）
            let f_hi = 1.0 - (row as f32 / height as f32);
            let f_lo = 1.0 - ((row + 1) as f32 / height as f32);
            let hz_lo = min_hz * (log_ratio * f_lo).exp();
            let hz_hi = min_hz * (log_ratio * f_hi).exp();
            let b0 = ((hz_lo * fft_size as f32 / sr).floor() as usize).clamp(1, half_fft - 1);
            let b1 = ((hz_hi * fft_size as f32 / sr).ceil() as usize).clamp(b0 + 1, half_fft);
            (b0, b1)
        })
        .collect();

    let mut waveform_peaks = Vec::with_capacity(width as usize);
    let mut pixels_rgba = vec![0u8; (width * height * 4) as usize];
    let mut fft_buf = vec![Complex::new(0.0_f32, 0.0); fft_size];

    for col in 0..width as usize {
        let f_start = (col * total_frames) / width as usize;
        let f_end = (((col + 1) * total_frames) / width as usize)
            .max(f_start + 1)
            .min(total_frames);

        // 1. 波形包络
        let mut mn = 0.0_f32;
        let mut mx = 0.0_f32;
        for &s in &mono[f_start..f_end] {
            if s < mn {
                mn = s;
            }
            if s > mx {
                mx = s;
            }
        }
        waveform_peaks.push((mn, mx));

        // 2. STFT 频谱列
        let center = (f_start + f_end) / 2;
        let win_start = center.saturating_sub(fft_size / 2);
        for k in 0..fft_size {
            let sample = mono.get(win_start + k).copied().unwrap_or(0.0);
            fft_buf[k] = Complex::new(sample * window[k], 0.0);
        }
        fft.process(&mut fft_buf);

        for (row, &(b0, b1)) in row_bin_ranges.iter().enumerate() {
            let mut energy = 0.0_f32;
            for c in &fft_buf[b0..b1] {
                let mag = c.norm() / (fft_size as f32 * 0.25);
                if mag > energy {
                    energy = mag;
                }
            }
            // dB 归一化到 [0.0, 1.0]（动态范围 -72dB .. 0dB）
            let db = 20.0 * (energy + 1e-6).log10();
            let norm = ((db + 72.0) / 72.0).clamp(0.0, 1.0);
            let rgba = inferno_cyan_colormap(norm);
            let px = (row * width as usize + col) * 4;
            pixels_rgba[px..px + 4].copy_from_slice(&rgba);
        }
    }

    SpectrogramData {
        width,
        height,
        duration_sec,
        waveform_peaks,
        pixels_rgba,
    }
}

/// 高对比度音频频谱渐变色（深海黑 -> 靛青 -> 亮青 -> 琥珀白），暗色编辑器中层次清晰。
fn inferno_cyan_colormap(v: f32) -> [u8; 4] {
    let t = v.clamp(0.0, 1.0);
    let (r, g, b) = if t < 0.25 {
        let u = t / 0.25;
        (0.04 + 0.04 * u, 0.06 + 0.14 * u, 0.10 + 0.28 * u)
    } else if t < 0.55 {
        let u = (t - 0.25) / 0.30;
        (0.08 + 0.06 * u, 0.20 + 0.45 * u, 0.38 + 0.42 * u)
    } else if t < 0.82 {
        let u = (t - 0.55) / 0.27;
        (0.14 + 0.72 * u, 0.65 + 0.20 * u, 0.80 - 0.35 * u)
    } else {
        let u = (t - 0.82) / 0.18;
        (0.86 + 0.14 * u, 0.85 + 0.15 * u, 0.45 + 0.52 * u)
    };
    [
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
        255,
    ]
}
