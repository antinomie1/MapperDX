// Alpha 29 种全屏后处理滤镜着色器。
// - 效果空间 `uv` 为 Y-up（左下 0,0 -> 右上 1,1），`texel(p) = vec2(p.x, 1.0 - p.y)` 还原 WGPU 顶左纹理坐标
// - 完整支持：Zoom, LensDistort, Ripple, Kaleidoscope, Shatter(RGBA16F glassMap + reflection + flash),
//   Split, Pixelate, Gaussian(5-tap cross), Trail(3 history frames), RadialBlur(12-tap), Bloom(8×2 rings),
//   Neon(3-tap edge glow), Rainbow, Saturation(grayscale mix), Brightness, Contrast, TVNoise(120-row flicker + 760-rad scanline),
//   Glitch, Posterize, Invert, Vignette(gradient/hard), Hue, Flash/Fade, Tint
// - 最后在输出表面为 sRGB 格式时执行单次精确 srgb_to_linear 转换

struct PostUniforms {
    // [1/w, 1/h, song_time, zoom]
    frame: vec4<f32>,
    // [Gaussian, neon, trail, bloom]
    glow: vec4<f32>,
    // [brightness, saturation, contrast, rainbow]
    grade: vec4<f32>,
    // [glitch, tv_noise, shake_x, shake_y]
    interference: vec4<f32>,
    // [lens_distort, ripple, ripple_phase, radial_blur]
    lens: vec4<f32>,
    // [split, pixelate, kaleidoscope, kaleidoscope_angle]
    mosaic: vec4<f32>,
    // [shatter, shatter_phase, invert, posterize]
    glass: vec4<f32>,
    // [vignette, gradient, hue_rad, signed_flash]
    finish: vec4<f32>,
    // [tint_r, tint_g, tint_b, tint_amount]
    tint: vec4<f32>,
    // [is_srgb_target, composite_active, 0.0, 0.0]
    output_cfg: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: PostUniforms;
@group(0) @binding(1) var source_tex: texture_2d<f32>;
@group(0) @binding(2) var history1_tex: texture_2d<f32>;
@group(0) @binding(3) var history2_tex: texture_2d<f32>;
@group(0) @binding(4) var history3_tex: texture_2d<f32>;
@group(0) @binding(5) var glass_tex: texture_2d<f32>;
@group(0) @binding(6) var linear_sampler: sampler;
@group(0) @binding(7) var nearest_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    // Y-up 滤镜空间 UV（左下 0,0 -> 右上 1,1）
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let p = pts[vid];
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    // NDC (-1,-1) = bottom-left -> uv (0,0); NDC (1,1) = top-right -> uv (1,1)
    out.uv = p * 0.5 + vec2<f32>(0.5);
    return out;
}

const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

fn sat(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

fn texel(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x, 1.0 - p.y);
}

fn read_source(p: vec2<f32>) -> vec3<f32> {
    let t = texel(p);
    let z = max(u.frame.w, 0.1);
    let zoomed = (t - vec2<f32>(0.5)) / z + vec2<f32>(0.5);
    return textureSampleLevel(source_tex, linear_sampler, zoomed, 0.0).rgb;
}

fn chroma(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
}

fn srgb_to_linear_ch(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        srgb_to_linear_ch(clamp(c.r, 0.0, 1.0)),
        srgb_to_linear_ch(clamp(c.g, 0.0, 1.0)),
        srgb_to_linear_ch(clamp(c.b, 0.0, 1.0)),
    );
}

struct DistortOut {
    st: vec2<f32>,
    visibility: f32,
    light: f32,
    optics: vec4<f32>,
};

fn distort(st_in: vec2<f32>) -> DistortOut {
    let aspect = u.frame.y / max(u.frame.x, 1e-6);
    var p = (st_in - vec2<f32>(0.5)) * vec2<f32>(aspect, 1.0);
    var visibility = 1.0;
    var light = 0.0;
    var optics = vec4<f32>(0.0);

    if (abs(u.lens.x) > 0.0001) {
        p = p / max(0.35, 1.0 + u.lens.x * 0.9 * dot(p, p));
    }
    if (u.lens.y > 0.0001) {
        let radius = length(p);
        let extent = length(vec2<f32>(aspect, 1.0)) * 0.5;
        let front = mix(-0.10, extent + 0.10, fract(u.lens.z * 0.72));
        let band = (radius - front) / 0.105;
        let envelope = sat(1.0 - abs(band));
        let disp = sin(band * 6.2831853) * envelope * envelope;
        p += (p / max(0.0001, radius)) * disp * u.lens.y * smoothstep(0.0, 0.13, radius) * 0.017;
    }
    if (u.mosaic.z > 0.0001) {
        let sector = 1.047197551;
        let angle = atan2(p.y, p.x) - u.mosaic.w;
        let folded = abs(fract((angle + sector * 0.5) / sector) - 0.5) * sector;
        let dir = vec2<f32>(cos(folded + u.mosaic.w), sin(folded + u.mosaic.w));
        p = mix(p, dir * length(p), u.mosaic.z);
    }
    if (u.glass.x > 0.0001) {
        let surface = p / vec2<f32>(aspect, 1.0) + vec2<f32>(0.5);
        let pane = textureSampleLevel(glass_tex, nearest_sampler, texel(surface), 0.0);
        if (pane.a > 0.0) {
            let bend = pane.xy - surface;
            optics = vec4<f32>(
                clamp(vec2<f32>(1.0) - pane.xy + bend * 6.0, vec2<f32>(0.0), vec2<f32>(1.0)),
                pane.b,
                length(bend),
            );
            p = (pane.xy - vec2<f32>(0.5)) * vec2<f32>(aspect, 1.0);
            light = pow(pane.b, 3.0) * 0.6;
        }
        visibility = pane.a;
        light += exp2(-length(p) * 31.0 - max(0.0, u.glass.y) * 57.0) * u.glass.x * 0.16;
    }
    var st = p / vec2<f32>(aspect, 1.0) + vec2<f32>(0.5);
    if (u.mosaic.x > 0.0001) {
        let band = floor(st.y * 8.0);
        // GLSL mod(band, 2.0) 对负数与正数均返回 [0, 2)
        let parity = band - 2.0 * floor(band * 0.5);
        st.x += (parity * 2.0 - 1.0) * u.mosaic.x * 0.065;
    }
    if (u.mosaic.y > 0.0001) {
        let block = u.frame.xy * (1.0 + u.mosaic.y * u.mosaic.y * 19.0);
        st = (floor(st / block) + vec2<f32>(0.5)) * block;
    }

    var out: DistortOut;
    out.st = st;
    out.visibility = visibility;
    out.light = light;
    out.optics = optics;
    return out;
}

fn mix_trail(st: vec2<f32>, center: vec3<f32>, color_in: vec3<f32>) -> vec3<f32> {
    let t = texel(st);
    let first = textureSampleLevel(history1_tex, linear_sampler, t, 0.0).rgb;
    let second = textureSampleLevel(history2_tex, linear_sampler, t, 0.0).rgb;
    let third = textureSampleLevel(history3_tex, linear_sampler, t, 0.0).rgb;
    let current_light = dot(center, LUMA);
    let mask = sat(length(center - first) * 2.2 - 0.1)
        * sat((dot(first, LUMA) - 0.18) * 2.4 + chroma(first) * 1.5);
    let mask2 = sat((dot(second, LUMA) - current_light) * 7.0 + length(center - second) * 1.5 - 0.14);
    let mask3 = sat((dot(third, LUMA) - current_light) * 6.0 + length(center - third) * 1.3 - 0.16);
    var color = mix(color_in, first, mask * u.glow.z * 0.98);
    color = mix(color, second, mask2 * u.glow.z * 0.78);
    return mix(color, third, mask3 * u.glow.z * 0.55);
}

fn extra_samples(st: vec2<f32>, color_in: vec3<f32>, optics: vec4<f32>) -> vec3<f32> {
    var color = color_in;
    if (u.lens.w > 0.0001) {
        var radial = vec3<f32>(0.0);
        for (var i = 0; i < 12; i = i + 1) {
            radial += read_source(vec2<f32>(0.5) + (st - vec2<f32>(0.5)) * (1.0 - u.lens.w * 0.2 * f32(i) / 11.0));
        }
        color = mix(color, radial / 12.0, u.lens.w);
    }
    if (u.glow.w > 0.0001) {
        var halo = vec3<f32>(0.0);
        for (var i = 0; i < 8; i = i + 1) {
            let angle = f32(i) * 0.785398163;
            let offset = vec2<f32>(cos(angle), sin(angle)) * u.frame.xy;
            halo += max(vec3<f32>(0.0), read_source(st + offset * 4.0) - vec3<f32>(0.55));
            halo += max(vec3<f32>(0.0), read_source(st + offset * 10.0) - vec3<f32>(0.55));
        }
        color += (halo / 16.0) * u.glow.w * 1.4;
    }
    if (optics.z > 0.0001) {
        let offset = (optics.xy - vec2<f32>(0.5)) * min(0.012, optics.w * 0.18);
        let reflection = read_source(optics.xy) * 0.72 + read_source(optics.xy + offset) * 0.28;
        color = mix(color, reflection, optics.z);
    }
    return color;
}

fn edge_mask(side: vec3<f32>, center: vec3<f32>, lum: f32) -> f32 {
    return sat(length(side - center) * 3.5)
        * sat((lum - dot(center, LUMA)) * 5.0)
        * sat((lum - 0.2) * 3.0 + chroma(side));
}

fn neon_fx(st: vec2<f32>, center: vec3<f32>, color: vec3<f32>) -> vec3<f32> {
    let delta = u.frame.xy * (6.0 + min(u.glow.y, 3.0) * 10.0);
    let left = read_source(st - delta);
    let right = read_source(st + delta);
    let down = read_source(st + delta * vec2<f32>(0.25, -0.75));
    let lum = vec3<f32>(dot(left, LUMA), dot(down, LUMA), dot(right, LUMA));
    let mask = vec3<f32>(
        edge_mask(left, center, lum.x),
        edge_mask(down, center, lum.y),
        edge_mask(right, center, lum.z),
    );
    let amount = sat(u.glow.y);
    return max(
        color * (1.0 - max(max(mask.x, mask.y), mask.z) * amount * 0.25),
        lum * mask * amount * 1.25,
    );
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // 无任何 Alpha 屏幕滤镜时走零开销直通路径
    if (u.output_cfg.y < 0.5) {
        var col = textureSampleLevel(source_tex, linear_sampler, texel(in.uv), 0.0).rgb;
        if (u.output_cfg.x > 0.5) {
            col = srgb_to_linear(col);
        }
        return vec4<f32>(col, 1.0);
    }

    var st = in.uv - u.interference.zw;
    var flicker = 0.0;
    if (u.interference.y > 0.0001) {
        let row = floor(fract(st.y + u.frame.z * 0.32) * 120.0);
        let hash = fract(sin(dot(vec2<f32>(row, floor(u.frame.z * 24.0)), vec2<f32>(12.9898, 78.233))) * 43758.5453);
        flicker = (hash - 0.5) * step(0.72, hash);
        st.x += flicker * u.interference.y * 0.045;
    }
    if (u.interference.x > 0.0001) {
        let band = step(0.72, fract(floor(st.y * 42.0) * 0.173 + u.frame.z * 5.0));
        st.x += (sin(st.y * 91.0 + u.frame.z * 37.0) * 0.012 + sin(u.frame.z * 71.0) * 0.006)
            * band * u.interference.x;
    }

    let d = distort(st);
    st = d.st;
    let inside = step(0.0, st.x) * step(st.x, 1.0) * step(0.0, st.y) * step(st.y, 1.0);
    st = clamp(st, vec2<f32>(0.0), vec2<f32>(1.0));

    let center = read_source(st);
    var color = center;

    if (u.glow.x > 0.0001) {
        let delta = u.frame.xy * min(u.glow.x, 8.0);
        let neighbours = read_source(st + vec2<f32>(delta.x, 0.0))
            + read_source(st - vec2<f32>(delta.x, 0.0))
            + read_source(st + vec2<f32>(0.0, delta.y))
            + read_source(st - vec2<f32>(0.0, delta.y));
        color = mix(center, center * 0.227027 + neighbours * 0.1945946, sat(u.glow.x));
    }
    if (u.glow.z > 0.001) {
        color = mix_trail(st, center, color);
    }
    color = extra_samples(st, color, d.optics);
    if (u.glow.y > 0.0001) {
        color = neon_fx(st, center, color);
    }
    if (u.grade.w > 0.0001) {
        let hue = fract(atan2(st.y - 0.5, st.x - 0.5) / 6.2831853 + 0.5 + u.frame.z * 0.18);
        var palette = clamp(
            abs(fract(vec3<f32>(hue) + vec3<f32>(0.0, 0.6667, 0.3333)) * 6.0 - vec3<f32>(3.0)) - vec3<f32>(1.0),
            vec3<f32>(0.0),
            vec3<f32>(1.0),
        );
        palette = palette * palette * (vec3<f32>(3.0) - 2.0 * palette);
        color = mix(color, color * (palette * 1.35 + vec3<f32>(0.25)), u.grade.w);
    }
    // 注意：grade.y 为向灰度混合的去饱和度权重
    color = mix(color, vec3<f32>(dot(color, vec3<f32>(0.2125, 0.7154, 0.0721))), u.grade.y);
    color *= 1.0 + max(0.0, u.grade.x);
    color = mix(color, (color - vec3<f32>(0.5)) * (1.0 + max(0.0, u.grade.z)) + vec3<f32>(0.5), sat(u.grade.z));

    if (u.interference.y > 0.0001) {
        let moving_y = fract(in.uv.y + u.frame.z * 0.32);
        let line = pow(sat(0.5 + 0.5 * sin(moving_y * 760.0)), 12.0);
        color += vec3<f32>(flicker * u.interference.y * 0.22);
        color *= 1.0 - line * u.interference.y * 0.38;
    }
    if (u.glass.w > 0.0001) {
        let levels = max(2.0, floor(mix(64.0, 3.0, u.glass.w)));
        color = floor(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)) * levels + vec3<f32>(0.5)) / levels;
    }
    if (u.glass.z > 0.0001) {
        color = mix(color, vec3<f32>(1.0) - color, u.glass.z);
    }
    color = color * d.visibility + d.light * vec3<f32>(0.80, 0.91, 1.0);

    if (u.finish.x > 0.0001) {
        let dist = length((in.uv - vec2<f32>(0.5)) * vec2<f32>(u.frame.y / max(u.frame.x, 1e-6), 1.0));
        let radius = mix(0.72, 0.0, u.finish.x);
        var mask = 1.0;
        if (u.finish.y > 0.5) {
            mask = (1.0 - smoothstep(radius, radius + 0.18, dist)) * (1.0 - smoothstep(0.95, 1.0, u.finish.x));
        } else {
            mask = 1.0 - smoothstep(radius - 0.025, radius, dist);
        }
        color *= mask;
    }
    if (abs(u.finish.z) > 0.0001) {
        let axis = vec3<f32>(0.57735, 0.57735, 0.57735);
        color = color * cos(u.finish.z) + cross(axis, color) * sin(u.finish.z)
            + axis * dot(axis, color) * (1.0 - cos(u.finish.z));
    }
    color = mix(color, select(vec3<f32>(0.0), vec3<f32>(1.0), u.finish.w >= 0.0), abs(u.finish.w));
    color = mix(color, u.tint.rgb, u.tint.a);

    var final_col = clamp(color * inside, vec3<f32>(0.0), vec3<f32>(1.0));
    if (u.output_cfg.x > 0.5) {
        final_col = srgb_to_linear(final_col);
    }
    return vec4<f32>(final_col, 1.0);
}
