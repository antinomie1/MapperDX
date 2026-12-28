// MapperDX 精确线性光全屏合成 + MajdataViewAlpha 后处理着色器（彻底杜绝双重 Gamma 发灰）

struct PostUniforms {
    // [brightness, saturation, contrast, hue_rad]
    color0: vec4<f32>,
    // [flash, vignette, invert, posterize]
    fx0: vec4<f32>,
    // [pixelate, radial_blur, ripple, lens_distort]
    fx1: vec4<f32>,
    // [split, kaleidoscope_rad, glitch, tv_noise]
    fx2: vec4<f32>,
    // [bloom, time_sec, bg_dim, has_bg]
    fx3: vec4<f32>,
    // [tint_r, tint_g, tint_b, tint_strength]
    tint: vec4<f32>,
    // [aspect_viewport, aspect_bg, kaleidoscope_active, need_srgb_encode]
    extra: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> p: PostUniforms;

@group(0) @binding(1)
var scene_tex: texture_2d<f32>;

@group(0) @binding(2)
var bg_tex: texture_2d<f32>;

@group(0) @binding(3)
var linear_samp: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>( 3.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let xy = pos[vid];
    var out: VsOut;
    out.clip_pos = vec4<f32>(xy, 0.0, 1.0);
    out.uv = vec2<f32>(xy.x * 0.5 + 0.5, 0.5 - xy.y * 0.5);
    return out;
}

fn hash21(co: vec2<f32>) -> f32 {
    return fract(sin(dot(co, vec2<f32>(12.9898, 78.233))) * 43758.5453);
}

fn linear_to_srgb_channel(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    if (x <= 0.0031308) {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn linear_to_srgb(rgb: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        linear_to_srgb_channel(rgb.r),
        linear_to_srgb_channel(rgb.g),
        linear_to_srgb_channel(rgb.b),
    );
}

fn rotate_hue(col: vec3<f32>, angle: f32) -> vec3<f32> {
    let k = vec3<f32>(0.57735, 0.57735, 0.57735);
    let c = cos(angle);
    return col * c + cross(k, col) * sin(angle) + k * dot(k, col) * (1.0 - c);
}

fn sample_composite(uv_in: vec2<f32>) -> vec3<f32> {
    let uv = clamp(uv_in, vec2<f32>(0.0), vec2<f32>(1.0));
    // scene_tex 是预乘线性光结果（Rgba16Float），硬件/shader 均不产生双重 Gamma 失真
    let fg = textureSampleLevel(scene_tex, linear_samp, uv, 0.0);

    // 深邃官机纯黑背景（线性光 0.0012 ≈ sRGB #06070B）
    var bg_col = vec3<f32>(0.0012, 0.0015, 0.0026);
    if (p.fx3.w > 0.5) {
        let vp_asp = max(p.extra.x, 0.01);
        let bg_asp = max(p.extra.y, 0.01);
        var buv = uv - vec2<f32>(0.5, 0.5);
        if (vp_asp > bg_asp) {
            buv.y = buv.y * (bg_asp / vp_asp);
        } else {
            buv.x = buv.x * (vp_asp / bg_asp);
        }
        buv = clamp(buv + vec2<f32>(0.5, 0.5), vec2<f32>(0.0), vec2<f32>(1.0));
        let raw_bg = textureSampleLevel(bg_tex, linear_samp, buv, 0.0).rgb;
        let keep = clamp(1.0 - p.fx3.z * 0.82, 0.08, 0.78);
        bg_col = raw_bg * keep;
    }

    // 精确预乘 Over 合成：fg.rgb 已含普通预乘色彩 + 真加法发光，bg 按 (1 - fg.a) 透出！
    return fg.rgb + bg_col * clamp(1.0 - fg.a, 0.0, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var uv = in.uv;
    let t = p.fx3.y;

    if (p.extra.z > 0.5) {
        let centered = uv - vec2<f32>(0.5, 0.5);
        let r = length(centered);
        var a = atan2(centered.y, centered.x) + p.fx2.y;
        let seg = 3.14159265 / 4.0;
        a = abs(((a % seg) + seg) % seg - seg * 0.5);
        uv = vec2<f32>(0.5, 0.5) + vec2<f32>(cos(a), sin(a)) * r;
    }
    if (p.fx2.x > 0.01) {
        let n = max(1.0, round(1.0 + p.fx2.x * 3.0));
        uv = fract(uv * n);
    }
    if (abs(p.fx1.w) > 0.005) {
        let c = uv - vec2<f32>(0.5, 0.5);
        uv = vec2<f32>(0.5, 0.5) + c * (1.0 + p.fx1.w * 0.9 * dot(c, c));
    }
    if (p.fx1.z > 0.005) {
        let c = uv - vec2<f32>(0.5, 0.5);
        let wave = sin(length(c) * 34.0 - t * 10.0) * 0.018 * p.fx1.z;
        uv = uv + normalize(c + vec2<f32>(0.0001, 0.0)) * wave;
    }
    if (p.fx1.x > 0.005) {
        let cells = mix(240.0, 28.0, clamp(p.fx1.x, 0.0, 1.0));
        uv = floor(uv * cells) / cells;
    }

    var col: vec3<f32>;
    if (p.fx2.z > 0.005) {
        let row = floor(uv.y * 28.0);
        let jitter = (hash21(vec2<f32>(row, floor(t * 24.0))) - 0.5) * 0.06 * p.fx2.z;
        let shift = 0.012 * p.fx2.z;
        let guv = vec2<f32>(uv.x + jitter, uv.y);
        col = vec3<f32>(
            sample_composite(guv + vec2<f32>(shift, 0.0)).r,
            sample_composite(guv).g,
            sample_composite(guv - vec2<f32>(shift, 0.0)).b,
        );
    } else {
        col = sample_composite(uv);
    }

    if (p.fx1.y > 0.005) {
        let dir = (vec2<f32>(0.5, 0.5) - uv) * 0.06 * p.fx1.y;
        col = (col
            + sample_composite(uv + dir * 0.33)
            + sample_composite(uv + dir * 0.66)
            + sample_composite(uv + dir)) * 0.25;
    }

    if (p.fx3.x > 0.01) {
        let o = 0.008;
        let blur = (
            sample_composite(uv + vec2<f32>(o, 0.0)) +
            sample_composite(uv - vec2<f32>(o, 0.0)) +
            sample_composite(uv + vec2<f32>(0.0, o)) +
            sample_composite(uv - vec2<f32>(0.0, o))
        ) * 0.25;
        let bright = max(blur - vec3<f32>(0.30), vec3<f32>(0.0));
        col = col + bright * (p.fx3.x * 0.85);
    }

    // 色彩调节（默认 1.0/1.0/1.0/0.0 时完全无损直通）
    col = col * p.color0.x;
    if (abs(p.color0.z - 1.0) > 0.005) {
        col = (col - vec3<f32>(0.5)) * p.color0.z + vec3<f32>(0.5);
    }
    if (abs(p.color0.y - 1.0) > 0.005) {
        let luma = dot(col, vec3<f32>(0.2126, 0.7152, 0.0722));
        col = mix(vec3<f32>(luma), col, p.color0.y);
    }
    if (abs(p.color0.w) > 0.005) {
        col = rotate_hue(col, p.color0.w);
    }
    if (p.tint.w > 0.005) {
        col = mix(col, col * p.tint.rgb + p.tint.rgb * 0.14, p.tint.w);
    }
    if (p.fx0.w > 0.005) {
        let levels = max(2.0, mix(16.0, 3.0, p.fx0.w));
        col = floor(col * levels) / levels;
    }
    if (p.fx0.z > 0.005) {
        col = mix(col, vec3<f32>(1.0) - col, p.fx0.z);
    }
    if (p.fx2.w > 0.005) {
        let n = (hash21(uv * vec2<f32>(512.0, 512.0) + vec2<f32>(t * 97.0, t * 53.0)) - 0.5) * 0.45 * p.fx2.w;
        col = col + vec3<f32>(n);
    }
    if (p.fx0.y > 0.005) {
        let d = length(in.uv - vec2<f32>(0.5, 0.5)) * 1.414;
        col = col * (1.0 - smoothstep(0.30, 1.05, d) * p.fx0.y);
    }
    if (p.fx0.x > 0.005) {
        col = mix(col, vec3<f32>(1.0), p.fx0.x);
    } else if (p.fx0.x < -0.005) {
        col = col * (1.0 + p.fx0.x);
    }

    var out_col = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
    if (p.extra.w > 0.5) {
        out_col = linear_to_srgb(out_col);
    }
    return vec4<f32>(out_col, 1.0);
}
