// MapperDX 预乘 Alpha + 真硬件加法辉光精灵着色器（精确线性光色彩空间，零发灰零黑边）

struct Uniforms {
    // [scale_x, scale_y, zoom, rotate_rad]
    transform: vec4<f32>,
    // [move_x, move_y, flip_x, time_sec]
    view_extra: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: Uniforms;

@group(0) @binding(1)
var atlas_tex: texture_2d<f32>;

@group(0) @binding(2)
var atlas_samp: sampler;

struct InstanceIn {
    @location(0) pos: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) uv_rect: vec4<f32>,
    @location(3) tint: vec4<f32>,
    @location(4) extra: vec4<f32>,
    @location(5) rotation: f32,
    @location(6) flags: u32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local: vec2<f32>,
    @location(2) tint: vec4<f32>,
    @location(3) extra: vec4<f32>,
    @location(4) @interpolate(flat) flags: u32,
};

const TAU: f32 = 6.28318530;

fn srgb_to_linear_channel(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn srgb_to_linear(rgb: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        srgb_to_linear_channel(max(rgb.r, 0.0)),
        srgb_to_linear_channel(max(rgb.g, 0.0)),
        srgb_to_linear_channel(max(rgb.b, 0.0)),
    );
}

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    inst: InstanceIn,
) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let corner = corners[vid];

    let c = cos(inst.rotation);
    let s = sin(inst.rotation);
    let scaled = corner * inst.half_size;
    let rotated = vec2<f32>(
        scaled.x * c - scaled.y * s,
        scaled.x * s + scaled.y * c,
    );
    var p = inst.pos + rotated;

    if (u.view_extra.z > 0.5) {
        p.x = -p.x;
    }
    p = p * u.transform.z;
    let vc = cos(u.transform.w);
    let vs = sin(u.transform.w);
    p = vec2<f32>(p.x * vc - p.y * vs, p.x * vs + p.y * vc);
    p = p + u.view_extra.xy;

    let clip = vec2<f32>(p.x * u.transform.x, -p.y * u.transform.y);
    let t_uv = corner * 0.5 + vec2<f32>(0.5, 0.5);
    let uv = vec2<f32>(
        mix(inst.uv_rect.x, inst.uv_rect.z, t_uv.x),
        mix(inst.uv_rect.y, inst.uv_rect.w, t_uv.y),
    );

    var out: VsOut;
    out.clip_pos = vec4<f32>(clip, 0.0, 1.0);
    out.uv = uv;
    out.local = corner;
    out.tint = inst.tint;
    out.extra = inst.extra;
    out.flags = inst.flags;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // atlas_tex 为 Rgba8UnormSrgb，硬件采样已自动转为精确线性光
    var tex = textureSample(atlas_tex, atlas_samp, in.uv);

    // bit5 (32): 黑底发光贴图（TouchEffparts_01/02）亮度转透明通道
    if ((in.flags & 32u) != 0u) {
        let lum = max(tex.r, max(tex.g, tex.b));
        let alpha_l = pow(clamp(lum, 0.0, 1.0), 0.45) * tex.a;
        tex = vec4<f32>(tex.rgb / max(lum, 0.001), alpha_l);
    }

    // sRGB tint 转为线性光，确保深黑/糖果色/金色完全零失真
    let lin_tint = srgb_to_linear(in.tint.rgb);
    var col = tex.rgb * lin_tint;
    var alpha = tex.a * in.tint.a;

    // bit0 (1): 抗锯齿圆形遮罩
    if ((in.flags & 1u) != 0u) {
        let r = length(in.local);
        let fw = max(fwidth(r), 0.006);
        alpha = alpha * (1.0 - smoothstep(1.0 - fw, 1.0 + fw, r));
    }

    // bit3 (8): TouchHold 顺时针扇形进度裁切（12 点钟方向顺时针 0..1）
    if ((in.flags & 8u) != 0u) {
        let progress = clamp(in.extra.x, 0.0, 1.0);
        let ang = atan2(in.local.x, -in.local.y);
        let norm_ang = select(ang, ang + TAU, ang < 0.0) / TAU;
        let fw = 0.008;
        let arc_mask = 1.0 - smoothstep(progress - fw, progress + fw, norm_ang);
        alpha = alpha * select(arc_mask, 1.0, progress >= 0.999);
    }

    // bit4 (16): 官机花火内圆扩散挖空 + 外缘柔和羽化
    if ((in.flags & 16u) != 0u) {
        let r = length(in.local);
        let hole = in.extra.x;
        let outer_fade = 1.0 - smoothstep(0.80, 1.00, r);
        let inner_cut = smoothstep(hole - 0.10, hole + 0.16, r);
        alpha = alpha * outer_fade * inner_cut;
    }

    // bit2 (4): 官机 Break 金白扫光动画
    if ((in.flags & 4u) != 0u) {
        let phase = fract(u.view_extra.w * 1.85);
        let band_pos = -1.6 + phase * 3.2;
        let diag = in.local.x * 0.7 + in.local.y * 0.7;
        let sheen = exp(-pow((diag - band_pos) * 3.6, 2.0));
        let pulse = 0.06 + 0.05 * sin(u.view_extra.w * 14.0);
        col = col + vec3<f32>(1.0, 0.78, 0.25) * (sheen * 0.42 + pulse);
    }

    if (alpha <= 0.002) {
        discard;
    }

    // 预乘 Alpha 输出（配 BlendFactor::One / OneMinusSrcAlpha）：
    // - 普通精灵：vec4(col * alpha, alpha) -> 精确标准 Over 混合，零黑边零发灰
    // - 真加法发光（bit1）：vec4(col * alpha, 0.0) -> 硬件纯加法辉光，Hex/Break/Touch星爆/花火炫丽通透！
    if ((in.flags & 2u) != 0u) {
        return vec4<f32>(col * alpha, 0.0);
    }
    return vec4<f32>(col * alpha, alpha);
}
