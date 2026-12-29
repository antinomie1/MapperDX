//! Alpha 全屏滤镜时间轴与显示状态求值器。

use mapperdx_simai::{AlphaEvent, AlphaKind};

use crate::config::CenterDisplayMode;

/// 单帧全屏滤镜参数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlphaFilterFrame {
    pub second: f64,
    pub zoom: f32,
    pub rotation: f32,
    pub movement: [f32; 2],
    pub mirrored: bool,
    pub mirror_angle: f32,
    pub blur: f32,
    pub neon: f32,
    pub trail: f32,
    pub seed_trail: bool,
    pub bloom: f32,
    pub brightness: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub rainbow: f32,
    pub glitch: f32,
    pub tv_noise: f32,
    pub shake: [f32; 2],
    pub lens_distort: f32,
    pub ripple: f32,
    pub ripple_phase: f32,
    pub radial_blur: f32,
    pub split: f32,
    pub pixelate: f32,
    pub kaleidoscope: f32,
    pub kaleidoscope_angle: f32,
    pub shatter: f32,
    pub shatter_phase: f32,
    pub invert: f32,
    pub posterize: f32,
    pub vignette: f32,
    pub gradient: bool,
    pub hue: f32,
    pub flash: f32,
    pub tint_color: u32,
    pub tint_amount: f32,
    pub composite: bool,
}

impl Default for AlphaFilterFrame {
    fn default() -> Self {
        Self {
            second: 0.0,
            zoom: 1.0,
            rotation: 0.0,
            movement: [0.0, 0.0],
            mirrored: false,
            mirror_angle: 0.0,
            blur: 0.0,
            neon: 0.0,
            trail: 0.0,
            seed_trail: false,
            bloom: 0.0,
            brightness: 0.0,
            saturation: 0.0,
            contrast: 0.0,
            rainbow: 0.0,
            glitch: 0.0,
            tv_noise: 0.0,
            shake: [0.0, 0.0],
            lens_distort: 0.0,
            ripple: 0.0,
            ripple_phase: 0.0,
            radial_blur: 0.0,
            split: 0.0,
            pixelate: 0.0,
            kaleidoscope: 0.0,
            kaleidoscope_angle: 0.0,
            shatter: 0.0,
            shatter_phase: 0.0,
            invert: 0.0,
            posterize: 0.0,
            vignette: 0.0,
            gradient: true,
            hue: 0.0,
            flash: 0.0,
            tint_color: 0,
            tint_amount: 0.0,
            composite: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum Channel {
    Gaussian = 0,
    Neon = 1,
    Trail = 2,
    Flash = 3,
    Brightness = 4,
    Saturation = 5,
    Contrast = 6,
    Rainbow = 7,
    Vignette = 8,
    Zoom = 9,
    Glitch = 10,
    TvNoise = 11,
    Hue = 12,
    Tint = 13,
    Flip = 14,
    Move = 15,
    Rotate = 16,
    Shake = 17,
    Shatter = 18,
    RadialBlur = 19,
    Ripple = 20,
    Pixelate = 21,
    LensDistort = 22,
    Split = 23,
    Kaleidoscope = 24,
    Bloom = 25,
    Invert = 26,
    Posterize = 27,
    KaleidoscopeVisibility = 28,
}

const CHANNEL_COUNT: usize = 29;

const CHANNEL_NAMES: [&str; 28] = [
    "GAUSSIAN",
    "NEON",
    "TRAIL",
    "FLASH",
    "BRIGHTNESS",
    "SATURATION",
    "CONTRAST",
    "RAINBOW",
    "VIGNETTE",
    "ZOOM",
    "GLITCH",
    "TVNOISE",
    "HUE",
    "TINT",
    "FLIP",
    "MOVE",
    "ROTATE",
    "SHAKE",
    "SHATTER",
    "RADIALBLUR",
    "RIPPLE",
    "PIXELATE",
    "LENSDISTORT",
    "SPLIT",
    "KALEIDOSCOPE",
    "BLOOM",
    "INVERT",
    "POSTERIZE",
];

#[inline]
fn unit(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn parse_seconds(text: &str, bpm: f64) -> f64 {
    let t = text.trim();
    if let Some((div_s, beats_s)) = t.split_once(':') {
        let div = div_s.trim().parse::<f64>().unwrap_or(0.0);
        let beats = beats_s.trim().parse::<f64>().unwrap_or(0.0);
        if div > 0.0 && bpm > 0.0 {
            return 240.0 / bpm * beats / div;
        }
        return 0.0;
    }
    t.parse::<f64>().unwrap_or(0.0)
}

#[derive(Debug, Clone, Copy)]
struct Source {
    start: f64,
    color: u32,
    gradient: bool,
    angle: f32,
    frequency: f32,
    directional: bool,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            start: 0.0,
            color: 0,
            gradient: true,
            angle: 0.0,
            frequency: 18.0,
            directional: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Val {
    amount: f32,
    dx: f32,
    dy: f32,
}

#[derive(Debug, Clone, Copy)]
struct Change {
    source: Source,
    target: Val,
    time: f64,
    duration: f64,
    attack: f64,
    hold: f64,
    release: f64,
    stateful: bool,
    enabled: bool,
}

impl Default for Change {
    fn default() -> Self {
        Self {
            source: Source::default(),
            target: Val::default(),
            time: 0.0,
            duration: 0.0,
            attack: 0.0,
            hold: 0.0,
            release: 0.0,
            stateful: false,
            enabled: false,
        }
    }
}

fn change_for(event: &AlphaEvent, channel: Channel) -> Change {
    let args = &event.arguments;
    let mut change = Change {
        time: event.second,
        source: Source {
            start: event.second,
            ..Default::default()
        },
        ..Default::default()
    };
    let arg = |i: usize| args.get(i).map(|s| s.as_str()).unwrap_or("");
    let duration_at = |i: usize| parse_seconds(arg(i), event.bpm);

    let first = arg(0);
    let instant = first.eq_ignore_ascii_case("instant");
    change.enabled = first.eq_ignore_ascii_case("true");
    change.stateful = change.enabled || first.eq_ignore_ascii_case("false");

    let mut end = args.len();
    if channel == Channel::Vignette && end >= 3 {
        let last = arg(end - 1);
        if last.is_empty()
            || last.eq_ignore_ascii_case("true")
            || last.eq_ignore_ascii_case("false")
        {
            change.source.gradient = !last.eq_ignore_ascii_case("false");
            end -= 1;
        }
    }

    if change.stateful && !change.enabled {
        change.duration = if end > 1 { duration_at(1) } else { 0.0 };
        return change;
    }

    if instant {
        end = end.saturating_sub(1);
        let d = duration_at(end);
        change.hold = d;
        change.duration = d;
    } else if !change.stateful {
        change.attack = duration_at(0);
        change.hold = duration_at(1);
        change.release = duration_at(2);
        change.duration = change.attack + change.hold + change.release;
    }

    let envelope = !instant && !change.stateful;
    let mut index = if envelope { 3 } else { 1 };
    match channel {
        Channel::Move => {
            change.target.amount = 1.0;
            change.target.dx = arg(index).parse::<f32>().unwrap_or(0.0);
            change.target.dy = arg(index + 1).parse::<f32>().unwrap_or(0.0);
            index += 2;
        }
        Channel::Flip => {
            change.target.amount = 1.0;
            change.source.angle = arg(index).parse::<f32>().unwrap_or(0.0);
            index += 1;
        }
        Channel::Tint => {
            let color_idx = if envelope { 4 } else { 1 };
            let amt_idx = if envelope { 3 } else { 2 };
            change.source.color = u32::from_str_radix(arg(color_idx).trim(), 16).unwrap_or(0);
            change.target.amount = arg(amt_idx).parse::<f32>().unwrap_or(0.0);
            index += 2;
        }
        _ => {
            change.target.amount = arg(index).parse::<f32>().unwrap_or(0.0);
            index += 1;
            if channel == Channel::Zoom {
                change.target.amount -= 1.0;
            }
            if event.name == "FADE" {
                change.target.amount = -change.target.amount.abs();
            }
            if channel == Channel::Shake {
                let freq = arg(index).parse::<f32>().unwrap_or(0.0);
                index += 1;
                if freq > 0.0 {
                    change.source.frequency = freq;
                }
                if index < end && !arg(index).is_empty() {
                    change.source.directional = true;
                    change.source.angle = arg(index).parse::<f32>().unwrap_or(0.0).to_radians();
                }
                index += 1;
            }
        }
    }
    if change.stateful && end > index {
        change.duration = duration_at(index);
    }
    change
}

#[derive(Debug, Clone, Copy)]
struct Segment {
    change: Change,
    from: Val,
    last_end: f64,
}

impl Segment {
    fn at(&self, second: f64) -> Val {
        let elapsed = second - self.change.time;
        if self.change.stateful {
            let weight = if self.change.duration > 0.0 {
                unit((elapsed / self.change.duration) as f32)
            } else {
                1.0
            };
            return Val {
                amount: self.from.amount + (self.change.target.amount - self.from.amount) * weight,
                dx: self.from.dx + (self.change.target.dx - self.from.dx) * weight,
                dy: self.from.dy + (self.change.target.dy - self.from.dy) * weight,
            };
        }
        if elapsed < 0.0 || elapsed > self.change.duration {
            return Val::default();
        }
        let weight = if elapsed < self.change.attack {
            (elapsed / self.change.attack) as f32
        } else if elapsed > self.change.attack + self.change.hold {
            if self.change.release > 0.0 {
                1.0 - ((elapsed - self.change.attack - self.change.hold) / self.change.release)
                    as f32
            } else {
                0.0
            }
        } else {
            1.0
        };
        Val {
            amount: self.change.target.amount * weight,
            dx: self.change.target.dx * weight,
            dy: self.change.target.dy * weight,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Sample {
    value: Val,
    source: Source,
}

#[derive(Debug, Clone, Default)]
struct Track {
    states: Vec<Segment>,
    pulses: Vec<Segment>,
}

impl Track {
    fn append(&mut self, mut change: Change) {
        if change.stateful {
            let mut from = Val::default();
            if let Some(prev) = self.states.last() {
                from = prev.at(change.time);
                if !change.enabled {
                    change.source = prev.change.source;
                }
            }
            self.states.push(Segment {
                change,
                from,
                last_end: 0.0,
            });
        } else {
            let end = change.time + change.duration;
            let last_end = self
                .pulses
                .last()
                .map_or(end, |p| p.last_end.max(end));
            self.pulses.push(Segment {
                change,
                from: Val::default(),
                last_end,
            });
        }
    }

    fn sample(&self, second: f64) -> Sample {
        let mut out = Sample::default();
        let last_p = self.pulses.partition_point(|s| s.change.time <= second);
        let first_p = self.pulses[..last_p].partition_point(|s| s.last_end < second);
        for seg in &self.pulses[first_p..last_p] {
            let val = seg.at(second);
            if val.amount.abs() > out.value.amount.abs() {
                out = Sample {
                    value: val,
                    source: seg.change.source,
                };
            }
        }
        let next_s = self.states.partition_point(|s| s.change.time <= second);
        if next_s > 0 {
            let state = &self.states[next_s - 1];
            let val = state.at(second);
            if val.amount.abs() > out.value.amount.abs() {
                out = Sample {
                    value: val,
                    source: state.change.source,
                };
            }
            out.value.dx = val.dx;
            out.value.dy = val.dy;
        }
        out
    }

    fn upcoming(&self, second: f64) -> bool {
        for list in [&self.states, &self.pulses] {
            let idx = list.partition_point(|s| s.change.time < second);
            if idx < list.len() && list[idx].change.time - second <= 0.5 {
                return true;
            }
        }
        false
    }
}

/// 无状态 Perlin 抖动噪声（支持任意跳帧）。
fn shake_noise(mut x: f32, mut y: f32) -> f32 {
    const P: [u8; 256] = [
        151, 160, 137, 91, 90, 15, 131, 13, 201, 95, 96, 53, 194, 233, 7, 225, 140, 36, 103, 30,
        69, 142, 8, 99, 37, 240, 21, 10, 23, 190, 6, 148, 247, 120, 234, 75, 0, 26, 197, 62, 94,
        252, 219, 203, 117, 35, 11, 32, 57, 177, 33, 88, 237, 149, 56, 87, 174, 20, 125, 136, 171,
        168, 68, 175, 74, 165, 71, 134, 139, 48, 27, 166, 77, 146, 158, 231, 83, 111, 229, 122, 60,
        211, 133, 230, 220, 105, 92, 41, 55, 46, 245, 40, 244, 102, 143, 54, 65, 25, 63, 161, 1,
        216, 80, 73, 209, 76, 132, 187, 208, 89, 18, 169, 200, 196, 135, 130, 116, 188, 159, 86,
        164, 100, 109, 198, 173, 186, 3, 64, 52, 217, 226, 250, 124, 123, 5, 202, 38, 147, 118,
        126, 255, 82, 85, 212, 207, 206, 59, 227, 47, 16, 58, 17, 182, 189, 28, 42, 223, 183, 170,
        213, 119, 248, 152, 2, 44, 154, 163, 70, 221, 153, 101, 155, 167, 43, 172, 9, 129, 22, 39,
        253, 19, 98, 108, 110, 79, 113, 224, 232, 178, 185, 112, 104, 218, 246, 97, 228, 251, 34,
        242, 193, 238, 210, 144, 12, 191, 179, 162, 241, 81, 51, 145, 235, 249, 14, 239, 107, 49,
        192, 214, 31, 181, 199, 106, 157, 184, 84, 204, 176, 115, 121, 50, 45, 127, 4, 150, 254,
        138, 236, 205, 93, 222, 114, 67, 29, 24, 72, 243, 141, 128, 195, 78, 66, 215, 61, 156, 180,
    ];
    x = x.abs() % 256.0;
    y = y.abs() % 256.0;
    if !x.is_finite() || !y.is_finite() {
        return 0.5;
    }
    let ix = x as usize;
    let iy = y as usize;
    x -= ix as f32;
    y -= iy as f32;
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let grad = |dx: usize, dy: usize| -> f32 {
        let h = P[P[(P[(ix + dx) & 255] as usize + iy + dy) & 255] as usize] & 15;
        let fx = x - dx as f32;
        let fy = y - dy as f32;
        let u = if h < 8 { fx } else { fy };
        let v = if h < 4 {
            fy
        } else if h == 12 || h == 14 {
            fx
        } else {
            0.0
        };
        (if (h & 1) != 0 { -u } else { u }) + (if (h & 2) != 0 { -v } else { v })
    };
    let fx = fade(x);
    let fy = fade(y);
    let a = grad(0, 0) + (grad(1, 0) - grad(0, 0)) * fx;
    let b = grad(0, 1) + (grad(1, 1) - grad(0, 1)) * fx;
    ((a + (b - a) * fy) + 0.69) / 1.483
}

/// 预编译后的不可变 Alpha 滤镜时间轴。
#[derive(Debug, Clone)]
pub struct AlphaFilterTimeline {
    tracks: Option<Box<[Track; CHANNEL_COUNT]>>,
}

impl AlphaFilterTimeline {
    pub fn compile(events: &[AlphaEvent]) -> Self {
        let mut tracks: Option<Box<[Track; CHANNEL_COUNT]>> = None;
        for ev in events {
            if ev.kind != AlphaKind::Filter || ev.arguments.is_empty() {
                continue;
            }
            let lookup_name = if ev.name == "FADE" {
                "FLASH"
            } else {
                ev.name.as_str()
            };
            let Some(ch_idx) = CHANNEL_NAMES.iter().position(|&k| k == lookup_name) else {
                continue;
            };
            let ch: Channel = unsafe { std::mem::transmute::<usize, Channel>(ch_idx) };
            let list = tracks.get_or_insert_with(|| Box::new(std::array::from_fn(|_| Track::default())));
            let mut change = change_for(ev, ch);
            list[ch_idx].append(change);
            if ch == Channel::Kaleidoscope {
                change.target.amount = if !change.stateful || change.enabled {
                    1.0
                } else {
                    0.0
                };
                list[Channel::KaleidoscopeVisibility as usize].append(change);
            }
        }
        Self { tracks }
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_none()
    }

    pub fn frame_at(&self, second: f64) -> AlphaFilterFrame {
        let mut frame = AlphaFilterFrame {
            second,
            ..Default::default()
        };
        let Some(tracks) = self.tracks.as_deref() else {
            return frame;
        };
        let get = |c: Channel| tracks[c as usize].sample(second);
        let amount = |c: Channel| get(c).value.amount;

        frame.zoom = (1.0 + amount(Channel::Zoom)).clamp(0.1, 8.0);
        let mv = get(Channel::Move).value;
        frame.movement = [mv.dx, mv.dy];
        frame.rotation = amount(Channel::Rotate);
        let flip = get(Channel::Flip);
        frame.mirrored = flip.value.amount > 0.0001;
        frame.mirror_angle = flip.source.angle;
        frame.blur = amount(Channel::Gaussian);
        frame.neon = amount(Channel::Neon);
        frame.trail = unit(amount(Channel::Trail));
        frame.seed_trail = tracks[Channel::Trail as usize].upcoming(second);
        frame.bloom = amount(Channel::Bloom).clamp(0.0, 4.0);
        frame.brightness = amount(Channel::Brightness);
        frame.saturation = unit(amount(Channel::Saturation));
        frame.contrast = amount(Channel::Contrast);
        frame.rainbow = unit(amount(Channel::Rainbow));
        frame.glitch = unit(amount(Channel::Glitch));
        frame.tv_noise = unit(amount(Channel::TvNoise));

        let shake = get(Channel::Shake);
        if shake.value.amount.abs() > 0.0001 {
            let phase = second as f32 * shake.source.frequency;
            let disp = (shake_noise(phase, 0.37) - 0.5) * shake.value.amount * 0.1;
            if shake.source.directional {
                frame.shake = [
                    shake.source.angle.cos() * disp,
                    shake.source.angle.sin() * disp,
                ];
            } else {
                frame.shake = [
                    disp,
                    (shake_noise(0.71, phase) - 0.5) * shake.value.amount * 0.1,
                ];
            }
        }

        frame.lens_distort = amount(Channel::LensDistort).clamp(-1.0, 1.0);
        let ripple = get(Channel::Ripple);
        frame.ripple = unit(ripple.value.amount);
        frame.ripple_phase = (second - ripple.source.start) as f32;
        frame.radial_blur = unit(amount(Channel::RadialBlur));
        frame.split = unit(amount(Channel::Split));
        frame.pixelate = unit(amount(Channel::Pixelate));
        frame.kaleidoscope = unit(amount(Channel::KaleidoscopeVisibility));
        frame.kaleidoscope_angle = amount(Channel::Kaleidoscope).to_radians();
        let shatter = get(Channel::Shatter);
        frame.shatter = unit(shatter.value.amount);
        frame.shatter_phase = (second - shatter.source.start) as f32;
        frame.invert = unit(amount(Channel::Invert));
        frame.posterize = unit(amount(Channel::Posterize));
        let vignette = get(Channel::Vignette);
        frame.vignette = unit(vignette.value.amount);
        frame.gradient = vignette.source.gradient;
        frame.hue = amount(Channel::Hue).to_radians();
        frame.flash = amount(Channel::Flash).clamp(-1.0, 1.0);
        let tint = get(Channel::Tint);
        frame.tint_amount = unit(tint.value.amount);
        frame.tint_color = tint.source.color;

        frame.composite = frame.seed_trail
            || (frame.zoom - 1.0).abs() > 1e-6
            || frame.blur > 0.001
            || frame.neon > 0.001
            || frame.trail > 0.001
            || frame.bloom > 0.0001
            || frame.brightness > 0.001
            || frame.saturation > 0.001
            || frame.contrast > 0.001
            || frame.rainbow > 0.001
            || frame.glitch > 0.001
            || frame.tv_noise > 0.001
            || frame.shake[0].abs() > 1e-6
            || frame.shake[1].abs() > 1e-6
            || frame.lens_distort.abs() > 0.0001
            || frame.ripple > 0.0001
            || frame.radial_blur > 0.0001
            || frame.split > 0.0001
            || frame.pixelate > 0.0001
            || frame.kaleidoscope > 0.0001
            || frame.shatter > 0.0001
            || frame.invert > 0.0001
            || frame.posterize > 0.0001
            || frame.vignette > 0.001
            || frame.hue.abs() > 0.0001
            || frame.flash.abs() > 0.001
            || frame.tint_amount > 0.001;
        frame
    }
}

/// 单帧活跃 Alpha 字幕条目（已处理 `index` 覆写、过渡淡入与打字机字符截取）。
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveCaption {
    pub index: i32,
    pub text: String,
    pub font: String,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub centered: bool,
    pub rgb: u32,
    pub opacity: f32,
}

/// 评估当前时刻全部可见的 Alpha `<TEXT*(...)>` 字幕。
pub fn evaluate_alpha_captions(events: &[AlphaEvent], now: f64) -> Vec<ActiveCaption> {
    let mut by_index: std::collections::BTreeMap<i32, &AlphaEvent> =
        std::collections::BTreeMap::new();
    for ev in events {
        if ev.second > now {
            break;
        }
        if ev.kind == AlphaKind::Text {
            by_index.insert(ev.subtitle.index, ev);
        }
    }
    let mut out = Vec::with_capacity(by_index.len());
    for (_, ev) in by_index {
        let sub = &ev.subtitle;
        let elapsed = now - ev.second;
        if sub.text.is_empty() || (sub.duration >= 0.0 && elapsed > sub.duration) {
            continue;
        }
        let t = if sub.transition <= 0.0 {
            1.0
        } else {
            (elapsed / sub.transition).clamp(0.0, 1.0)
        };
        let (text, opacity) = if sub.typewriter {
            if t >= 1.0 {
                (sub.text.clone(), 1.0_f32)
            } else if t <= 0.0 {
                (String::new(), 1.0_f32)
            } else {
                let chars: Vec<char> = sub.text.chars().collect();
                let count = ((t * chars.len() as f64).ceil() as usize).clamp(1, chars.len());
                (chars[..count].iter().collect(), 1.0_f32)
            }
        } else {
            (sub.text.clone(), t as f32)
        };
        if text.is_empty() || opacity <= 0.001 {
            continue;
        }
        out.push(ActiveCaption {
            index: sub.index,
            text,
            font: sub.font.clone(),
            x: sub.x as f32,
            y: sub.y as f32,
            size: if sub.size > 0.0 {
                (sub.size as f32).clamp(1.0, 2048.0)
            } else {
                32.0
            },
            centered: sub.centered,
            rgb: sub.rgb,
            opacity,
        });
    }
    out
}

/// 单帧 Alpha 显示状态（`INNERBRIGHTNESS`/`OUTERBRIGHTNESS`/`JLINE`/`JUDGELINE`/`JUDGELINEEXPAND`/`SHOW*`/`COMBODISPLAY`）。
#[derive(Debug, Clone, Copy)]
pub struct AlphaDisplayState {
    pub bg_brightness_outer: f32,
    pub bg_brightness_inner: f32,
    pub line_override: bool,
    pub line_style: i32,
    pub line_opacity: f32,
    pub area_opacity: f32,
    pub line_color: [f32; 4],
    pub expanded: bool,
    pub expand_degrees: f32,
    pub show_judge_text_opacity: f32,
    pub show_judge_info_opacity: f32,
    pub show_combo_info_opacity: f32,
    pub center_mode: CenterDisplayMode,
    pub center_opacity: f32,
}

#[derive(Debug, Clone, Copy)]
struct DisplayTrack {
    initial: f64,
    from: f64,
    target: f64,
    start: f64,
    duration: f64,
}

impl DisplayTrack {
    fn new(value: f64) -> Self {
        Self {
            initial: value,
            from: value,
            target: value,
            start: 0.0,
            duration: 0.0,
        }
    }

    fn at(&self, time: f64) -> f64 {
        let t = if self.duration <= 0.0 {
            1.0
        } else {
            ((time - self.start) / self.duration).clamp(0.0, 1.0)
        };
        self.from + (self.target - self.from) * t
    }

    fn set(&mut self, event: &AlphaEvent, value: f64) {
        self.from = self.at(event.second);
        self.target = if event.reset { self.initial } else { value };
        self.start = event.second;
        self.duration = event.curve.duration;
    }
}

/// 评估当前帧 Alpha 显示状态覆盖（背景亮度、判定线、判定文字、字幕等）：
/// 注意 `INNERBRIGHTNESS*(v)` / `OUTERBRIGHTNESS*(v)` 的参数是“压暗度”，
/// 所以实际亮度为 `1.0 - v`（`Default` 恢复配置默认值）！
pub fn evaluate_alpha_display(
    events: &[AlphaEvent],
    now: f64,
    default_inner: f32,
    default_outer: f32,
    default_center: CenterDisplayMode,
    default_show_judge: bool,
) -> AlphaDisplayState {
    let mut out = AlphaDisplayState {
        bg_brightness_outer: default_outer,
        bg_brightness_inner: default_inner,
        line_override: false,
        line_style: -1,
        line_opacity: 1.0,
        area_opacity: 0.0,
        line_color: [1.0, 1.0, 1.0, 1.0],
        expanded: false,
        expand_degrees: 0.0,
        show_judge_text_opacity: if default_show_judge { 1.0 } else { 0.0 },
        show_judge_info_opacity: 0.0,
        show_combo_info_opacity: 0.0,
        center_mode: default_center,
        center_opacity: if default_center == CenterDisplayMode::Off {
            0.0
        } else {
            1.0
        },
    };

    let mut outer = DisplayTrack::new(default_outer as f64);
    let mut inner = DisplayTrack::new(default_inner as f64);
    let mut line = DisplayTrack::new(1.0);
    let mut area = DisplayTrack::new(0.0);
    let mut red = DisplayTrack::new(1.0);
    let mut green = DisplayTrack::new(1.0);
    let mut blue = DisplayTrack::new(1.0);
    let mut alpha = DisplayTrack::new(1.0);
    let mut judge_vis = DisplayTrack::new(if default_show_judge { 1.0 } else { 0.0 });
    let mut judge_info_vis = DisplayTrack::new(0.0);
    let mut combo_info_vis = DisplayTrack::new(0.0);
    let mut center_vis = DisplayTrack::new(if default_center == CenterDisplayMode::Off {
        0.0
    } else {
        1.0
    });
    let mut active_center = default_center;

    for ev in events {
        if ev.second > now {
            break;
        }
        let val = ev.curve.to.x;
        match ev.kind {
            AlphaKind::Outer => outer.set(ev, 1.0 - val),
            AlphaKind::Inner => inner.set(ev, 1.0 - val),
            AlphaKind::JudgeLine => {
                out.line_override = true;
                if ev.reset {
                    out.line_style = -1;
                } else if val != 0.0 {
                    out.line_style = if val == 2.0 || val == 3.0 {
                        val as i32
                    } else {
                        1
                    };
                }
                line.set(ev, if val == 0.0 { 0.0 } else { 1.0 });
                area.set(ev, if val == 2.0 { 1.0 } else { 0.0 });
            }
            AlphaKind::JLine => {
                out.line_override = true;
                let rgba = val as u32;
                red.set(ev, ((rgba >> 24) & 0xFF) as f64 / 255.0);
                green.set(ev, ((rgba >> 16) & 0xFF) as f64 / 255.0);
                blue.set(ev, ((rgba >> 8) & 0xFF) as f64 / 255.0);
                alpha.set(ev, (rgba & 0xFF) as f64 / 255.0);
            }
            AlphaKind::Expand => {
                out.line_override = true;
                out.expanded = val != 0.0;
                let frac = if ev.curve.duration <= 0.0 {
                    1.0
                } else {
                    ((now - ev.second) / ev.curve.duration).clamp(0.0, 1.0)
                };
                out.expand_degrees = (22.5 * val * frac) as f32;
            }
            AlphaKind::Toggle => match ev.name.as_str() {
                "SHOWJUDGETEXT" => judge_vis.set(ev, val),
                "SHOWJUDGEINFO" => judge_info_vis.set(ev, val),
                "SHOWCOMBOINFO" => combo_info_vis.set(ev, val),
                _ => {}
            },
            AlphaKind::Combo => {
                let next_mode = if ev.reset {
                    default_center
                } else {
                    match ev
                        .arguments
                        .first()
                        .map(|s| s.to_ascii_uppercase())
                        .as_deref()
                    {
                        Some("NONE" | "OFF") => CenterDisplayMode::Off,
                        Some("COMBO") => CenterDisplayMode::Combo,
                        Some("DXSCORE" | "DXMAX") => CenterDisplayMode::DxScore,
                        Some(_) => CenterDisplayMode::Achievement,
                        None => default_center,
                    }
                };
                let visible = next_mode != CenterDisplayMode::Off;
                center_vis.set(ev, if visible { 1.0 } else { 0.0 });
                if visible {
                    active_center = next_mode;
                }
            }
            _ => {}
        }
    }

    out.bg_brightness_outer = outer.at(now).clamp(0.0, 1.0) as f32;
    out.bg_brightness_inner = inner.at(now).clamp(0.0, 1.0) as f32;
    out.line_opacity = line.at(now).clamp(0.0, 1.0) as f32;
    out.area_opacity = if out.line_style == 2 {
        (area.at(now) as f32).clamp(0.0, 1.0).min(out.line_opacity)
    } else {
        0.0
    };
    out.line_color = [
        red.at(now).clamp(0.0, 1.0) as f32,
        green.at(now).clamp(0.0, 1.0) as f32,
        blue.at(now).clamp(0.0, 1.0) as f32,
        alpha.at(now).clamp(0.0, 1.0) as f32,
    ];
    out.show_judge_text_opacity = judge_vis.at(now).clamp(0.0, 1.0) as f32;
    out.show_judge_info_opacity = judge_info_vis.at(now).clamp(0.0, 1.0) as f32;
    out.show_combo_info_opacity = combo_info_vis.at(now).clamp(0.0, 1.0) as f32;
    out.center_mode = active_center;
    out.center_opacity = center_vis.at(now).clamp(0.0, 1.0) as f32;
    out
}
