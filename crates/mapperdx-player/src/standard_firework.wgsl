// 官机标准烟花 GPU 着色器：
// - `vs_particle` + `fs_rainbow`（彩虹射线与网点粒子）
// - `vs_particle` + `fs_sprite`（Star / Rays / Ring 贴图粒子）
// - `vs_composite` + `fs_composite`（圆形裁切 + SDR 限幅 + 亮度合成）

struct StdFwUniforms {
    // [viewport_w, viewport_h, layout_square_scale, anim_time]
    vp: vec4<f32>,
    // [center_x, center_y, clip_radius, brightness] (540 logical space)
    center_clip: vec4<f32>,
    // [burst_fade_start, burst_fade_end, material_kind, 0]
    fade_mat: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: StdFwUniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var col_tex: texture_2d<f32>;
@group(0) @binding(3) var fw_sampler: sampler;

struct ParticleIn {
    // [cx, cy, diameter, rot_rad] (540 logical units)
    @location(0) geom: vec4<f32>,
    // [r, g, b, a]
    @location(1) tint: vec4<f32>,
    // [exposure, material_kind, 0, 0]
    @location(2) extra: vec4<f32>,
};

struct ParticleOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) logical_pos: vec2<f32>,
    @location(3) exposure: f32,
    @location(4) mat_kind: f32,
};

@vertex
fn vs_particle(@builtin(vertex_index) vid: u32, inst: ParticleIn) -> ParticleOut {
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let uv = uvs[vid];
    let local = (uv - vec2<f32>(0.5)) * inst.geom.z;
    let c = cos(inst.geom.w);
    let s = sin(inst.geom.w);
    let rot = vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
    let world = inst.geom.xy + rot;

    let vp = max(u.vp.xy, vec2<f32>(1.0));
    let play_side = min(vp.x, vp.y) * u.vp.z;
    let ndc = vec2<f32>(
        (world.x / 270.0) * (play_side / vp.x),
        -(world.y / 270.0) * (play_side / vp.y),
    );

    var out: ParticleOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = uv;
    out.tint = inst.tint;
    out.logical_pos = world;
    out.exposure = inst.extra.x;
    out.mat_kind = inst.extra.y;
    return out;
}

// 彩虹射线与半调网点片段着色器
@fragment
fn fs_rainbow(in: ParticleOut) -> @location(0) vec4<f32> {
    let v1 = vec2<f32>(in.uv.x, 1.0 - in.uv.y);
    let d_uv = length(v1 - vec2<f32>(0.5));
    let burst_d = distance(in.logical_pos, u.center_clip.xy);
    if (d_uv > 0.5 || (u.fade_mat.y > 0.0 && burst_d >= u.fade_mat.y)) {
        discard;
    }

    let cb0_4 = vec4<f32>(9.0, 5.0, 3.0, 0.0);
    let cb0_5 = vec4<f32>(0.5, 0.5, 0.5, 1.0);
    let cb0_6 = vec4<f32>(0.92941183, 0.22745100, 0.61176473, 1.0);
    let cb0_7 = vec4<f32>(0.0, 0.62745100, 0.91372561, 1.0);
    let cb0_8 = vec4<f32>(0.72156858, 0.82352948, 0.0, 1.0);
    let cb0_9 = vec4<f32>(1.0, 0.84705889, 0.0, 1.0);
    let cb0_10 = vec4<f32>(1.0, 0.35294119, 0.07058824, 1.0);
    let cb0_11 = vec4<f32>(0.20000000, 0.40000001, 0.66000003, 0.0);

    let anim_t = u.vp.w;

    // patternRect: width = clipRadius * 4.0 (2:1 aspect), height = clipRadius * 2.0, centered at (0,0)
    let clip_r = max(u.center_clip.z, 1.0);
    let pat_u = (in.logical_pos.x + clip_r * 2.0) / (clip_r * 4.0);
    let pat_v = 1.0 - (in.logical_pos.y + clip_r) / (clip_r * 2.0);
    let v4 = vec4<f32>(pat_u, pat_v, 0.0, 1.0);
    let v5 = in.tint;

    var r0 = vec4<f32>(0.0);
    var r1 = vec4<f32>(0.0);
    var r2 = vec4<f32>(0.0);
    var r3 = vec4<f32>(0.0);

    r0.x = v1.y * 2.0 - 1.0;
    r0.y = v1.x * 2.0 - 1.0;
    let max_abs = max(abs(r0.y), abs(r0.x));
    r0.z = 1.0 / max(max_abs, 1e-12);
    r0.w = min(abs(r0.y), abs(r0.x));
    r0.z = r0.z * r0.w;
    r0.w = r0.z * r0.z;
    r1.x = r0.w * 0.0208351 - 0.085133;
    r1.x = r0.w * r1.x + 0.180141;
    r1.x = r0.w * r1.x - 0.3302995;
    r0.w = r0.w * r1.x + 0.999866;
    r1.x = r0.w * r0.z;
    r1.x = r1.x * -2.0 + 1.5707964;
    r1.y = 1.0 - step(abs(r0.x), abs(r0.y));
    r1.x = r1.y * r1.x;
    r0.z = r0.z * r0.w + r1.x;
    r0.w = 1.0 - step(-r0.y, r0.y);
    r0.w = r0.w * -3.1415927;
    r0.z = r0.w + r0.z;
    r0.w = min(r0.y, r0.x);
    r0.x = max(r0.y, r0.x);
    r0.x = step(-r0.x, r0.x);
    r0.y = 1.0 - step(-r0.w, r0.w);
    r0.x = r0.x * r0.y;
    r0.x = mix(r0.z, -r0.z, step(0.5, abs(r0.x)));
    r0.x = r0.x + 3.1415927;
    r0.x = r0.x * cb0_4.z;
    r0.y = r0.x * 0.15915494;
    r0.z = r0.x * 0.79577470;
    r0.x = r0.x * 0.79577470 + 0.03;
    r0 = vec4<f32>(fract(r0.x), fract(r0.y), fract(r0.z), r0.w);

    r0.w = floor(cb0_4.x * anim_t);
    r1.x = 1.0 / floor(cb0_4.y);
    r0.y = r0.w * r1.x + r0.y;
    r0.x = step(r0.x, 0.56);
    r0.z = step(r0.z, 0.50);
    r0.y = fract(r0.y);

    r1.y = step(r1.x * 5.0, r0.y);
    r1.z = step(r1.x * 4.0, r0.y);
    r1.w = step(r1.x * 3.0, r0.y);
    var col = mix(cb0_6.xyz, cb0_5.xyz, step(0.5, abs(r1.y)));
    col = mix(cb0_7.xyz, col, step(0.5, abs(r1.z)));
    col = mix(cb0_8.xyz, col, step(0.5, abs(r1.w)));
    r0.w = r1.x + r1.x;
    let s1 = step(r1.x, r0.y);
    let s2 = step(r0.w, r0.y);
    col = mix(cb0_9.xyz, col, step(0.5, abs(s2)));
    col = mix(cb0_10.xyz, col, step(0.5, abs(s1)));

    let denom = v4.w + 1e-11;
    let py = (v4.x / denom) * 2.0 - 1.0;
    let pw = (v4.y / denom) * 2.0 - 1.0;
    let cell = fract(vec2<f32>(py, pw) * 64.0) - vec2<f32>(0.5);
    var pat = 1.0 - length(cell);
    pat = pat * pat;

    let inv_a = 1.0 - v5.w;
    let wave_off = inv_a * 2.0;
    let rad_fade_in = clamp(inv_a / cb0_11.x, 0.0, 1.0);
    let phase = fract(d_uv * 4.0 - wave_off);

    let e0 = phase * phase * 1.125 + 0.1;
    let e1 = (phase - 0.8) * -25.0 + 1.0;
    let e2 = (phase - 0.82) * -2.7777777 + 0.5;
    let m0 = step(phase, 0.8);
    let m1 = step(phase, 0.82);
    let m2 = step(phase, 1.0);
    var env = mix(e1, e0, m0);
    env = mix(e2, env, m1) * m2;

    let dot_val = 1.0 - clamp((pat * env - 0.1) * 24.0 + 0.1, 0.0, 1.0);
    let dot_mask = mix(dot_val, 1.0, step(0.5, abs(r0.x)));

    let band_mul = abs(d_uv - 0.25) * 3.0 + 0.25;
    let shaded = col + dot_mask * (col * band_mul - col);
    let rgb = shaded + r0.z * (vec3<f32>(band_mul) - shaded);
    let sector_alpha = mix(1.0, 0.5, step(0.5, abs(r0.z)));

    let a0 = clamp((d_uv - rad_fade_in) * -3.0 - 0.5, 0.0, 1.0);
    let a1 = clamp((clamp(v5.w / cb0_11.y, 0.0, 1.0) + d_uv) * 2.0 - 1.0, 0.0, 1.0);
    let burst_edge = select(
        0.0,
        1.0 - smoothstep(u.fade_mat.x, u.fade_mat.y, burst_d),
        u.fade_mat.y > 0.0,
    );
    let out_a = a0 * a1 * sector_alpha * burst_edge * 0.75;
    if (out_a <= 0.001) {
        discard;
    }
    return vec4<f32>(rgb * out_a, out_a);
}

// 粒子精灵片段着色器（Ring / Star / Rays）
@fragment
fn fs_sprite(in: ParticleOut) -> @location(0) vec4<f32> {
    let tex = textureSample(src_tex, fw_sampler, in.uv);
    let alpha = tex.a * in.tint.a;
    if (alpha <= 0.001) {
        discard;
    }
    var rgb = tex.rgb / max(tex.a, 0.00001);
    if (in.mat_kind > 2.5 && in.mat_kind < 3.5) {
        let second = textureSample(col_tex, fw_sampler, in.uv);
        rgb *= second.rgb / max(second.a, 0.00001);
    }
    rgb *= exp2(in.exposure) * in.tint.rgb;
    let coverage = clamp(max(rgb.r, max(rgb.g, rgb.b)) * alpha, 0.0, 1.0);
    return vec4<f32>(rgb * alpha, coverage);
}

// 离屏花火层合成至 Layer 4 盘面圆内
struct CompOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_composite(@builtin(vertex_index) vid: u32) -> CompOut {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let p = pts[vid];
    var out: CompOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_composite(in: CompOut) -> @location(0) vec4<f32> {
    let color = textureSample(src_tex, fw_sampler, in.uv);
    let vp = max(u.vp.xy, vec2<f32>(1.0));
    let play_side = min(vp.x, vp.y) * u.vp.z;
    let px = (in.uv - vec2<f32>(0.5)) * vp;
    let radius = length(px);
    let clip_px = play_side * 0.5;
    let pw = max(fwidth(radius), 0.5);
    let coverage = 1.0 - smoothstep(clip_px - pw, clip_px, radius);
    if (coverage <= 0.0005 || color.a <= 0.0005) {
        discard;
    }
    let clamped_rgb = min(color.rgb, vec3<f32>(color.a)) * u.center_clip.w;
    return vec4<f32>(clamped_rgb, color.a) * coverage;
}
