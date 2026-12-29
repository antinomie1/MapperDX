//! 真实街机打击音 WAV 加载（自动定位 `assets/SFX` 并支持用户目录覆盖）、K 加权响度归一化与高精度离线混音。

use std::f64::consts::PI;
use std::path::{Path, PathBuf};

pub use mapperdx_simai::sfx::{SfxEvent, SfxKind, build_sfx_events};

use crate::decode::{AudioTrack, DEFAULT_SAMPLE_RATE, decode_audio_file};

/// 目标 K 加权 75ms 瞬时响度（`-13.5 dBFS`），与网页端 `computeSfxNormGain` 保持一致。
const SFX_TARGET_K_RMS: f64 = 0.211_348_903_983_664_65;
const SFX_LOUDNESS_WINDOW_SEC: f64 = 0.075;
const SFX_NORM_GAIN_MIN: f64 = 0.25;
const SFX_NORM_GAIN_MAX: f64 = 2.0;

#[derive(Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    fn k_shelf(sample_rate: f64) -> Self {
        let db = 3.999_843_853_973_347_f64;
        let f0 = 1_681.974_450_955_533_f64;
        let q = 0.707_175_236_955_419_6_f64;
        let k = (PI * f0 / sample_rate).tan();
        let vh = 10.0_f64.powf(db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b0: (vh + vb * k / q + k * k) / a0,
            b1: 2.0 * (k * k - vh) / a0,
            b2: (vh - vb * k / q + k * k) / a0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn k_highpass(sample_rate: f64) -> Self {
        let f0 = 38.135_470_876_024_44_f64;
        let q = 0.500_327_037_323_877_3_f64;
        let k = (PI * f0 / sample_rate).tan();
        let a0 = 1.0 + k / q + k * k;
        Self {
            b0: 1.0 / a0,
            b1: -2.0 / a0,
            b2: 1.0 / a0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x0: f64) -> f64 {
        let y0 = self.b0 * x0 + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x0;
        self.y2 = self.y1;
        self.y1 = y0;
        y0
    }
}

/// 计算交错立体声 PCM 的 ITU-R BS.1770 K 加权 75ms 瞬时最大 RMS。
pub fn measure_k_weighted_rms_stereo(samples: &[f32], sample_rate: u32) -> f64 {
    let frames = samples.len() / 2;
    if frames == 0 || sample_rate == 0 {
        return 0.0;
    }
    let sr = sample_rate as f64;
    let mut ls1 = Biquad::k_shelf(sr);
    let mut ls2 = Biquad::k_highpass(sr);
    let mut rs1 = Biquad::k_shelf(sr);
    let mut rs2 = Biquad::k_highpass(sr);

    let win = ((sr * SFX_LOUDNESS_WINDOW_SEC).round() as usize).max(1);
    let mut ring = vec![0.0_f64; win];
    let mut ring_idx = 0usize;
    let mut sum = 0.0_f64;
    let mut best_mean = 0.0_f64;

    for f in 0..frames {
        let l = ls2.process(ls1.process(samples[f * 2] as f64));
        let r = rs2.process(rs1.process(samples[f * 2 + 1] as f64));
        let p = 0.5 * (l * l + r * r);
        if f < win {
            ring[f] = p;
            sum += p;
            if f + 1 == win {
                best_mean = best_mean.max(sum / win as f64);
            }
        } else {
            sum += p - ring[ring_idx];
            ring[ring_idx] = p;
            ring_idx = (ring_idx + 1) % win;
            best_mean = best_mean.max(sum / win as f64);
        }
    }
    if frames < win {
        best_mean = sum / frames as f64;
    }
    best_mean.max(0.0).sqrt()
}

/// 按 ITU-R BS.1770 K 加权 75ms 瞬时响度归一化立体声打击音，消除不同音源间响度断层。
fn normalize_sfx_stereo(samples: &mut [f32], sample_rate: u32) {
    let peak = samples
        .iter()
        .fold(0.0_f64, |acc, &s| acc.max((s as f64).abs()));
    if peak <= 1e-6 {
        return;
    }
    let k_rms = measure_k_weighted_rms_stereo(samples, sample_rate);
    if k_rms <= 1e-6 {
        return;
    }
    let gain = (SFX_TARGET_K_RMS / k_rms)
        .clamp(SFX_NORM_GAIN_MIN, SFX_NORM_GAIN_MAX)
        .min(1.0 / peak) as f32;
    if (gain - 1.0).abs() > 1e-4 {
        for s in samples {
            *s *= gain;
        }
    }
}

/// 自动查找内置 `assets/SFX` 目录（按可执行文件同级 -> 工作目录 -> 开发工作区顺序探测）。
pub fn default_sfx_dir() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in ["assets/SFX", "../assets/SFX", "../../assets/SFX"] {
            let p = dir.join(rel);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    let cwd_assets = PathBuf::from("assets/SFX");
    if cwd_assets.is_dir() {
        return Some(cwd_assets);
    }
    let manifest_assets = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/SFX");
    if manifest_assets.is_dir() {
        return Some(manifest_assets);
    }
    None
}

/// 内存常驻打击音音色库（交错立体声 f32 PCM，直接解码自真实 WAV 资产）。
#[derive(Debug, Clone)]
pub struct SfxBank {
    pub sample_rate: u32,
    clips: [Vec<f32>; SfxKind::COUNT],
}

impl SfxBank {
    /// 快速构造空音效库（用于启动阶段零阻塞初始化，后台线程异步解码完成后热替换）。
    pub fn empty(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            clips: std::array::from_fn(|_| Vec::new()),
        }
    }

    /// 加载内置 `assets/SFX` 真实音效，并用可选的用户目录覆盖对应文件（并行解码并归一化响度）。
    pub fn load_with_override(sample_rate: u32, custom_dir: Option<&Path>) -> Self {
        let mut clips: [Vec<f32>; SfxKind::COUNT] = std::array::from_fn(|_| Vec::new());
        let builtin = default_sfx_dir();

        let search_dirs: Vec<&Path> = [custom_dir, builtin.as_deref()]
            .into_iter()
            .flatten()
            .filter(|d| d.is_dir())
            .collect();

        let resolved: Vec<(SfxKind, PathBuf)> = SfxKind::ALL
            .into_iter()
            .filter_map(|kind| {
                for dir in &search_dirs {
                    for fname in kind.file_candidates() {
                        let path = dir.join(fname);
                        if path.is_file() {
                            return Some((kind, path));
                        }
                    }
                }
                None
            })
            .collect();

        let decoded: Vec<(SfxKind, Vec<f32>)> = std::thread::scope(|scope| {
            let handles: Vec<_> = resolved
                .into_iter()
                .map(|(kind, path)| {
                    scope.spawn(move || {
                        decode_audio_file(&path).ok().map(|track| {
                            let mut samples = track.resample(sample_rate).samples;
                            normalize_sfx_stereo(&mut samples, sample_rate);
                            (kind, samples)
                        })
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok().flatten())
                .collect()
        });
        for (kind, samples) in decoded {
            clips[kind as usize] = samples;
        }

        Self { sample_rate, clips }
    }

    pub fn loaded_count(&self) -> usize {
        self.clips.iter().filter(|c| !c.is_empty()).count()
    }

    #[inline]
    pub fn clip(&self, kind: SfxKind) -> &[f32] {
        &self.clips[kind as usize]
    }
}

impl Default for SfxBank {
    fn default() -> Self {
        Self::load_with_override(DEFAULT_SAMPLE_RATE, None)
    }
}

/// 离线将 BGM 与打击音事件高精度混音为单个立体声 `AudioTrack`。
pub fn mix_offline_pcm(
    bgm: Option<&AudioTrack>,
    events: &[SfxEvent],
    bank: &SfxBank,
    start_sec: f64,
    end_sec: f64,
    bgm_volume: f32,
    sfx_volume: f32,
) -> AudioTrack {
    let sr = bank.sample_rate;
    let dur = (end_sec - start_sec).max(0.1);
    let total_frames = (dur * sr as f64).ceil() as usize;
    let mut out = vec![0.0_f32; total_frames * 2];

    if let Some(track) = bgm {
        let resampled = if track.sample_rate == sr {
            std::borrow::Cow::Borrowed(track)
        } else {
            std::borrow::Cow::Owned(track.resample(sr))
        };
        let src_start = (start_sec.max(0.0) * sr as f64).round() as usize;
        let src_frames = resampled.frame_count();
        for f in 0..total_frames {
            let sf = src_start + f;
            if sf >= src_frames {
                break;
            }
            out[f * 2] += resampled.samples[sf * 2] * bgm_volume;
            out[f * 2 + 1] += resampled.samples[sf * 2 + 1] * bgm_volume;
        }
    }

    if sfx_volume > 0.001 {
        for ev in events {
            if ev.time_sec < start_sec - 0.5 || ev.time_sec > end_sec {
                continue;
            }
            let rel_sec = ev.time_sec - start_sec;
            let clip = bank.clip(ev.kind);
            let clip_frames = clip.len() / 2;
            let dst_start_signed = (rel_sec * sr as f64).round() as isize;
            let gain = ev.gain * sfx_volume;
            for cf in 0..clip_frames {
                let df = dst_start_signed + cf as isize;
                if df < 0 {
                    continue;
                }
                let df = df as usize;
                if df >= total_frames {
                    break;
                }
                out[df * 2] += clip[cf * 2] * gain;
                out[df * 2 + 1] += clip[cf * 2 + 1] * gain;
            }
        }
    }

    for s in &mut out {
        if s.abs() > 0.85 {
            *s = s.tanh();
        }
    }

    AudioTrack {
        sample_rate: sr,
        samples: out,
    }
}
