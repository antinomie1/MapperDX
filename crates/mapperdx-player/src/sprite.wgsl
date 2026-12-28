// MapperDX 高性能纹理精灵批次 WGSL 着色器（真实皮肤图集采样 + Alpha 镜头/滤镜后处理）。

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

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var atlas_tex: texture_2d<f32>;
@group(0) @binding(2) var atlas_samp: sampler;

struct InstanceInput {
    @location(0) pos: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) uv_rect: vec4<f32>, // (u0, v0, u1, v1)
    @location(3) tint: vec4<f32>,
    @location(4) rotation: f32,
    @location(5) flags: u32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local: vec2<f32>,
    @location(2) tint: vec4<f32>,
    @location(3) @interpolate(flat) flags: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: InstanceInput) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );

    let corner = corners[vid];
    let uv_unit = uvs[vid];
    let c = cos(inst.rotation);
    let s = sin(inst.rotation);
    let lx = corner.x * inst.half_size.x;
    let ly = corner.y * inst.half_size.y;
    var world = inst.pos + vec2<f32>(lx * c - ly * s, lx * s + ly * c);

    // Alpha 镜头变换（Flip / Rotate / Zoom / Move / Shake）
    if (u.view_extra.z > 0.5) {
        world.x = -world.x;
    }
    let vr = u.transform.w;
    let vc = cos(vr);
    let vs = sin(vr);
    world = vec2<f32>(world.x * vc - world.y * vs, world.x * vs + world.y * vc);
    world = world * u.transform.z + u.view_extra.xy;

    let ndc = vec2<f32>(world.x * u.transform.x, -world.y * u.transform.y);

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = mix(inst.uv_rect.xy, inst.uv_rect.zw, uv_unit);
    out.local = corner;
    out.tint = inst.tint;
    out.flags = inst.flags;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var tex = textureSample(atlas_tex, atlas_samp, in.uv);
    var alpha = tex.a * in.tint.a;

    // bit0: 圆形裁切（用于暗化盘面底盘、噪域与无理垫片）
    if ((in.flags & 1u) != 0u) {
        let d = length(in.local);
        let mask = 1.0 - smoothstep(0.96, 1.0, d);
        alpha *= mask;
    }

    if (alpha < 0.003) {
        discard;
    }

    var rgb = tex.rgb * in.tint.rgb;
    // bit1: EX 发光叠加提亮
    if ((in.flags & 2u) != 0u) {
        rgb = min(rgb * 1.35, vec3<f32>(1.0));
    }

    // Alpha 画面色彩滤镜
    rgb = rgb * u.fx0.x;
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

    let final_a = clamp(alpha, 0.0, 1.0);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * final_a, final_a);
}
