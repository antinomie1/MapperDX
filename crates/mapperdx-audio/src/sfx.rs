//! 真实街机打击音 WAV 加载（自动定位 `assets/SFX` 并支持用户目录覆盖）与高精度离线混音。
//!
//! 打击音保持原始电平不做额外归一化。

use std::path::{Path, PathBuf};

pub use mapperdx_simai::sfx::{SfxEvent, SfxKind, build_sfx_events};

use crate::decode::{AudioTrack, DEFAULT_SAMPLE_RATE, decode_audio_file};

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
                        decode_audio_file(&path)
                            .ok()
                            .map(|track| (kind, track.resample(sample_rate).samples))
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
        let bgm_gain = bgm_volume * track.peak_norm_gain();
        let src_start = (start_sec.max(0.0) * sr as f64).round() as usize;
        let src_frames = resampled.frame_count();
        for f in 0..total_frames {
            let sf = src_start + f;
            if sf >= src_frames {
                break;
            }
            out[f * 2] += resampled.samples[sf * 2] * bgm_gain;
            out[f * 2 + 1] += resampled.samples[sf * 2 + 1] * bgm_gain;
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
