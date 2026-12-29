// Alpha `SHATTER` 碎玻璃透视投影与法线折射着色器。
// 将 66 块 3D 飞散碎玻璃投影到 RGBA16F 光学折射贴图：
// R,G = 折射采样坐标（Y-up 0..1），B = 菲涅尔+倒角+裂纹+高光反射强度，A = 玻璃透射覆盖度。

struct GlassUniforms {
    // [strength, phase, aspect, 0.0]
    pane: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: GlassUniforms;

struct VsIn {
    @location(0) position: vec2<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tex_coord: vec2<f32>,
    @location(3) metadata: vec4<f32>,
    @location(4) edge_depth: vec3<f32>,
    @location(5) bevel: vec2<f32>,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) surface_normal: vec3<f32>,
    @location(2) edge: vec2<f32>,
    @location(3) motion: f32,
    @location(4) thickness: f32,
    @location(5) shard: vec4<f32>,
    @location(6) bevel_normal: vec3<f32>,
};

fn sat(t: f32) -> f32 {
    return clamp(t, 0.0, 1.0);
}

fn turn(v: vec3<f32>, axis: vec3<f32>, s: f32, c: f32) -> vec3<f32> {
    return v * c + cross(axis, v) * s + axis * dot(axis, v) * (1.0 - c);
}

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let aspect = max(u.pane.z, 0.0001);
    let center = in.metadata.xy * vec2<f32>(aspect, 1.0);
    let radius = length(center);
    let outward = center / max(radius, 0.0001);
    let seed = in.metadata.z;
    let scatter = sat((u.pane.x - 0.3) / 0.7);
    let since_impact = max(0.0, u.pane.y - 0.13 - radius * 0.26);
    let kick = 1.0 - exp2(-since_impact * 44.0);
    let drift = sat(since_impact);
    let motion = scatter * (kick * 0.72 + drift * 0.28);
    let impulse = mix(0.075, 0.032, sat(in.metadata.w * 7.0)) * mix(0.76, 1.27, seed);
    let travel = scatter * (impulse * kick + drift * 0.07) * mix(0.55, 2.1, scatter);
    let lift = scatter * (kick * mix(0.035, 0.135, seed) + drift * 0.035);
    let dir = normalize(outward + (fract(seed * vec2<f32>(7.1, 19.3)) - vec2<f32>(0.5)) * 0.48);
    let axis = vec3<f32>(
        normalize(vec2<f32>(-dir.y, dir.x) + (fract(seed * vec2<f32>(23.7, 3.17)) - vec2<f32>(0.5)) * 0.70),
        0.0,
    );
    let angle = motion * mix(-0.55, 0.60, fract(seed * 11.7));
    let s = sin(angle);
    let c = cos(angle);

    var local = turn(
        vec3<f32>(in.position * vec2<f32>(aspect, 1.0), in.edge_depth.z * motion),
        axis,
        s,
        c,
    );
    let surf_n = turn(in.normal, axis, s, c);
    let bevel_n = turn(vec3<f32>(in.bevel, 0.0), axis, s, c);
    local.x += center.x + dir.x * travel;
    local.y += center.y + dir.y * travel;
    local.z += lift;

    let w = 1.0 - local.z * 0.76;
    // WGPU NDC: x in [-w, w], y in [-w, w] (+y 向上，与 Y-up 效果空间直接一致！), z in [0, w]
    var out: VsOut;
    out.pos = vec4<f32>((local.x / aspect) * 2.0, local.y * 2.0, 0.5 * w - local.z, w);
    out.uv = in.tex_coord;
    out.surface_normal = surf_n;
    out.edge = in.edge_depth.xy;
    out.motion = motion;
    out.thickness = (0.012 + 0.040 * sat(in.metadata.w / 0.14)) * motion;
    out.shard = in.metadata;
    out.bevel_normal = bevel_n;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let aspect = max(u.pane.z, 0.0001);
    let normal = normalize(in.surface_normal);
    let side = in.edge.y;
    let incident = normalize(vec3<f32>((in.uv - vec2<f32>(0.5)) * 0.35, -1.0));
    var facing = select(normal, -normal, normal.z < 0.0);

    let roughness = sin(dot(in.uv, vec2<f32>(193.0, 257.0)) + in.shard.z * 97.0) * 0.5
        + sin(dot(in.uv, vec2<f32>(617.0, -439.0))) * 0.25;
    let edge_width = max(0.0012, fwidth(in.edge.x) * mix(1.2, 3.2, in.shard.z)) * (1.0 + roughness * 0.4);
    let bevel = 1.0 - smoothstep(0.0, edge_width, in.edge.x);
    let radius = length((in.uv - vec2<f32>(0.5)) * vec2<f32>(aspect, 1.0));
    let cracked = smoothstep(radius, radius + 0.025, u.pane.y * 3.6) * sat(u.pane.x * 5.0);
    let seed = in.shard.z;
    let slope = vec2<f32>(sin(seed * 51.0), cos(seed * 37.0)) * mix(0.025, 0.16, seed) * cracked;
    facing = normalize(facing + vec3<f32>(slope, 0.0) + in.bevel_normal * bevel * cracked * mix(0.7, 2.8, seed));

    let fresnel = 0.04 + 0.96 * pow(1.0 - sat(dot(-incident, facing)), 5.0);
    let local = in.uv - vec2<f32>(0.5) - in.shard.xy;
    let branch_axis = vec2<f32>(cos(seed * 32.0), sin(seed * 32.0));
    let fissure_dist = abs(
        dot(local, branch_axis)
            + sin(dot(local, branch_axis.yx) * 91.0 + seed * 17.0) * 0.0008,
    );
    let fissure = (1.0 - smoothstep(0.00015, 0.0008, fissure_dist))
        * sat(1.0 - length(local) / max(0.001, in.shard.w))
        * step(0.55, seed);
    let glint = pow(
        sat(dot(reflect(incident, facing), normalize(vec3<f32>(-0.37, 0.24, 0.898)))),
        48.0,
    );
    let reflection = sat(
        cracked * (fresnel + bevel * 0.12 + fissure * 0.12)
            + in.motion * (side * 0.38 + glint * 0.38),
    );
    let transmission = 1.0 - in.motion * 0.18 * side - reflection * 0.07;
    let transmitted = refract(incident, facing, 1.0 / 1.52);
    let depth = max(in.thickness, (0.012 + 0.040 * sat(in.shard.w / 0.14)) * cracked * 0.65);
    var bend = (transmitted.xy / max(0.15, abs(transmitted.z))
        - incident.xy / max(0.15, abs(incident.z)))
        * depth
        * vec2<f32>(1.0 / aspect, 1.0);
    bend += slope * bevel * depth * 1.8;

    return vec4<f32>(clamp(in.uv + bend, vec2<f32>(0.0), vec2<f32>(1.0)), reflection, transmission);
}
