// MapperDX 解析 SDF 单次实例化 WGSL 着色器（全形态 maimaiDX 音符 + 抗锯齿渲染）。

struct Uniforms {
    // (playfield_scale_x, playfield_scale_y, zoom, rotate_rad)
    transform: vec4<f32>,
    // (offset_x, offset_y, flip_x, time_sec)
    view_extra: vec4<f32>,
    // (brightness, flash, vignette, invert)
    fx0: vec4<f32>,
    // (pixelate, glitch, shatter, posterize)
    fx1: vec4<f32>,
    // (tint_r, tint_g, tint_b, tint_strength)
    tint: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: Uniforms;

struct InstanceInput {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) params: vec4<f32>, // (rotation, param0, param1, kind_f32)
    @location(3) color: vec4<f32>,
    @location(4) accent: vec4<f32>,
    @location(5) flags: u32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) params: vec4<f32>,
    @location(3) color: vec4<f32>,
    @location(4) accent: vec4<f32>,
    @location(5) @interpolate(flat) flags: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: InstanceInput) -> VsOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let corner = quad[vid];
    let pad = 1.25;
    let half_ext = inst.size * pad;
    let c = cos(inst.params.x);
    let s = sin(inst.params.x);
    let rot_local = vec2<f32>(
        corner.x * half_ext.x * c - corner.y * half_ext.y * s,
        corner.x * half_ext.x * s + corner.y * half_ext.y * c,
    );
    var world = inst.pos + rot_local;

    // 应用 Alpha 镜头变换（Zoom / Rotate / Flip / Move / Shake）
    if (u.view_extra.z > 0.5) {
        world.x = -world.x;
    }
    let vr = u.transform.w;
    let vc = cos(vr);
    let vs = sin(vr);
    world = vec2<f32>(world.x * vc - world.y * vs, world.x * vs + world.y * vc);
    world = world * u.transform.z + u.view_extra.xy;

    // 归一化盘面（Y 向下）映射到 NDC（Y 向上）
    let ndc = vec2<f32>(world.x * u.transform.x, -world.y * u.transform.y);

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local = corner * pad;
    out.size = inst.size;
    out.params = inst.params;
    out.color = inst.color;
    out.accent = inst.accent;
    out.flags = inst.flags;
    return out;
}

fn sd_star5(p_in: vec2<f32>, r: f32, rf: f32) -> f32 {
    let k1 = vec2<f32>(0.809016994375, -0.587785252292);
    let k2 = vec2<f32>(-k1.x, k1.y);
    var p = vec2<f32>(abs(p_in.x), p_in.y);
    p -= 2.0 * max(dot(k1, p), 0.0) * k1;
    p -= 2.0 * max(dot(k2, p), 0.0) * k2;
    p.x = abs(p.x);
    p.y -= r;
    let ba = rf * vec2<f32>(-k1.y, k1.x) - vec2<f32>(0.0, 1.0);
    let h = clamp(dot(p, ba) / dot(ba, ba), 0.0, r);
    return length(p - ba * h) * sign(p.y * ba.x - p.x * ba.y);
}

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

fn sd_capsule(p: vec2<f32>, half_w: f32, half_h: f32) -> f32 {
    let q = vec2<f32>(p.x, p.y - clamp(p.y, -(half_h - half_w), half_h - half_w));
    return length(q) - half_w;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let kind = u32(in.params.w + 0.5);
    let p = in.local;
    let aa = max(fwidth(length(p)), 0.015);
    var out_col = vec4<f32>(0.0);

    if (kind == 0u) {
        // Ring / Tap 音符（外白边 + 彩色主体 + 中心圆点 + 可选 EX 光晕）
        let d = length(p);
        let inner = in.params.y;
        let outer_cov = 1.0 - smoothstep(1.0 - aa, 1.0 + aa, d);
        let hole_cov = smoothstep(inner - aa, inner + aa, d);
        let ring_cov = outer_cov * hole_cov;
        let rim = smoothstep(0.86, 0.94, d) * outer_cov;
        var col = mix(in.color.rgb, vec3<f32>(1.0), rim * 0.62);
        var alpha = in.color.a * ring_cov;

        // 中心定位圆点（bit0）
        if ((in.flags & 1u) != 0u) {
            let dot_cov = 1.0 - smoothstep(0.18 - aa, 0.18 + aa, d);
            col = mix(col, in.color.rgb, dot_cov);
            alpha = max(alpha, in.color.a * dot_cov);
        }
        // EX 光晕（bit1）
        if ((in.flags & 2u) != 0u) {
            let halo = exp(-abs(d - 1.02) * 8.0) * 0.85;
            col = mix(col, in.accent.rgb, halo * 0.7);
            alpha = max(alpha, in.color.a * halo);
        }
        out_col = vec4<f32>(col, alpha);
    } else if (kind == 1u) {
        // Hold 胶囊长条
        let aspect = in.size.y / max(in.size.x, 1e-4);
        let lp = vec2<f32>(p.x, p.y * aspect);
        let d = sd_capsule(lp, 1.0, max(aspect, 1.01));
        let outer_cov = 1.0 - smoothstep(-aa, aa, d);
        let inner_cov = 1.0 - smoothstep(-aa, aa, d + 0.36);
        let rim_cov = outer_cov * (1.0 - inner_cov * 0.55);
        var col = mix(in.color.rgb, vec3<f32>(1.0), (1.0 - inner_cov) * 0.45);
        if (in.params.y > 0.5) {
            col = mix(col, vec3<f32>(1.0, 0.98, 0.88), 0.25);
        }
        out_col = vec4<f32>(col, in.color.a * rim_cov);
    } else if (kind == 2u) {
        // 五角星（星星头与引导星）
        let d = sd_star5(vec2<f32>(p.x, -p.y), 0.95, 0.42);
        let outer_cov = 1.0 - smoothstep(-aa, aa, d);
        let inner_cov = 1.0 - smoothstep(-aa, aa, d + 0.24);
        let stroke = outer_cov * (1.0 - inner_cov * 0.72);
        var col = mix(in.color.rgb, vec3<f32>(1.0), (1.0 - inner_cov) * 0.5);
        if ((in.flags & 2u) != 0u) {
            let glow = exp(-max(d, 0.0) * 6.5) * 0.85;
            col = mix(col, in.accent.rgb, glow * 0.65);
            out_col = vec4<f32>(col, max(in.color.a * stroke, in.color.a * glow));
        } else {
            out_col = vec4<f32>(col, in.color.a * stroke);
        }
    } else if (kind == 3u) {
        // Slide 轨迹箭头 `>`
        let d1 = sd_segment(p, vec2<f32>(-0.45, -0.68), vec2<f32>(0.55, 0.0));
        let d2 = sd_segment(p, vec2<f32>(-0.45,  0.68), vec2<f32>(0.55, 0.0));
        let d = min(d1, d2) - 0.19;
        let cov = 1.0 - smoothstep(-aa, aa, d);
        let core = 1.0 - smoothstep(-aa, aa, d + 0.08);
        let col = mix(in.color.rgb, vec3<f32>(1.0), core * 0.35);
        out_col = vec4<f32>(col, in.color.a * cov);
    } else if (kind == 4u) {
        // Touch 四瓣聚合菱形花瓣
        let prog = in.params.y;
        let offset = mix(0.68, 0.14, prog);
        var d_min = 10.0;
        for (var i = 0; i < 4; i = i + 1) {
            let a = f32(i) * 1.5707963;
            let ca = cos(a);
            let sa = sin(a);
            let rp = vec2<f32>(p.x * ca - p.y * sa, p.x * sa + p.y * ca) - vec2<f32>(offset, 0.0);
            let tri = max(abs(rp.y) * 1.35 + rp.x * 0.85 - 0.24, -rp.x - 0.12);
            d_min = min(d_min, tri);
        }
        let cov = 1.0 - smoothstep(-aa, aa, d_min);
        let center_dot = 1.0 - smoothstep(0.14 - aa, 0.14 + aa, length(p));
        let col = mix(in.color.rgb, vec3<f32>(1.0), center_dot * 0.7);
        out_col = vec4<f32>(col, in.color.a * max(cov, center_dot * 0.85));
    } else if (kind == 5u) {
        // Arc 圆弧（Each 同步引导弧 / TouchHold 进度环）
        let d = length(p);
        let ring = (1.0 - smoothstep(1.0 - aa, 1.0 + aa, d)) * smoothstep(0.93 - aa, 0.93 + aa, d);
        var ang = atan2(p.y, p.x);
        let start_a = in.params.y;
        let sweep = in.params.z;
        let rel = fract((ang - start_a) / 6.2831853) * 6.2831853;
        let in_arc = step(rel, sweep);
        out_col = vec4<f32>(in.color.rgb, in.color.a * ring * in_arc);
    } else if (kind == 6u) {
        // Burst 命中/烟花扩散光环
        let d = length(p);
        let ring = exp(-abs(d - 0.82) * 10.0);
        let ang = atan2(p.y, p.x);
        let rays = pow(abs(cos(ang * 4.0)), 6.0) * (1.0 - smoothstep(0.3, 1.0, d));
        let glow = clamp(ring + rays * 0.7, 0.0, 1.0);
        let col = mix(in.color.rgb, in.accent.rgb, 0.45);
        out_col = vec4<f32>(col, in.color.a * glow);
    } else if (kind == 7u) {
        // PadFill（实心圆 / Alpha 噪域 Glitch / 无理垫片）
        let d = length(p);
        let cov = 1.0 - smoothstep(1.0 - aa, 1.0 + aa, d);
        var col = in.color.rgb;
        var a = in.color.a * cov;
        if ((in.flags & 4u) != 0u) {
            // Alpha 噪域扫描线脉冲
            let stripe = step(0.45, fract(p.y * 9.0 + u.view_extra.w * 4.0));
            col = mix(col, in.accent.rgb, stripe * 0.25);
            let border = smoothstep(0.86, 0.96, d) * cov;
            col = mix(col, vec3<f32>(1.0, 0.35, 0.30), border);
            a = max(a, border * 0.85);
        }
        out_col = vec4<f32>(col, a);
    } else {
        // Quad 矩形
        let d = max(abs(p.x), abs(p.y)) - 1.0;
        let cov = 1.0 - smoothstep(-aa, aa, d);
        out_col = vec4<f32>(in.color.rgb, in.color.a * cov);
    }

    if (out_col.a < 0.002) {
        discard;
    }

    // 轻量片元级 Alpha 色彩滤镜叠加（Brightness / Tint / Flash / Invert / Posterize）
    var rgb = out_col.rgb * u.fx0.x;
    rgb = mix(rgb, u.tint.rgb, u.tint.a);
    if (u.fx0.y > 0.0) {
        rgb = mix(rgb, vec3<f32>(1.0), u.fx0.y);
    } else if (u.fx0.y < 0.0) {
        rgb = mix(rgb, vec3<f32>(0.0), -u.fx0.y);
    }
    rgb = mix(rgb, vec3<f32>(1.0) - rgb, u.fx0.w);
    if (u.fx1.w > 0.01) {
        let levels = mix(24.0, 3.0, u.fx1.w);
        rgb = floor(rgb * levels) / levels;
    }

    // 预乘 Alpha 输出（与 nsh-gpu / sRGB 合成标准对齐）
    let final_a = clamp(out_col.a, 0.0, 1.0);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * final_a, final_a);
}
