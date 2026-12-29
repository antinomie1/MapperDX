// 精灵渲染着色器（4-sample 抗锯齿采样与多效果合成）。
// - 逻辑画布坐标（540×540，中心 0,0，Y 向下，顺时针角 rot_rad）精准投影至 NDC
// - 4-sample rotated-grid footprint supersampling (`fwidth(uv) * 0.25`) 消除小音符与旋转箭头锯齿
// - 精确还原 BreakAnimate / HoldShine / MineGray / NoteColorTint / ExOverlay / ArcClip(TouchHold 进度弧)

struct FrameUniforms {
    // [viewport_w, viewport_h, layout_square_scale, anim_wave]
    params: vec4<f32>,
    // 2×3 仿射盘面变换矩阵（540 逻辑空间，支持 MOVE / ROTATE / FLIP）
    xform_row0: vec4<f32>,
    xform_row1: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var atlas_tex: texture_2d<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;

struct InstanceIn {
    // [cx, cy, width, height] (540 logical units, center=0, Y down)
    @location(0) rect: vec4<f32>,
    // [u0, v0, u1, v1] (normalized atlas UV)
    @location(1) uv_rect: vec4<f32>,
    // [rot_rad, opacity, effect_id, extra]
    // effect_id: 0=None, 1=HoldShine, 2=BreakAnimate, 3=MineGray, 4=NoteColorTint, 5=ExOverlay, 6=ArcClip
    @location(2) xform: vec4<f32>,
    // [tint_r, tint_g, tint_b, 1.0]
    @location(3) tint: vec4<f32>,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local_uv: vec2<f32>,
    @location(2) opacity: f32,
    @location(3) effect_id: f32,
    @location(4) extra: f32,
    @location(5) tint: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: InstanceIn) -> VsOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>(-0.5,  0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
        vec2<f32>(-0.5,  0.5),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );

    let q = quad[vid];
    let luv = uvs[vid];
    let local = q * inst.rect.zw;

    // 顺时针旋转（Y 向下逻辑空间）
    let c = cos(inst.xform.x);
    let s = sin(inst.xform.x);
    let rotated = vec2<f32>(
        local.x * c - local.y * s,
        local.x * s + local.y * c,
    );
    let world = inst.rect.xy + rotated;
    let tx = frame.xform_row0.x * world.x + frame.xform_row0.y * world.y + frame.xform_row0.z;
    let ty = frame.xform_row1.x * world.x + frame.xform_row1.y * world.y + frame.xform_row1.z;

    let vp = max(frame.params.xy, vec2<f32>(1.0));
    let play_side = min(vp.x, vp.y) * frame.params.z;
    let ndc = vec2<f32>(
        (tx / 270.0) * (play_side / vp.x),
        -(ty / 270.0) * (play_side / vp.y),
    );

    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = mix(inst.uv_rect.xy, inst.uv_rect.zw, luv);
    out.local_uv = luv;
    out.opacity = inst.xform.y;
    out.effect_id = inst.xform.z;
    out.extra = inst.xform.w;
    out.tint = inst.tint.rgb;
    return out;
}

// 4-sample 旋转网格足迹超采样（消除重度缩小时的锯齿）
fn sample_footprint_average(uv: vec2<f32>) -> vec4<f32> {
    let r = fwidth(uv) * 0.25;
    let c0 = textureSample(atlas_tex, atlas_sampler, uv + vec2<f32>( r.x,  r.y));
    let c1 = textureSample(atlas_tex, atlas_sampler, uv + vec2<f32>(-r.x,  r.y));
    let c2 = textureSample(atlas_tex, atlas_sampler, uv + vec2<f32>( r.x, -r.y));
    let c3 = textureSample(atlas_tex, atlas_sampler, uv + vec2<f32>(-r.x, -r.y));
    return (c0 + c1 + c2 + c3) * 0.25;
}

// 保留白边与暗廓的音符染色（NoteColorTint）
fn tint_note(original: vec3<f32>, dst_col: vec3<f32>) -> vec3<f32> {
    let value = max(original.r, max(original.g, original.b));
    let sat = 1.0 - min(original.r, min(original.g, original.b)) / max(value, 0.0001);
    let level = max(dst_col.r, max(dst_col.g, dst_col.b));
    let chroma = 1.0 - min(dst_col.r, min(dst_col.g, dst_col.b)) / max(level, 0.0001);
    let luma = dot(original, vec3<f32>(0.299, 0.587, 0.114));
    let guard = smoothstep(0.04, 0.16, value);
    let detail = 0.35 * (1.0 - level);
    let brightness = clamp(value * level + detail * (value - 0.5), 0.0, 1.0);
    let hue = mix(vec3<f32>(1.0), dst_col / max(level, 0.0001), sat);
    let tinted = mix(original, hue * brightness, guard * smoothstep(0.05, 0.25, sat));
    let grey = clamp(luma * level * 2.0 + detail * (luma - 0.5), 0.0, 1.0);
    return mix(mix(original, vec3<f32>(grey), guard), tinted, smoothstep(0.05, 0.20, chroma));
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (in.opacity <= 0.0005) {
        discard;
    }

    // 必须在任何非均匀分支之前完成带导数的纹素采样
    let texel = sample_footprint_average(in.uv);
    let eff = i32(floor(in.effect_id + 0.5));

    // TouchHold 12 点钟方向顺时针扇形裁切
    var arc_cov = 1.0;
    if (eff == 6) {
        let p = in.local_uv - vec2<f32>(0.5, 0.5);
        // local_uv: (0.5, 0.0) 为 12 点钟（上方），(1.0, 0.5) 为 3 点钟（右方）
        // 顺时针角度 [0, 1): 12点=0, 3点=0.25, 6点=0.5, 9点=0.75
        let ang = atan2(p.x, -p.y);
        let cw01 = fract(ang / 6.2831853 + 1.0);
        let prog = clamp(in.extra, 0.0, 1.0);
        if (prog < 0.999) {
            let aa = 0.004;
            arc_cov = 1.0 - smoothstep(prog - aa, prog + aa, cw01);
        }
    }

    if (texel.a <= 0.0005 || arc_cov <= 0.0005) {
        discard;
    }

    // 纹理存储为 Premultiplied RGBA8，反解直通 RGB 后施加精确着色器效果
    var color = texel.rgb / texel.a;
    let wave = frame.params.w;
    let abs_wave = abs(wave);

    if (eff == 1) {
        // HoldShine
        color *= 0.95 + abs_wave * 0.5;
    } else if (eff == 2) {
        // BreakAnimate
        let brightness = 0.95 + max(wave * 0.65, 0.0);
        let contrast = 1.0 + min(wave * -0.55, 0.0);
        color *= brightness;
        color = vec3<f32>(0.5) + (color - vec3<f32>(0.5)) * contrast;
    } else if (eff == 3) {
        // MineGray
        color = vec3<f32>(dot(color, vec3<f32>(0.299, 0.587, 0.114)));
    } else if (eff == 4) {
        // NoteColorTint
        color = tint_note(color, in.tint);
    } else if (eff == 5) {
        // ExOverlay（叠色参数：mix=0.82/0.85, lighten=0.18/0.20）
        let mix_w = clamp(in.extra, 0.0, 1.0);
        let lighten = select(0.18, 0.20, mix_w > 0.835);
        let mixed = mix(color, in.tint, mix_w);
        color = mixed + (vec3<f32>(1.0) - mixed) * lighten;
    }

    color = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    if (frame.xform_row0.w > 0.5) {
        color = srgb_to_linear(color);
    }
    let out_alpha = texel.a * in.opacity * arc_cov;
    return vec4<f32>(color * out_alpha, out_alpha);
}
