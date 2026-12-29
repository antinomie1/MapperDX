// Layer 0 & Alpha Outer Cover: 舞台背景封面/PV + 抗锯齿圆形内外亮度遮罩。
// `base_color.w` 控制模式：
// - 0.0: 标准单通背景+内外压暗
// - 1.0: Alpha `deferOuter` 背景通（仅压暗圆内，消除边缘双重叠加）
// - 2.0: Alpha 音符后外圈压暗覆盖通（与 Premultiplied Alpha 混合，将圆外飞入音符同步压暗）

struct StageUniforms {
    // [viewport_w, viewport_h, layout_square_scale, has_bg]
    viewport: vec4<f32>,
    // [bg_w, bg_h, outer_dark_alpha, inner_dark_alpha]
    media_dim: vec4<f32>,
    // [base_r, base_g, base_b, mode(0=normal, 1=defer_outer, 2=outer_cover_only)]
    base_color: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: StageUniforms;
@group(0) @binding(1) var bg_tex: texture_2d<f32>;
@group(0) @binding(2) var bg_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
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
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let vp = max(u.viewport.xy, vec2<f32>(1.0));
    let px_pos = in.uv * vp;
    let stage_center = vp * 0.5;
    let short_side = min(vp.x, vp.y);
    let layout_side = max(1.0, short_side * u.viewport.z);
    let outer_radius = max(1.0, layout_side * 0.5);
    let radius = distance(px_pos, stage_center);

    let edge_half = max(fwidth(radius) * 0.5, 0.5);
    let circle_cov = 1.0 - smoothstep(outer_radius - edge_half, outer_radius + edge_half, radius);

    let outer_dark = u.media_dim.z;
    let inner_dark = u.media_dim.w;
    let mode = u.base_color.w;

    // 模式 2：Alpha 音符层之上的圆外压暗遮罩（Premultiplied Alpha: src=(0,0,0,a)）
    if (mode > 1.5) {
        let alpha = (1.0 - circle_cov) * outer_dark;
        if (alpha <= 0.00001) {
            discard;
        }
        return vec4<f32>(0.0, 0.0, 0.0, alpha);
    }

    let has_bg = u.viewport.w > 0.5;
    var col = u.base_color.rgb;
    if (has_bg) {
        let vp_aspect = vp.x / vp.y;
        let bg_aspect = max(u.media_dim.x, 1.0) / max(u.media_dim.y, 1.0);
        var buv = in.uv;
        if (vp_aspect > bg_aspect) {
            let scale = bg_aspect / vp_aspect;
            buv.y = (buv.y - 0.5) * scale + 0.5;
        } else {
            let scale = vp_aspect / bg_aspect;
            buv.x = (buv.x - 0.5) * scale + 0.5;
        }
        col = textureSample(bg_tex, bg_sampler, clamp(buv, vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    }

    var dim_alpha = mix(outer_dark, inner_dark, circle_cov);
    if (mode > 0.5) {
        // deferOuter：抵消后续外圈覆盖通在抗锯齿边缘的重叠贡献
        let outside = (1.0 - circle_cov) * outer_dark;
        dim_alpha = circle_cov * inner_dark / max(1.0 - outside, 0.000001);
    }

    let out_rgb = col * (1.0 - dim_alpha);
    return vec4<f32>(out_rgb, 1.0);
}
