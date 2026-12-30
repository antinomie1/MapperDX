//! 官机标准烟花粒子系统（确定性 MT19937 粒子轨迹积分器）。
//!
//! 嵌入 `assets/fireworks/standard/emitters.json`（19 KB），以确定性 MT19937 粒子轨迹积分器
//! 实时采样 `Rainbow` / `Ring` / `Star` / `Rays` 四个 GPU 材质批次，支持任意时间点无状态 seek 与离线导出。

use std::cell::RefCell;
use std::f64::consts::TAU;
use std::sync::OnceLock;

use mapperdx_simai::{Note, NoteKind};
use serde::Deserialize;

use crate::timing::{
    LOGICAL_CANVAS_CENTER, LOGICAL_DISTANCE_EDGE, lane_unit_vector,
    touch_pad_logical_point_for_mode,
};

static EMITTERS_JSON: &str = include_str!("../../../assets/fireworks/standard/emitters.json");

pub const STANDARD_FW_DURATION_SEC: f64 = 1.50;
const VELOCITY_SAMPLE_RATE: f64 = 120.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandardFireworkMaterial {
    Star = 1,
    Rays = 2,
    Ring = 3,
    Rainbow = 4,
}

#[derive(Debug, Clone, Copy)]
pub struct StandardFireworkSprite {
    pub material: StandardFireworkMaterial,
    /// 相对触发中心的 1000-单位粒子偏移（映射到 540 逻辑空间需乘 `clip_radius * 2.0 / 1000.0`）
    pub offset_x: f32,
    pub offset_y: f32,
    pub diameter: f32,
    pub rotation_rad: f32,
    pub exposure: f32,
    pub color: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct StandardFireworkState {
    pub center_x: f32,
    pub center_y: f32,
    pub clip_radius: f32,
    pub burst_fade_start: f32,
    pub burst_fade_end: f32,
    pub anim_time: f32,
    pub brightness: f32,
    pub sprites: Vec<StandardFireworkSprite>,
}

// ============================================================================
// JSON 解析 & Hermite / Gradient 曲线
// ============================================================================

#[derive(Debug, Deserialize)]
struct RawCurve {
    #[serde(default)]
    mode: i32,
    #[serde(default)]
    max: f64,
    #[serde(default)]
    min: f64,
    #[serde(default)]
    hi: Vec<[f64; 4]>,
    #[serde(default)]
    lo: Vec<[f64; 4]>,
}

#[derive(Debug, Deserialize)]
struct RawGradient {
    #[serde(default)]
    rgb: Vec<[f64; 4]>,
    #[serde(default)]
    alpha: Vec<[f64; 2]>,
}

#[derive(Debug, Deserialize)]
struct RawEmitter {
    material: String,
    #[serde(default)]
    delay: f64,
    #[serde(default)]
    duration: f64,
    #[serde(default)]
    rate: f64,
    #[serde(default)]
    bursts: Vec<[f64; 2]>,
    life: Option<RawCurve>,
    size: Option<RawCurve>,
    speed: Option<RawCurve>,
    rotation: Option<RawCurve>,
    #[serde(rename = "angularVelocity")]
    angular_velocity: Option<RawCurve>,
    #[serde(rename = "sizeCurve")]
    size_curve: Option<RawCurve>,
    #[serde(rename = "velocityLimit")]
    velocity_limit: Option<RawCurve>,
    #[serde(rename = "colorHi")]
    color_hi: RawGradient,
    #[serde(rename = "colorLo")]
    color_lo: RawGradient,
    #[serde(rename = "colorRandom", default)]
    color_random: bool,
    #[serde(default)]
    radius: f64,
    #[serde(rename = "radiusThickness", default)]
    radius_thickness: f64,
    #[serde(default)]
    exposure: f32,
}

#[derive(Debug)]
struct Curve {
    mode: i32,
    max: f64,
    min: f64,
    hi: Vec<[f64; 4]>,
    lo: Vec<[f64; 4]>,
}

impl Curve {
    fn from_opt(raw: Option<RawCurve>) -> Self {
        match raw {
            Some(r) => Self {
                mode: r.mode,
                max: r.max,
                min: r.min,
                hi: r.hi,
                lo: r.lo,
            },
            None => Self {
                mode: 0,
                max: 0.0,
                min: 0.0,
                hi: Vec::new(),
                lo: Vec::new(),
            },
        }
    }

    fn sample_hermite(keys: &[[f64; 4]], time: f64) -> f64 {
        if keys.is_empty() {
            return 1.0;
        }
        if time <= keys[0][0] {
            return keys[0][1];
        }
        for i in 1..keys.len() {
            let next = keys[i];
            if time > next[0] {
                continue;
            }
            let prev = keys[i - 1];
            let dur = next[0] - prev[0];
            if dur.abs() < 1e-12 {
                return next[1];
            }
            let u = (time - prev[0]) / dur;
            let u2 = u * u;
            let u3 = u2 * u;
            return (2.0 * u3 - 3.0 * u2 + 1.0) * prev[1]
                + (u3 - 2.0 * u2 + u) * dur * prev[3]
                + (-2.0 * u3 + 3.0 * u2) * next[1]
                + (u3 - u2) * dur * next[2];
        }
        keys[keys.len() - 1][1]
    }

    fn sample(&self, time: f64, rand: f64) -> f64 {
        match self.mode {
            1 => Self::sample_hermite(&self.hi, time) * self.max,
            2 => {
                let lo = Self::sample_hermite(&self.lo, time) * self.min;
                let hi = Self::sample_hermite(&self.hi, time) * self.max;
                lo + (hi - lo) * rand
            }
            3 => self.min + (self.max - self.min) * rand,
            _ => self.max,
        }
    }
}

#[derive(Debug)]
struct Gradient {
    rgb: Vec<[f64; 4]>,
    alpha: Vec<[f64; 2]>,
}

impl Gradient {
    fn from_raw(r: RawGradient) -> Self {
        Self {
            rgb: r.rgb,
            alpha: r.alpha,
        }
    }

    fn sample(&self, time: f64) -> [f32; 4] {
        let mut out = [1.0_f32; 4];
        if !self.rgb.is_empty() {
            if time <= self.rgb[0][0] {
                out[0] = self.rgb[0][1] as f32;
                out[1] = self.rgb[0][2] as f32;
                out[2] = self.rgb[0][3] as f32;
            } else {
                let mut found = false;
                for i in 1..self.rgb.len() {
                    let next = self.rgb[i];
                    if time > next[0] {
                        continue;
                    }
                    let prev = self.rgb[i - 1];
                    let u = ((time - prev[0]) / (next[0] - prev[0]).max(1e-12)) as f32;
                    for c in 0..3 {
                        let a = prev[c + 1] as f32;
                        let b = next[c + 1] as f32;
                        out[c] = a + (b - a) * u;
                    }
                    found = true;
                    break;
                }
                if !found {
                    let last = self.rgb[self.rgb.len() - 1];
                    out[0] = last[1] as f32;
                    out[1] = last[2] as f32;
                    out[2] = last[3] as f32;
                }
            }
        }
        if !self.alpha.is_empty() {
            if time <= self.alpha[0][0] {
                out[3] = self.alpha[0][1] as f32;
            } else {
                let mut found = false;
                for i in 1..self.alpha.len() {
                    let next = self.alpha[i];
                    if time > next[0] {
                        continue;
                    }
                    let prev = self.alpha[i - 1];
                    let u = ((time - prev[0]) / (next[0] - prev[0]).max(1e-12)) as f32;
                    let a = prev[1] as f32;
                    let b = next[1] as f32;
                    out[3] = a + (b - a) * u;
                    found = true;
                    break;
                }
                if !found {
                    out[3] = self.alpha[self.alpha.len() - 1][1] as f32;
                }
            }
        }
        out
    }
}

#[derive(Debug)]
struct Emitter {
    material: StandardFireworkMaterial,
    births: Vec<f64>,
    life: Curve,
    size: Curve,
    speed: Curve,
    rotation: Curve,
    angular_velocity: Curve,
    size_curve: Curve,
    velocity_limit: Curve,
    limit_velocity: bool,
    color_hi: Gradient,
    color_lo: Gradient,
    color_random: bool,
    radius: f64,
    radius_thickness: f64,
    exposure: f32,
}

struct CachedParticle {
    emitter_idx: usize,
    birth: f64,
    rand_p: f64,
    life: f64,
    diam: f64,
    cos_a: f64,
    sin_a: f64,
    rot: f64,
    r0: f64,
    speed: f64,
    spin: f64,
    /// `velocity_limit` 发射器的 120Hz 预积分位移表（O(1) 线性插值替代每帧重算 Hermite）
    cum_dist: Vec<f64>,
}

struct CachedBurst {
    seed: u32,
    particles: Vec<CachedParticle>,
}

thread_local! {
    static BURST_CACHE: RefCell<Option<CachedBurst>> = const { RefCell::new(None) };
}

fn emitters() -> &'static [Emitter] {
    static CACHE: OnceLock<Vec<Emitter>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let raw: Vec<RawEmitter> =
            serde_json::from_str(EMITTERS_JSON).expect("parse standard firework emitters.json");
        raw.into_iter()
            .map(|r| {
                let material = match r.material.as_str() {
                    "rainbow" => StandardFireworkMaterial::Rainbow,
                    "ring" => StandardFireworkMaterial::Ring,
                    "rays" => StandardFireworkMaterial::Rays,
                    _ => StandardFireworkMaterial::Star,
                };
                let limit_velocity = r.velocity_limit.is_some();
                let mut births = Vec::new();
                for b in &r.bursts {
                    for _ in 0..(b[1] as usize) {
                        births.push(b[0] + r.delay);
                    }
                }
                let rate_cnt = (r.rate * r.duration).round().max(0.0) as usize;
                for c in 0..rate_cnt {
                    births.push(c as f64 / r.rate + r.delay);
                }
                Emitter {
                    material,
                    births,
                    life: Curve::from_opt(r.life),
                    size: Curve::from_opt(r.size),
                    speed: Curve::from_opt(r.speed),
                    rotation: Curve::from_opt(r.rotation),
                    angular_velocity: Curve::from_opt(r.angular_velocity),
                    size_curve: Curve::from_opt(r.size_curve),
                    velocity_limit: Curve::from_opt(r.velocity_limit),
                    limit_velocity,
                    color_hi: Gradient::from_raw(r.color_hi),
                    color_lo: Gradient::from_raw(r.color_lo),
                    color_random: r.color_random,
                    radius: r.radius,
                    radius_thickness: r.radius_thickness,
                    exposure: r.exposure,
                }
            })
            .collect()
    })
}

fn build_burst_particles(seed: u32, all_emitters: &[Emitter]) -> Vec<CachedParticle> {
    let mut rng = Mt19937::new(seed);
    let total: usize = all_emitters.iter().map(|e| e.births.len()).sum();
    let mut particles = Vec::with_capacity(total);
    for (emitter_idx, emitter) in all_emitters.iter().enumerate() {
        for &birth in &emitter.births {
            let rand_p = rng.next_f64();
            let life = emitter.life.sample(0.0, rand_p);
            let diam = emitter.size.sample(0.0, rng.next_f64()) * 100.0;
            let angle = rng.next_f64() * TAU;
            let rot = emitter.rotation.sample(0.0, rng.next_f64());
            let r0 = emitter.radius * (1.0 - emitter.radius_thickness * rng.next_f64()) * 100.0;
            let speed = emitter.speed.sample(0.0, rand_p) * 100.0;
            let spin = emitter.angular_velocity.sample(0.0, rng.next_f64());

            let cum_dist = if emitter.limit_velocity && life > 1e-6 {
                let max_steps = ((life * VELOCITY_SAMPLE_RATE).ceil().max(0.0) as usize + 1).min(600);
                let mut table = Vec::with_capacity(max_steps + 1);
                let mut d = r0;
                table.push(d);
                for s in 0..max_steps {
                    let st = (s as f64 + 0.5) / VELOCITY_SAMPLE_RATE;
                    let lim = emitter.velocity_limit.sample(st / life, rand_p) * 100.0;
                    d += speed.min(lim.max(0.0)) / VELOCITY_SAMPLE_RATE;
                    table.push(d);
                }
                table
            } else {
                Vec::new()
            };

            particles.push(CachedParticle {
                emitter_idx,
                birth,
                rand_p,
                life,
                diam,
                cos_a: angle.cos(),
                sin_a: angle.sin(),
                rot,
                r0,
                speed,
                spin,
                cum_dist,
            });
        }
    }
    particles
}

/// 标准 MT19937（与 C++ `std::mt19937` 100% 比特一致）。
struct Mt19937 {
    mt: [u32; 624],
    idx: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut mt = [0u32; 624];
        mt[0] = seed;
        for i in 1..624 {
            mt[i] = 1812433253u32
                .wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        Self { mt, idx: 624 }
    }

    fn twist(&mut self) {
        const N: usize = 624;
        const M: usize = 397;
        const MATRIX_A: u32 = 0x9908_b0df;
        const UPPER_MASK: u32 = 0x8000_0000;
        const LOWER_MASK: u32 = 0x7fff_ffff;
        for i in 0..N {
            let y = (self.mt[i] & UPPER_MASK) | (self.mt[(i + 1) % N] & LOWER_MASK);
            self.mt[i] = self.mt[(i + M) % N] ^ (y >> 1) ^ if (y & 1) != 0 { MATRIX_A } else { 0 };
        }
        self.idx = 0;
    }

    fn next_u32(&mut self) -> u32 {
        if self.idx >= 624 {
            self.twist();
        }
        let mut y = self.mt[self.idx];
        self.idx += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    fn next_f64(&mut self) -> f64 {
        self.next_u32() as f64 / 4294967296.0
    }
}

/// 评估最新触发的官机标准烟花。
pub fn evaluate_standard_firework(
    notes: &[Note],
    time_sec: f64,
    firework_brightness: f32,
    alpha_layout: bool,
) -> Option<StandardFireworkState> {
    let mut latest: Option<(&Note, f64)> = None;
    for note in notes {
        if !note.is_hanabi || note.is_fake || note.is_mine {
            continue;
        }
        let trig_sec = match note.kind {
            NoteKind::Touch => note.time_sec,
            NoteKind::TouchHold => note.time_sec + note.hold_sec.max(0.0),
            NoteKind::Tap | NoteKind::Hold | NoteKind::Slide => note.time_sec,
            NoteKind::NoiseZone => continue,
        };
        let elapsed = time_sec - trig_sec;
        if !(0.0..=STANDARD_FW_DURATION_SEC).contains(&elapsed) {
            continue;
        }
        if latest.is_none_or(|(_, prev)| trig_sec >= prev) {
            latest = Some((note, trig_sec));
        }
    }
    let (note, trig_sec) = latest?;
    let (cx, cy) = match note.kind {
        NoteKind::Touch | NoteKind::TouchHold => {
            let pad = note.touch_pad?;
            let (lx, ly) = touch_pad_logical_point_for_mode(pad.ring, pad.index, alpha_layout);
            (lx - LOGICAL_CANVAS_CENTER, ly - LOGICAL_CANVAS_CENTER)
        }
        _ => {
            let (ux, uy) = lane_unit_vector(note.lane);
            (ux * LOGICAL_DISTANCE_EDGE, uy * LOGICAL_DISTANCE_EDGE)
        }
    };

    let elapsed = (time_sec - trig_sec).clamp(0.0, STANDARD_FW_DURATION_SEC);
    let seed_bits = trig_sec.to_bits()
        ^ ((cx + LOGICAL_CANVAS_CENTER) as f64).to_bits().rotate_left(17)
        ^ ((cy + LOGICAL_CANVAS_CENTER) as f64).to_bits().rotate_left(37);
    let seed = (seed_bits ^ (seed_bits >> 32)) as u32;

    let all_emitters = emitters();
    let mut sprites = Vec::with_capacity(64);
    let mut burst_radius_logical = 0.0_f32;
    let clip_r = LOGICAL_CANVAS_CENTER; // 270.0
    let scale = (clip_r * 2.0) / 1000.0; // 0.54

    BURST_CACHE.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.as_ref().is_none_or(|b| b.seed != seed) {
            *guard = Some(CachedBurst {
                seed,
                particles: build_burst_particles(seed, all_emitters),
            });
        }
        let burst = guard.as_ref().unwrap();
        for p in &burst.particles {
            let emitter = &all_emitters[p.emitter_idx];
            let age = elapsed - p.birth;
            if age < 0.0 || age >= p.life || p.life <= 1e-6 {
                continue;
            }
            let t01 = (age / p.life).clamp(0.0, 1.0);
            let size_mul = emitter.size_curve.sample(t01, p.rand_p);
            let mut color = emitter.color_hi.sample(t01);
            if emitter.color_random {
                let lo = emitter.color_lo.sample(t01);
                for c in 0..4 {
                    color[c] = lo[c] + (color[c] - lo[c]) * p.rand_p as f32;
                }
            }
            if size_mul <= 0.0 || color[3] <= 0.0 {
                continue;
            }

            let dist = if p.cum_dist.len() < 2 {
                p.r0 + p.speed * age
            } else {
                let f = age * VELOCITY_SAMPLE_RATE;
                let idx = (f.floor() as usize).min(p.cum_dist.len() - 2);
                let frac = f - idx as f64;
                p.cum_dist[idx] + (p.cum_dist[idx + 1] - p.cum_dist[idx]) * frac
            };

            let final_diam = (p.diam * size_mul) as f32;
            if emitter.material == StandardFireworkMaterial::Rainbow && burst_radius_logical <= 0.0
            {
                burst_radius_logical = (final_diam * scale * 0.5).min(clip_r);
            }

            sprites.push(StandardFireworkSprite {
                material: emitter.material,
                offset_x: (p.cos_a * dist) as f32 * scale,
                offset_y: (-p.sin_a * dist) as f32 * scale,
                diameter: final_diam * scale,
                rotation_rad: (p.rot + p.spin * age) as f32,
                exposure: emitter.exposure,
                color,
            });
        }
    });

    if sprites.is_empty() {
        return None;
    }

    // 烟花亮度增益映射：1.0 -> 0.85, 0.5 -> 0.50, 1.2 -> 1.00
    let b = firework_brightness.clamp(0.5, 1.2);
    let gain = if b <= 1.0 {
        0.50 + (b - 0.50) * 0.70
    } else {
        0.85 + (b - 1.0) * 0.75
    };

    Some(StandardFireworkState {
        center_x: cx,
        center_y: cy,
        clip_radius: clip_r,
        burst_fade_start: burst_radius_logical * 0.80,
        burst_fade_end: burst_radius_logical,
        anim_time: (time_sec % 1000.0) as f32,
        brightness: gain,
        sprites,
    })
}
