struct Uniforms {
    params: vec4f,
    tone: vec4f,
    light: vec4f,
    tint: vec4f,
    aim: vec4f,
    energy: f32,
}

fn face_luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

fn tab_profile(within: f32, band: f32) -> f32 {
    let t = clamp(within / max(band, 1e-4), 0.0, 1.0);
    return 1.0 - sqrt(max(t * (2.0 - t), 0.0));
}

fn face_cover(d: f32, px: f32) -> f32 {
    return 1.0 - smoothstep(-0.8 * px, 0.8 * px, d);
}

fn face_line(d: f32, width: f32, px: f32) -> f32 {
    let line = 7.0 * (face_cover(d - width * 0.173, px) + face_cover(d - width * 0.827, px))
        + 16.0 * face_cover(d - width * 0.5, px);
    return max(line / 30.0 - face_cover(d, px), 0.0);
}

fn squircle_turn(s: f32, psi: f32) -> vec2f {
    let start_ang = 1.5707963 - 0.7853982 * s;
    if (s < 1e-3 || psi <= start_ang) {
        return vec2f(1.0, 0.0);
    }
    let span = 1.5707963 + atan(s) - start_ang;
    let root = sqrt(1.0 + s * s);
    let m1 = s * root * span;
    let k1 = s * s * (-0.76417 + s * (0.00658 + s * (1.63745 - 0.77474 * s)));
    let k2 = s * s * (0.29963 + s * (-0.15395 + s * (0.60184 + 0.57503 * s)));
    let u = clamp((psi - start_ang) / span, 0.0, 1.0);
    let v = 1.0 - u;
    let bump = u * u * v * v;
    let bumps = 2.0 * u * v * v - 2.0 * u * u * v;
    let at = 1.0 + u * u * ((3.0 - 2.0 * u) * (root - 1.0) + (u - 1.0) * m1)
        + k1 * bump + k2 * bump * u;
    let slope = u * (6.0 * v * (root - 1.0) + (3.0 * u - 2.0) * m1)
        + k1 * bumps + k2 * (bumps * u + bump);
    return vec2f(at, slope / span);
}

fn squircle(p: vec2f, b: vec2f, r_in: f32) -> f32 {
    let r = min(r_in, min(b.x, b.y));
    let q = abs(p) - b + vec2f(r);
    let edge = max(q.x, q.y) - r;
    if (r < 1e-3) {
        return edge;
    }
    let s = clamp(b / r - vec2f(1.0), vec2f(0.0), vec2f(0.8125));
    let span = length(q);
    if (span < 1e-4 || q.y < -s.y * q.x || q.x < -s.x * q.y) {
        return edge;
    }
    let phi = atan2(q.y, q.x);
    let top = phi > 0.7853982;
    let turn = squircle_turn(select(s.y, s.x, top), select(1.5707963 - phi, phi, top));
    let slope = turn.y / max(turn.x, 1e-4);
    return max((span - r * turn.x) * inverseSqrt(1.0 + slope * slope), edge);
}

fn face_frost(uv: vec2f, sigma_pt: f32, is_dark: bool) -> vec3f {
    let inv_size = vec2f(1.0) / max(nsh.size, vec2f(1.0));
    var sum = vec3f(0.0);
    var total = 0.0;
    let s = max(sigma_pt, 0.5);
    let inv_2s2 = 0.5 / (s * s);
    for (var i = 0; i < 16; i = i + 1) {
        let f = f32(i) + 0.5;
        let rad = sqrt(f / 16.0) * 2.2 * s;
        let ang = f * 2.39996323;
        let off = vec2f(cos(ang), sin(ang)) * rad * inv_size;
        let suv = clamp(uv + off, vec2f(0.001), vec2f(0.999));
        let c = max(sample_backdrop(suv).rgb, vec3f(0.0));
        let w = exp(-rad * rad * inv_2s2);
        sum = sum + c * w;
        total = total + w;
    }
    let avg = max(sum / max(total, 1e-4), vec3f(0.0));
    return select(pow(avg, vec3f(0.92)), pow(avg, vec3f(1.06)), is_dark);
}

fn shade(uv: vec2f) -> vec4f {
    let size = max(nsh.size, vec2f(1.0));
    let half_sz = size * 0.5;
    let local = (uv - vec2f(0.5)) * size;
    let px = 1.0 / max(nsh.scale, 1.0);
    let radius = uniforms.params.x;
    let bezel = uniforms.params.y;
    let frost_sigma = uniforms.params.z;
    let split = uniforms.params.w;
    let energy = clamp(uniforms.energy, 0.0, 1.0);

    let d = squircle(local, half_sz, radius);
    let cover = face_cover(d, px);
    let is_dark = uniforms.light.w > 0.5;
    let has_backdrop = uniforms.tint.w > 0.5;

    let e = 0.75;
    let dx = squircle(local + vec2f(e, 0.0), half_sz, radius) - d;
    let dy = squircle(local + vec2f(0.0, e), half_sz, radius) - d;
    let n = normalize(vec2f(dx, dy) + vec2f(1e-6, 0.0));

    let rest_dir = normalize(vec2f(-0.42, -0.91));
    let aim_len_sq = dot(uniforms.aim.xy, uniforms.aim.xy);
    let aim_dir = select(
        rest_dir,
        uniforms.aim.xy * inverseSqrt(max(aim_len_sq, 1e-12)),
        aim_len_sq > 1e-6
    );
    let aim_mix = clamp(uniforms.aim.z, 0.0, 0.65);
    let blended = mix(rest_dir, aim_dir, aim_mix);
    let blended_len_sq = dot(blended, blended);
    let light_dir = select(
        rest_dir,
        blended * inverseSqrt(max(blended_len_sq, 1e-12)),
        blended_len_sq > 1e-6
    );
    let facing = dot(n, light_dir);
    let flank = 1.0 - abs(facing);
    let shine_amt = uniforms.light.x;
    let sheen_amt = uniforms.light.y;
    let hairline_amt = uniforms.light.z;

    if (cover <= 0.0) {
        let outer_line = face_line(d, 0.9, px)
            * hairline_amt * mix(0.55, 1.0, flank);
        return vec4f(0.0, 0.0, 0.0, clamp(outer_line, 0.0, 0.30));
    }

    let within = max(-d, 0.0);
    let half_min = min(half_sz.x, half_sz.y);
    let depth_norm = tab_profile(within, min(bezel, half_min));

    var seen: vec3f;
    var out_alpha: f32 = 1.0;

    if (has_backdrop) {
        let pull_pt = min(half_min * 0.28, bezel * 1.05) * depth_norm;
        let inv_size = vec2f(1.0) / size;
        let base_uv = clamp(uv - n * pull_pt * inv_size, vec2f(0.001), vec2f(0.999));

        var frost = face_frost(base_uv, frost_sigma, is_dark);
        let disp = split * depth_norm;
        if (disp > 0.002 && within < bezel) {
            let red_uv = clamp(
                uv - n * pull_pt * (1.0 - disp) * inv_size,
                vec2f(0.001),
                vec2f(0.999)
            );
            let blue_uv = clamp(
                uv - n * pull_pt * (1.0 + disp) * inv_size,
                vec2f(0.001),
                vec2f(0.999)
            );
            let prism = vec3f(
                sample_backdrop(red_uv).r,
                sample_backdrop(base_uv).g,
                sample_backdrop(blue_uv).b
            );
            let edge_mix = 1.0 - within / max(bezel, 1.0);
            frost = mix(frost, prism, edge_mix * 0.38);
        }

        let luma = face_luma(frost);
        let most = max(max(frost.r, frost.g), frost.b);
        let least = min(min(frost.r, frost.g), frost.b);
        let chroma = most - least;
        let sat = uniforms.tone.w * (1.0 - 0.38 * smoothstep(0.12, 0.72, chroma));
        let mapped = uniforms.tone.x + luma * (uniforms.tone.y - uniforms.tone.z * luma);
        seen = clamp(vec3f(mapped) + (frost - vec3f(luma)) * sat, vec3f(0.0), vec3f(1.0));

        if (uniforms.tint.a > 0.0) {
            let tint_strength = select(0.24, 0.28, is_dark);
            seen = mix(seen, uniforms.tint.rgb * (0.88 + 0.24 * luma), tint_strength);
        }

        if (within < 1.2) {
            let outer_uv = clamp(uv + n * 4.0 * inv_size, vec2f(0.001), vec2f(0.999));
            let edge_col = max(sample_backdrop(outer_uv).rgb, vec3f(0.0));
            seen = mix(seen, edge_col, 0.26 * (1.0 - within / 1.2));
        }

        let grad_top = (1.0 - smoothstep(0.0, 0.65, uv.y)) * select(0.055, 0.042, is_dark);
        seen = mix(seen, vec3f(1.0), grad_top);
    } else {
        let top_mix = 1.0 - smoothstep(0.0, 0.72, uv.y);
        seen = uniforms.tint.rgb;
        seen = mix(seen, seen + vec3f(select(0.06, 0.055, is_dark)), top_mix);
        out_alpha = select(0.84, 0.76, is_dark);
    }

    let bump = select(
        1.0 - smoothstep(6.0, 18.0, within),
        smoothstep(0.0, 6.0, within),
        within < 6.0
    );
    seen = seen * (1.0 - 0.022 * (max(facing, 0.0) * bump + flank * (1.0 - smoothstep(4.0, 16.0, within))));

    let key_rim = pow(max(facing, 0.0), 2.2);
    let bounce_rim = pow(max(-facing, 0.0), 3.0) * 0.42;
    let inner_band = max(1.0 - within / 7.0, 0.0);
    seen = seen + (vec3f(1.0) - seen) * sheen_amt * (key_rim * 1.15 + bounce_rim) * inner_band;

    if (energy > 0.002) {
        let sweep_pos = mix(-0.25, 1.25, 1.0 - energy);
        let diag = uv.x * 0.72 + uv.y * 0.28;
        let band = exp(-pow((diag - sweep_pos) / 0.14, 2.0)) * sin(energy * 3.14159265);
        let rim_boost = exp(-within / 12.0) * energy * 0.48;
        seen = min(seen + vec3f(band * select(0.24, 0.36, is_dark) + rim_boost * select(0.32, 0.45, is_dark)), vec3f(1.0));
    }

    let inner_rim = face_line(-d, 1.1 * max(px, 0.75), px) / max(cover, 1e-4);
    let rim_strength = (shine_amt + energy * 0.55) * (0.09 + 0.95 * key_rim + bounce_rim);
    let rim_light = min(inner_rim * rim_strength, 0.94);
    seen = min(seen + vec3f(rim_light), vec3f(1.0));

    let border_dark = face_line(-d, 0.9 * max(px, 0.7), px)
        * select(0.035, 0.09, is_dark)
        * (0.45 + 0.55 * flank);
    seen = seen * (1.0 - border_dark);

    let outer_edge = (1.0 - cover) * face_line(d, 0.85, px) * hairline_amt;
    let final_alpha = clamp(cover * out_alpha + outer_edge, 0.0, 1.0);
    let final_rgb = clamp(seen, vec3f(0.0), vec3f(1.0));
    return vec4f(final_rgb, final_alpha);
}
