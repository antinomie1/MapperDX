// Layer 4: 现代彩球烟花着色器。
// 位于中央 HUD 之上、`outline.png` 之下，在圆形 `clipRadius` 内呈现：
// - 15 瓣动态轮换 5 色彩虹扇形 + 圆点脉冲图案
// - 中心羽化扩口 `holeMask`
// - 11 束旋转高斯核心光束 + 中性底光洗染
// - `color_ball.png` 大小彩球（带 Mipmap 模糊与感知亮度守恒）
// - 32 颗确定性星芒粒子

struct FireworkUniforms {
    // [viewport_w, viewport_h, layout_square_scale, 0]
    viewport: vec4<f32>,
    // [center_x, center_y, clip_radius, outer_radius] (540 logical units)
    geom: vec4<f32>,
    // [firework_alpha, firework_rot_deg, hole_radius, hole_mask_radius]
    fw_hole: vec4<f32>,
    // [small_ball_r, small_ball_a, big_ball_r, big_ball_a]
    balls: vec4<f32>,
    // [halo_radius, anim_time, palette_time, brightness]
    timing: vec4<f32>,
    // [trigger_seed, has_color_ball, 0, 0]
    misc: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: FireworkUniforms;
@group(0) @binding(1) var ball_tex: texture_2d<f32>;
@group(0) @binding(2) var ball_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) logical_pos: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let c = corners[vid];
    let vp = max(u.viewport.xy, vec2<f32>(1.0));
    let play_side = min(vp.x, vp.y) * u.viewport.z;
    // 覆盖整个盘面圆区域 [-270, +270]（逻辑空间 Y 向下）
    let lp = c * u.geom.z;
    let ndc = vec2<f32>(
        (lp.x / 270.0) * (play_side / vp.x),
        -(lp.y / 270.0) * (play_side / vp.y),
    );
    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.logical_pos = lp;
    return out;
}

fn wrap_deg(a: f32) -> f32 {
    var w = a - 360.0 * floor(a / 360.0);
    if (w < 0.0) { w += 360.0; }
    return w;
}

fn shortest_ang_deg(a: f32, b: f32) -> f32 {
    var d = wrap_deg(a - b);
    if (d > 180.0) { d = 360.0 - d; }
    return abs(d);
}

fn sector_base_color(idx: i32) -> vec3<f32> {
    let m = ((idx % 5) + 5) % 5;
    if (m == 0) { return vec3<f32>(255.0, 82.0, 20.0) / 255.0; }
    if (m == 1) { return vec3<f32>(245.0, 72.0, 148.0) / 255.0; }
    if (m == 2) { return vec3<f32>(0.0, 162.0, 242.0) / 255.0; }
    if (m == 3) { return vec3<f32>(186.0, 242.0, 0.0) / 255.0; }
    return vec3<f32>(255.0, 216.0, 0.0) / 255.0;
}

fn cycling_sector_color(sector_idx: i32, palette_time: f32) -> vec3<f32> {
    let step_idx = i32(floor(palette_time * 9.0));
    return sector_base_color(3 + sector_idx - step_idx);
}

fn source_over(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - src.a);
}

fn preserve_brightness(col: vec3<f32>, ref_col: vec3<f32>) -> vec3<f32> {
    let w = vec3<f32>(0.2126, 0.7152, 0.0722);
    let ref_l = dot(pow(max(ref_col, vec3<f32>(0.0)), vec3<f32>(2.2)), w);
    let col_l = dot(pow(max(col, vec3<f32>(0.0)), vec3<f32>(2.2)), w);
    return col * pow(ref_l / max(col_l, 0.00001), 1.0 / 2.2);
}

fn procedural_ball(uv: vec2<f32>) -> vec4<f32> {
    let p = uv * 2.0 - 1.0;
    let r = length(p);
    if (r >= 1.0) { return vec4<f32>(0.0); }
    let upper = mix(
        vec3<f32>(1.0, 0.02, 0.88),
        vec3<f32>(0.0, 1.0, 1.0),
        (1.0 - smoothstep(0.0, 0.70, abs(p.x))) * (1.0 - smoothstep(-0.6, 0.3, p.y)),
    );
    let c = mix(upper, vec3<f32>(1.0, 0.95, 0.0), smoothstep(0.0, 0.75, p.y));
    let a = 1.0 - smoothstep(0.72, 1.0, r);
    return vec4<f32>(c * a, a);
}

fn sample_ball_lod(uv: vec2<f32>, lod: f32) -> vec4<f32> {
    if (u.misc.y > 0.5) {
        return textureSampleLevel(ball_tex, ball_sampler, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), lod);
    }
    return procedural_ball(uv);
}

fn sample_circle_pattern(local_pos: vec2<f32>, clip_r: f32, exit_scale: f32, anim_time: f32) -> f32 {
    let pos = local_pos * exit_scale;
    let pattern_diam = clip_r * 0.95;
    let phase = fract(length(pos) * 4.0 / max(pattern_diam, 1.0) - anim_time * 1.15);
    var env = 0.0;
    if (phase <= 0.80) {
        env = phase * phase * 1.125 + 0.10;
    } else if (phase <= 0.82) {
        env = 1.0 - (phase - 0.80) * 25.0;
    } else {
        env = 0.50 - (phase - 0.82) * 2.7777777;
    }
    let grid_spacing = (clip_r * 2.0) / vec2<f32>(64.0, 128.0);
    let cell = fract((pos + u.geom.xy) / grid_spacing) - vec2<f32>(0.5);
    let circle = 1.0 - length(cell);
    return clamp((circle * circle * env - 0.10) * 24.0 + 0.10, 0.0, 1.0);
}

// 32 颗星芒粒子
fn sample_stars(local_pos: vec2<f32>, clip_r: f32, anim_t: f32, seed: f32) -> vec4<f32> {
    if (anim_t < 0.025 || anim_t >= 1.0) {
        return vec4<f32>(0.0);
    }
    var acc = vec4<f32>(0.0);
    let rot = seed * 6.2831853 / 4096.0;
    let cs = cos(rot);
    let sn = sin(rot);
    // 精选 16 颗高亮代表星，保持单 Pass 极速且分布饱满
    var pts = array<vec3<f32>, 16>(
        vec3<f32>(290.0, 130.0, 19.0), vec3<f32>(558.0, 178.0, 13.0),
        vec3<f32>(617.0, 285.0, 21.0), vec3<f32>(468.0, 268.0, 12.0),
        vec3<f32>(258.0, 288.0, 21.0), vec3<f32>(244.0, 382.0, 20.0),
        vec3<f32>(259.0, 441.0, 14.0), vec3<f32>(486.0, 402.0, 22.0),
        vec3<f32>(477.0, 441.0, 14.0), vec3<f32>(420.0, 476.0, 23.0),
        vec3<f32>(598.0, 475.0, 14.0), vec3<f32>(539.0, 535.0, 23.0),
        vec3<f32>(184.0, 490.0, 20.0), vec3<f32>(218.0, 557.0, 13.0),
        vec3<f32>(149.0, 287.0, 19.0), vec3<f32>(220.0, 183.0, 13.0),
    );
    for (var i = 0; i < 16; i = i + 1) {
        let pt = pts[i];
        let var01 = f32((i * 17 + 7) % 29) / 28.0;
        let delay = select(0.070, 0.025, pt.z >= 18.0) + var01 * 0.050;
        let age = anim_t - delay;
        if (age < 0.0) { continue; }
        let nx = (pt.x - 360.0) / 350.0;
        let ny = (pt.y - 360.0) / 350.0;
        let travel_life = (0.97 / max(length(vec2<f32>(nx, ny)), 0.05) - 1.0) / 0.45;
        let des_start = 0.035 + var01 * 0.035;
        let des_dur = 0.33 + f32((i * 11 + 3) % 23) / 22.0 * 0.10;
        let life = min(min(des_start + des_dur, travel_life), 1.0 - delay);
        let shrink_start = des_start * life / (des_start + des_dur);
        let dep = clamp((age - shrink_start) / max(life - shrink_start, 0.001), 0.0, 1.0);
        if (dep >= 1.0) { continue; }

        let dist_scale = clip_r * (1.0 + 0.45 * age);
        let sc = vec2<f32>(nx * cs - ny * sn, nx * sn + ny * cs) * dist_scale;
        let rad = (pt.z / 350.0) * clip_r * (1.0 - dep) * (1.0 - dep) * 1.1;
        let d = local_pos - sc;
        let r = length(d);
        if (r > rad * 1.6) { continue; }
        // 四角星芒 SDF
        let cross_s = exp(-abs(d.x) / max(rad * 0.18, 0.4)) * exp(-abs(d.y) / max(rad * 1.1, 0.4))
                    + exp(-abs(d.y) / max(rad * 0.18, 0.4)) * exp(-abs(d.x) / max(rad * 1.1, 0.4));
        let core = exp(-(r * r) / max(rad * rad * 0.22, 0.5));
        let fade = 1.0 - smoothstep(0.68, 1.0, age / max(life, 0.001));
        let star_a = clamp((cross_s * 0.75 + core) * fade, 0.0, 1.0);
        let star_col = vec3<f32>(1.0, 0.98, 0.88);
        acc = source_over(vec4<f32>(star_col * star_a, star_a), acc);
    }
    return acc;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let clip_r = u.geom.z;
    // 严格裁切在盘面圆内（在 outline.png 之下！）
    let stage_r = length(in.logical_pos);
    let stage_pw = max(0.75, fwidth(stage_r));
    let clip_cov = 1.0 - smoothstep(clip_r - stage_pw, clip_r + stage_pw, stage_r);
    if (clip_cov <= 0.001) {
        discard;
    }

    let anim_t = u.timing.y;
    let palette_t = u.timing.z;
    let brightness = u.timing.w;
    let elapsed = anim_t + 1.0 / 30.0;
    let exit_prog = smoothstep(0.86, 1.10, elapsed);
    let exit_scale = mix(1.0, 1.045, exit_prog);

    let local_pos = (in.logical_pos - u.geom.xy) / exit_scale;
    let radius = length(local_pos);
    let pw = max(0.75, 0.5 * length(abs(dpdx(local_pos)) + abs(dpdy(local_pos))));

    let outer_r = u.geom.w;
    let fw_alpha = u.fw_hole.x;
    let fw_rot = u.fw_hole.y;
    let hole_r = u.fw_hole.z;
    let hole_mask_r = u.fw_hole.w;

    let boost = clamp((brightness - 0.80) / 0.40, 0.0, 1.0);
    let center_gain = min(brightness, 1.0) * mix(0.96, 1.0, boost);
    let trigger_peak = 1.0 - clamp((0.95 - u.balls.w) / (0.95 - 0.44), 0.0, 1.0);

    var hole_mask = 1.0;
    if (hole_mask_r > 0.0) {
        hole_mask = smoothstep(hole_r, hole_mask_r, radius);
    }

    // 1. 15 瓣彩虹扇形（kSectorSpan=12°, kSectorStep=24°, kSectorPhase=-12°）
    var ray_layer = vec4<f32>(0.0);
    if (radius <= outer_r + pw && fw_alpha > 0.0) {
        let ang_deg = wrap_deg(degrees(atan2(local_pos.y, local_pos.x)));
        let fw_contrib = clamp(fw_alpha / 0.90, 0.0, 1.0);
        let sector_phase = wrap_deg(ang_deg + 12.0 - fw_rot);
        let sector_idx = i32(floor((sector_phase + 6.0) / 24.0)) % 15;
        let sector_start = -12.0 + fw_rot + f32(sector_idx) * 24.0;
        let sector_center = sector_start + 6.0;
        let ang_dist = shortest_ang_deg(ang_deg, sector_center);

        let edge_dist = radians(6.0 - ang_dist) * radius;
        let ang_feather = max(pw, radius * radians(0.35));
        let ang_cov = smoothstep(-ang_feather, ang_feather, edge_dist);
        let rad_cov = 1.0 - smoothstep(outer_r - pw, outer_r + pw, radius);
        let sector_cov = ang_cov * rad_cov;

        if (sector_cov > 0.0) {
            let field_d = clamp(radius / clip_r, 0.0, 1.0);
            let arrival = 0.045 + field_d * 0.055;
            let launch_a = smoothstep(arrival, arrival + 0.06, anim_t);
            let head_p = smoothstep(0.36, 1.0, outer_r / clip_r);
            let head_f = mix(0.24, 0.20, head_p);
            let edge_arr = smoothstep(1.0, 1.06, outer_r / clip_r);
            let head_fade = smoothstep(1.0 - head_f, 1.01, radius / max(outer_r, 1.0));
            let front_a = 1.0 - head_fade * (1.0 - edge_arr);
            let sector_a = fw_contrib * sector_cov * launch_a * front_a
                * mix(0.76, 0.82, boost)
                * mix(0.85, 1.0, clamp((brightness - 0.50) / 0.50, 0.0, 1.0));

            let axial01 = 1.0 - smoothstep(0.0, 6.0, ang_dist);
            let pat_edge = radians(6.0 - 0.72 - ang_dist) * radius;
            let pat_cov = smoothstep(-pw, pw, pat_edge);
            let circle_l = sample_circle_pattern(local_pos, clip_r, exit_scale, anim_t) * pat_cov;

            let color_rise = smoothstep(0.16, 0.34, anim_t / 1.067);
            let rad_tint = smoothstep(0.05, 1.0, field_d);
            let sat = mix(1.12, 0.98, rad_tint) * mix(1.0, 1.04, color_rise);
            var br = mix(0.82, 0.94, boost) * mix(0.60, 1.14, rad_tint) * mix(0.90, 1.04, axial01) * mix(0.70, 1.05, circle_l);
            let base_c = cycling_sector_color(sector_idx, palette_t);
            let base_l = dot(base_c, vec3<f32>(0.2126, 0.7152, 0.0722));
            var beam = mix(vec3<f32>(base_l), base_c, sat);
            let out_light = select(0.025, 0.01, base_c.b > base_c.r);
            beam = clamp(mix(beam, vec3<f32>(1.0), rad_tint * out_light) * br, vec3<f32>(0.0), vec3<f32>(1.0));
            ray_layer = vec4<f32>(beam * sector_a, sector_a);
        }
    }

    let burst_r = length(local_pos * exit_scale);
    let burst_edge = 1.0 - smoothstep(clip_r * 0.80, clip_r, burst_r);
    var layer_col = ray_layer * hole_mask * burst_edge;

    // 2. 星芒粒子
    let stars = sample_stars(local_pos, clip_r, anim_t, u.misc.x);
    layer_col = source_over(stars, layer_col);

    // 3. 大彩球（含 Halo 与模糊退场）
    let big_r = u.balls.z;
    let big_a_raw = u.balls.w;
    if (big_r > 0.5 && big_a_raw > 0.001) {
        let big_a = pow(min(1.0, big_a_raw * center_gain * mix(1.0, 1.35, trigger_peak)), mix(1.0, 0.75, boost));
        let onset = clamp((0.95 - big_a_raw) / (0.95 - 0.44), 0.0, 1.0);
        let blur_p = 0.20 + 0.25 * onset + 0.55 * smoothstep(0.060, 0.800, elapsed);
        let fade = smoothstep(0.50, 0.75, blur_p);
        let softness = smoothstep(0.0, 1.0, blur_p);
        let uv = local_pos / big_r * 0.5 + vec2<f32>(0.5);
        let lod = log2(1.0 + 12.0 * blur_p * blur_p);
        let bc = sample_ball_lod(uv, lod);
        let src_tint = clamp(bc.rgb / max(bc.a, 1.0 / 255.0), vec3<f32>(0.0), vec3<f32>(1.0));
        let r_ball = length(uv * 2.0 - 1.0);
        let bp = max(fwidth(r_ball), 0.002);
        let trig_cov = 1.0 - smoothstep(0.85 - bp, 0.85 + bp, r_ball);
        let peak_v = max(src_tint.r, max(src_tint.g, src_tint.b));
        let fade_tint = vec3<f32>(1.0, 0.98, 0.90) * peak_v;
        let fade_cov = 1.0 - smoothstep(0.76, 0.98, r_ball);
        let cov = mix(trig_cov, fade_cov, softness);

        let ball_op = big_a * mix(0.90, 1.0, max(trigger_peak, boost));
        let peak_hold = 1.0 - smoothstep(0.070, 0.170, elapsed);
        let trig_la = 0.95 * min(brightness, 1.0) * mix(0.80, 1.0, boost);
        let gold_r = clip_r * 0.12;
        let gold_f = exp(-dot(local_pos, local_pos) / (gold_r * gold_r));
        let light_a = mix(ball_op * mix(1.0, 1.25, boost), trig_la, peak_hold) * mix(0.80, 1.0, gold_f);
        let ball_light = preserve_brightness(mix(src_tint, fade_tint, fade), src_tint) * light_a * cov;
        let settled = smoothstep(0.017, 0.150, elapsed);
        let gold_light = vec3<f32>(1.0, 0.88, 0.48) * gold_f * big_a * settled * 0.28;
        let emitted = preserve_brightness(ball_light + gold_light, ball_light) * 1.15;
        layer_col = vec4<f32>(emitted + layer_col.rgb, max(layer_col.a, ball_op * cov));
    }

    // 4. 小彩球（中心核心闪爆）
    let small_r = u.balls.x;
    let small_a = min(1.0, u.balls.y * center_gain);
    if (small_r > 0.5 && small_a > 0.001) {
        let ret = clamp(elapsed / 0.350, 0.0, 1.0);
        let ret2 = ret * ret;
        let uv = local_pos / small_r * 0.5 + vec2<f32>(0.5);
        let bc = sample_ball_lod(uv, log2(1.0 + 12.0 * ret2));
        let tint = bc.rgb / max(bc.a, 1.0 / 255.0);
        let feather = mix(0.035, 0.16, ret2);
        let cov = 1.0 - smoothstep(0.85 - feather, 0.85 + feather, length(local_pos / small_r));
        let sb = vec4<f32>(tint * 0.90 * small_a * cov, small_a * cov);
        layer_col = source_over(sb, layer_col);
    }

    // 5. 核心柔和暖白光团（11 束高斯核心简化解析版）
    let light_ret = clamp((elapsed - 0.480) / 0.440, 0.0, 1.0);
    let light_shrink = 1.0 - light_ret * light_ret;
    if (fw_alpha > 0.0 && light_shrink > 0.001) {
        let bp = clamp(elapsed / 0.075, 0.0, 1.0);
        let disp = (bp * bp * (3.0 - 2.0 * bp)) * (1.0 - light_ret * light_ret * light_ret);
        let lp = local_pos / (clip_r * light_shrink * 0.75);
        let core_w = mix(0.030, 0.060, disp);
        let dens = exp(-dot(lp, lp) / (core_w * core_w));
        let ga = 0.85 * pow(clamp(dens, 0.0, 1.0), mix(2.4, 1.05, disp));
        let gc = vec3<f32>(1.0, 0.96, 0.70);
        let core_cov = clamp(ga * 1.10, 0.0, 1.0);
        layer_col = vec4<f32>(
            gc * ga * 1.10 + layer_col.rgb * (1.0 - core_cov),
            core_cov + layer_col.a * (1.0 - core_cov),
        );
    }

    let field_edge = 1.0 - 0.42 * smoothstep(clip_r * 0.98, clip_r * 1.06, radius);
    return layer_col * field_edge * clip_cov;
}
