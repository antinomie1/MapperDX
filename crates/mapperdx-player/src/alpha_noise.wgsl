// Alpha 33 触控区 Voronoi 噪域着色器（预警红脉冲、发光外轮廓与激活态故障噪点合成）。

struct NoiseUniforms {
    // [viewport_w, viewport_h, layout_square_scale, time_sec]
    params: vec4<f32>,
    // 音符平面 2×3 仿射矩阵（支持 MOVE / ROTATE / FLIP）
    xform_row0: vec4<f32>,
    xform_row1: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: NoiseUniforms;

struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) style: vec2<f32>,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) style: vec2<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    let tx = u.xform_row0.x * v.pos.x + u.xform_row0.y * v.pos.y + u.xform_row0.z;
    let ty = u.xform_row1.x * v.pos.x + u.xform_row1.y * v.pos.y + u.xform_row1.z;

    let vp = max(u.params.xy, vec2<f32>(1.0));
    let play_side = min(vp.x, vp.y) * u.params.z;
    let ndc = vec2<f32>(
        (tx / 270.0) * (play_side / vp.x),
        -(ty / 270.0) * (play_side / vp.y),
    );

    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = vec2<f32>(v.pos.x / 540.0 + 0.5, v.pos.y / 540.0 + 0.5);
    out.color = v.color;
    out.style = v.style;
    return out;
}

fn hash21(p: vec2<f32>) -> f32 {
    let p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    let d = dot(p3, p3.yzx + vec3<f32>(33.33));
    return fract((p3.x + p3.y) * d);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let mode = i32(floor(in.style.y + 0.5));
    let t = u.params.w;

    if (mode == 0) {
        // 发光外轮廓
        let a = clamp(in.color.a, 0.0, 1.0);
        return vec4<f32>(in.color.rgb * a, a);
    }

    let d = vec2<f32>(0.70710678, 0.70710678);
    let n = vec2<f32>(-0.70710678, 0.70710678);

    if (mode == 1) {
        // 预警区动态红光纹理
        let shift = t * 0.75;
        let p = in.uv * vec2<f32>(10.0, 5.0);
        let a = value_noise(p + d * shift);
        let b = value_noise(p + n * shift);
        let spark = value_noise(in.uv * vec2<f32>(38.0, 16.0) + (d * (a - 0.5) + n * (b - 0.5)) * 4.2) * (a + b) * 0.5;
        let base = in.color.rgb * (vec3<f32>(0.497, 0.138, 0.138) * 0.45
            + vec3<f32>(0.311, 0.078, 0.078) * spark * 3.2) + vec3<f32>(in.style.x);
        let alpha = clamp(in.color.a * 0.62, 0.0, 1.0);
        return vec4<f32>(clamp(base, vec3<f32>(0.0), vec3<f32>(1.0)) * alpha, alpha);
    }

    // mode == 2: 激活态噪域像素块扰动 + 亮斑故障质感
    let grid = vec2<f32>(72.0, 72.0);
    let cell_uv = (floor(in.uv * grid) + vec2<f32>(0.5)) / grid;
    let time_step = floor(t * 24.0) * 0.13;
    let na = value_noise(cell_uv * vec2<f32>(18.0, 9.0) + d * time_step);
    let nb = value_noise(cell_uv * vec2<f32>(18.0, 9.0) + n * time_step);
    let avg = (na + nb) * 0.5;
    let spark = step(0.68, hash21(floor(in.uv * vec2<f32>(96.0, 48.0)) + vec2<f32>(time_step * 7.0)));
    let tint = mix(vec3<f32>(0.235), vec3<f32>(0.713), in.color.rgb) - vec3<f32>(avg * 0.38);
    let highlight = mix(in.color.rgb, vec3<f32>(1.0), 0.30) * (spark * avg * 1.45);
    let col = clamp(tint + highlight, vec3<f32>(0.0), vec3<f32>(1.0));
    let alpha = clamp(in.color.a * 0.72, 0.0, 1.0);
    return vec4<f32>(col * alpha, alpha);
}
