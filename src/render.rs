//! 3D world-space renderer for Create: Coasters Simulated.
//! Draws smooth tubular dual-rail coaster track splines (steel rails, central spine,
//! cross-ties, and golden brass chain-lift strip) and catenary balloon tether ropes
//! using Horizon's `WorldDrawContext::quads`.

use crate::{balloon, track};
use mod_api::{WorldDepth, WorldDrawContext, WorldQuad};

#[inline]
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn scale(v: [f64; 3], s: f64) -> [f64; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

#[inline]
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn len(v: [f64; 3]) -> f64 {
    dot(v, v).sqrt()
}

#[inline]
fn normalize(v: [f64; 3]) -> [f64; 3] {
    let l = len(v);
    if l > 1e-6 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
fn lerp(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn shade_rgb(rgb: u32, normal: [f64; 3]) -> u32 {
    // Soft sun-like directional shading so tubular rails look crisp & 3D
    let light = dot(normal, [0.35, 0.85, 0.25]).clamp(-1.0, 1.0);
    let factor = (0.76 + light * 0.24).clamp(0.50, 1.0);
    let r = ((((rgb >> 16) & 0xFF) as f64) * factor).round().clamp(0.0, 255.0) as u32;
    let g = ((((rgb >> 8) & 0xFF) as f64) * factor).round().clamp(0.0, 255.0) as u32;
    let b = (((rgb & 0xFF) as f64) * factor).round().clamp(0.0, 255.0) as u32;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

/// Push a 3D rectangular prism segment from `a` to `b` with half-width `hw` and half-height `hh`
/// oriented along frame `(u, v)` perpendicular to segment direction.
fn push_beam(
    out: &mut Vec<WorldQuad>,
    room: usize,
    camera: [f64; 3],
    a: [f64; 3],
    b: [f64; 3],
    u: [f64; 3],
    v: [f64; 3],
    hw: f64,
    hh: f64,
    rgb: u32,
    caps: bool,
) {
    if out.len() + 6 > room {
        return;
    }
    let d = sub(b, a);
    let dl = len(d);
    if dl < 1e-5 || !dl.is_finite() {
        return;
    }
    let fwd = scale(d, 1.0 / dl);
    let ux = scale(u, hw);
    let vy = scale(v, hh);

    // 4 corners at start `a` and 4 corners at end `b`
    let a0 = sub(sub(a, ux), vy);
    let a1 = sub(add(a, ux), vy);
    let a2 = add(add(a, ux), vy);
    let a3 = add(sub(a, ux), vy);

    let b0 = sub(sub(b, ux), vy);
    let b1 = sub(add(b, ux), vy);
    let b2 = add(add(b, ux), vy);
    let b3 = add(sub(b, ux), vy);

    let neg_u = scale(u, -1.0);
    let neg_v = scale(v, -1.0);
    let neg_f = scale(fwd, -1.0);

    let mut emit = |corners: [[f64; 3]; 4], normal: [f64; 3]| {
        if out.len() >= room {
            return;
        }
        // Cull backfaces relative to camera (Horizon quads are two-sided)
        if dot(normal, sub(camera, corners[0])) > 0.0 {
            out.push(WorldQuad::new(corners, shade_rgb(rgb, normal), WorldDepth::Tested));
        }
    };

    // 4 side faces
    emit([a0, b0, b1, a1], neg_v); // bottom
    emit([a2, b2, b3, a3], v); // top
    emit([a3, b3, b0, a0], neg_u); // left
    emit([a1, b1, b2, a2], u); // right
    if caps {
        emit([a0, a1, a2, a3], neg_f);
        emit([b3, b2, b1, b0], fwd);
    }
}

/// Build an orthonormal `(u, v)` frame perpendicular to segment `a -> b`.
fn segment_frame(a: [f64; 3], b: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let dir = normalize(sub(b, a));
    let ref_up = if dir[1].abs() > 0.92 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = normalize(cross(dir, ref_up));
    let v = normalize(cross(u, dir));
    (u, v)
}

pub fn draw_world(dim: &str, draw: &mut dyn WorldDrawContext, camera: [f64; 3], partial: f32) {
    if !camera[0].is_finite() || !camera[1].is_finite() || !camera[2].is_finite() {
        return;
    }
    let edges = track::edges_in(dim);
    let tethers = balloon::active_tethers(dim);
    let couplings = crate::cart::active_couplings(dim);
    let pending = track::all_pending_in(dim);
    if edges.is_empty() && tethers.is_empty() && couplings.is_empty() && pending.is_empty() {
        return;
    }

    let usage = draw.usage();
    let room = usage.quad_capacity.saturating_sub(usage.quads) as usize;
    if room < 16 {
        return;
    }

    let mut out = Vec::with_capacity(room.min(4096));
    let pt = f64::from(partial.clamp(0.0, 1.0));

    // 1. Smooth 3D curved coaster track splines (dual tubular steel rails + spine + cross-ties + chain lift)
    const RAIL_HALF_GAUGE: f64 = 0.44;
    const RAIL_Y_OFF: f64 = 0.05;
    const SPINE_Y_OFF: f64 = -0.18;
    const RAIL_RGB: u32 = 0xD2DAE2; // bright brushed steel
    const SPINE_RGB: u32 = 0x424954; // dark structural tubular girder
    const TIE_RGB: u32 = 0x58606B; // weathered iron cross-tie
    const CHAIN_A_RGB: u32 = 0xF0BC3E; // golden brass chain lift
    const CHAIN_B_RGB: u32 = 0xBE8A1E;

    for edge in &edges {
        // Distance cull edges > 140 blocks from camera
        let mid = lerp(edge.p0, edge.p1, 0.5);
        let dmid = sub(mid, camera);
        if dot(dmid, dmid) > 140.0 * 140.0 {
            continue;
        }

        let rail_rgb = edge.tint_rgb.unwrap_or(RAIL_RGB);
        let spine_rgb = edge.tint_rgb.map(|c| {
            let r = (((c >> 16) & 0xFF) * 55 / 100) & 0xFF;
            let g = (((c >> 8) & 0xFF) * 58 / 100) & 0xFF;
            let b = ((c & 0xFF) * 65 / 100) & 0xFF;
            (r << 16) | (g << 8) | b
        }).unwrap_or(SPINE_RGB);
        let tie_rgb = edge.tint_rgb.map(|c| {
            let r = (((c >> 16) & 0xFF) * 70 / 100) & 0xFF;
            let g = (((c >> 8) & 0xFF) * 72 / 100) & 0xFF;
            let b = ((c & 0xFF) * 78 / 100) & 0xFF;
            (r << 16) | (g << 8) | b
        }).unwrap_or(TIE_RGB);

        let segs = (edge.length * 1.4).ceil().clamp(10.0, 44.0) as usize;
        let mut pts = Vec::with_capacity(segs + 1);
        let mut ups = Vec::with_capacity(segs + 1);
        let mut rights = Vec::with_capacity(segs + 1);

        for i in 0..=segs {
            let t = i as f64 / segs as f64;
            let (p, tan) = edge.eval(t);
            let up = edge.eval_up(t, tan);
            let right = normalize(cross(tan, up));
            pts.push(p);
            ups.push(up);
            rights.push(right);
        }

        for i in 0..segs {
            let p0 = pts[i];
            let p1 = pts[i + 1];
            let u0 = ups[i];
            let u1 = ups[i + 1];
            let r0 = rights[i];
            let r1 = rights[i + 1];
            let r_mid = normalize(add(r0, r1));
            let u_mid = normalize(add(u0, u1));

            let left0 = add(sub(p0, scale(r0, RAIL_HALF_GAUGE)), scale(u0, RAIL_Y_OFF));
            let left1 = add(sub(p1, scale(r1, RAIL_HALF_GAUGE)), scale(u1, RAIL_Y_OFF));
            let right0 = add(add(p0, scale(r0, RAIL_HALF_GAUGE)), scale(u0, RAIL_Y_OFF));
            let right1 = add(add(p1, scale(r1, RAIL_HALF_GAUGE)), scale(u1, RAIL_Y_OFF));
            let spine0 = add(p0, scale(u0, SPINE_Y_OFF));
            let spine1 = add(p1, scale(u1, SPINE_Y_OFF));

            push_beam(&mut out, room, camera, left0, left1, r_mid, u_mid, 0.055, 0.055, rail_rgb, false);
            push_beam(&mut out, room, camera, right0, right1, r_mid, u_mid, 0.055, 0.055, rail_rgb, false);
            push_beam(&mut out, room, camera, spine0, spine1, r_mid, u_mid, 0.085, 0.085, spine_rgb, false);

            if edge.chain_lift {
                let c0 = add(p0, scale(u0, 0.04));
                let c1 = add(p1, scale(u1, 0.04));
                let rgb = if i % 2 == 0 { CHAIN_A_RGB } else { CHAIN_B_RGB };
                push_beam(&mut out, room, camera, c0, c1, r_mid, u_mid, 0.06, 0.03, rgb, false);
            }
        }

        let ties = (edge.length / 0.95).floor().clamp(2.0, 48.0) as usize;
        for i in 1..ties {
            let t = i as f64 / ties as f64;
            let (p, tan) = edge.eval(t);
            let up = edge.eval_up(t, tan);
            let right = normalize(cross(tan, up));

            let tie_l = add(sub(p, scale(right, RAIL_HALF_GAUGE + 0.04)), scale(up, -0.02));
            let tie_r = add(add(p, scale(right, RAIL_HALF_GAUGE + 0.04)), scale(up, -0.02));
            push_beam(&mut out, room, camera, tie_l, tie_r, tan, up, 0.045, 0.04, tie_rgb, true);

            let strut_bot = add(p, scale(up, SPINE_Y_OFF));
            let strut_top = add(p, scale(up, -0.02));
            push_beam(&mut out, room, camera, strut_bot, strut_top, right, tan, 0.045, 0.045, spine_rgb, false);
        }
    }

    // 1b. Glowing cyan beacon ring above selected pending anchorpoint(s)
    for ap in &pending {
        let base = [ap[0] as f64 + 0.5, ap[1] as f64 + 0.85, ap[2] as f64 + 0.5];
        let top = [base[0], base[1] + 0.65, base[2]];
        let (u, v) = segment_frame(base, top);
        push_beam(&mut out, room, camera, base, top, u, v, 0.055, 0.055, 0x4CE8FF, true);
    }

    // 1c. Iron coupling rods between linked coaster carts
    for (ca, cb) in &couplings {
        let (u, v) = segment_frame(*ca, *cb);
        push_beam(&mut out, room, camera, *ca, *cb, u, v, 0.05, 0.05, 0x5C6470, true);
    }

    // 2. Buoyant Red Balloon tether ropes (catenary cream-white rope + brass collars)
    const ROPE_A_RGB: u32 = 0xF0E6D2;
    const ROPE_B_RGB: u32 = 0xD2C6B0;
    const KNOT_RGB: u32 = 0xD8A236;

    for t in &tethers {
        let anchor = lerp(t.prev_anchor, t.cur_anchor, pt);
        let tie = lerp(t.prev_tie, t.cur_tie, pt);
        let span = sub(tie, anchor);
        let dist = len(span);
        if dist < 0.05 || dist > 64.0 || !dist.is_finite() {
            continue;
        }
        // Subtle catenary sag when slack; nearly straight when taut
        let slack = (t.tether_len - dist).max(0.0).min(1.5);
        let sag = slack * 0.32 + 0.03;

        let rope_segs = 10usize;
        let mut prev = anchor;
        for i in 1..=rope_segs {
            let u = i as f64 / rope_segs as f64;
            let mut p = lerp(anchor, tie, u);
            // Parabolic sag along Y (zero at both endpoints, peak at u = 0.5)
            p[1] -= 4.0 * u * (1.0 - u) * sag;
            let (fu, fv) = segment_frame(prev, p);
            let rgb = if i % 2 == 0 { ROPE_A_RGB } else { ROPE_B_RGB };
            push_beam(&mut out, room, camera, prev, p, fu, fv, 0.024, 0.024, rgb, false);
            prev = p;
        }

        // Brass collar knots at anchor and balloon tie points
        let dir = normalize(span);
        let (fu, fv) = segment_frame(anchor, tie);
        push_beam(
            &mut out,
            room,
            camera,
            sub(anchor, scale(dir, 0.03)),
            add(anchor, scale(dir, 0.07)),
            fu,
            fv,
            0.055,
            0.055,
            KNOT_RGB,
            true,
        );
        push_beam(
            &mut out,
            room,
            camera,
            sub(tie, scale(dir, 0.08)),
            add(tie, scale(dir, 0.04)),
            fu,
            fv,
            0.055,
            0.055,
            KNOT_RGB,
            true,
        );
    }

    if !out.is_empty() {
        let _ = draw.quads(&out);
    }
}
