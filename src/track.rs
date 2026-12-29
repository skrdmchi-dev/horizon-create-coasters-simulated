//! 3D cubic Hermite coaster track spline graph with auto-smoothed neighbor tangents,
//! banking/tilt, lift arches, dye tinting, chain lifts, and client preview state.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub const MAX_TRACK_SPAN: f64 = 48.0;

#[derive(Clone, Debug)]
pub struct TrackEdge {
    pub a: [i32; 3],
    pub b: [i32; 3],
    pub p0: [f64; 3],
    pub p1: [f64; 3],
    pub m0: [f64; 3],
    pub m1: [f64; 3],
    pub length: f64,
    pub lift: f64,
    pub tilt_deg: f64,
    pub tint_rgb: Option<u32>,
    pub chain_lift: bool,
    pub chain_speed: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct SplineSample {
    pub pos: [f64; 3],
    pub tangent: [f64; 3],
    pub up: [f64; 3],
    pub dist_sq: f64,
    pub chain_lift: bool,
    pub chain_speed: f64,
}

impl TrackEdge {
    pub fn new(a: [i32; 3], b: [i32; 3], prev_tan: Option<[f64; 3]>) -> Self {
        let p0 = [a[0] as f64 + 0.5, a[1] as f64 + 0.85, a[2] as f64 + 0.5];
        let p1 = [b[0] as f64 + 0.5, b[1] as f64 + 0.85, b[2] as f64 + 0.5];
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let dz = p1[2] - p0[2];
        let chord = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
        let horiz = (dx * dx + dz * dz).sqrt();

        // Auto-smooth entry tangent with incoming neighbor edge when aligned within 110 deg!
        let base_m = if dy.abs() > 0.5 && horiz > 1.0 {
            [dx * 0.9, dy * 0.25, dz * 0.9]
        } else {
            [dx, dy, dz]
        };
        let m0 = if let Some(pt) = prev_tan {
            let dot = (pt[0] * dx + pt[1] * dy + pt[2] * dz) / chord;
            if dot > -0.35 {
                let s = chord * 0.85;
                [pt[0] * s, pt[1] * s, pt[2] * s]
            } else {
                base_m
            }
        } else {
            base_m
        };
        let m1 = base_m;
        let mut edge = Self {
            a,
            b,
            p0,
            p1,
            m0,
            m1,
            length: chord,
            lift: 0.0,
            tilt_deg: 0.0,
            tint_rgb: None,
            chain_lift: false,
            chain_speed: 7.0,
        };
        edge.recompute_length();
        edge
    }

    pub fn recompute_length(&mut self) {
        let mut acc = 0.0;
        let mut prev = self.eval(0.0).0;
        for i in 1..=24 {
            let p = self.eval(i as f64 / 24.0).0;
            let dx = p[0] - prev[0];
            let dy = p[1] - prev[1];
            let dz = p[2] - prev[2];
            acc += (dx * dx + dy * dy + dz * dz).sqrt();
            prev = p;
        }
        self.length = acc.max(0.5);
    }

    pub fn eval(&self, t: f64) -> ([f64; 3], [f64; 3]) {
        let t = t.clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;

        let dh00 = 6.0 * t2 - 6.0 * t;
        let dh10 = 3.0 * t2 - 4.0 * t + 1.0;
        let dh01 = -6.0 * t2 + 6.0 * t;
        let dh11 = 3.0 * t2 - 2.0 * t;

        let mut pos = [0.0; 3];
        let mut tan = [0.0; 3];
        for i in 0..3 {
            pos[i] = h00 * self.p0[i] + h10 * self.m0[i] + h01 * self.p1[i] + h11 * self.m1[i];
            tan[i] = dh00 * self.p0[i] + dh10 * self.m0[i] + dh01 * self.p1[i] + dh11 * self.m1[i];
        }
        // Optional smooth vertical arch lift (4*t*(1-t) parabolic arch peaking at midpoint)
        if self.lift.abs() > 1e-4 {
            let arch = 4.0 * t * (1.0 - t);
            let darch = 4.0 * (1.0 - 2.0 * t);
            pos[1] += self.lift * arch;
            tan[1] += self.lift * darch;
        }
        let tlen = (tan[0] * tan[0] + tan[1] * tan[1] + tan[2] * tan[2]).sqrt().max(1e-6);
        tan = [tan[0] / tlen, tan[1] / tlen, tan[2] / tlen];
        (pos, tan)
    }

    pub fn eval_up(&self, t: f64, tan: [f64; 3]) -> [f64; 3] {
        let base_up = compute_up(tan);
        if self.tilt_deg.abs() < 0.1 {
            return base_up;
        }
        // Smooth bank peaking in the middle of the curve (sin(pi*t))
        let bank = self.tilt_deg.to_radians() * (std::f64::consts::PI * t.clamp(0.0, 1.0)).sin();
        let right = cross(tan, base_up);
        let rl = (right[0] * right[0] + right[1] * right[1] + right[2] * right[2]).sqrt().max(1e-6);
        let r = [right[0] / rl, right[1] / rl, right[2] / rl];
        let (cb, sb) = (bank.cos(), bank.sin());
        let u = [
            base_up[0] * cb + r[0] * sb,
            base_up[1] * cb + r[1] * sb,
            base_up[2] * cb + r[2] * sb,
        ];
        let ul = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt().max(1e-6);
        [u[0] / ul, u[1] / ul, u[2] / ul]
    }

    pub fn nearest(&self, query: [f64; 3]) -> SplineSample {
        let steps = (self.length * 2.5).ceil().clamp(14.0, 128.0) as usize;
        let mut best_t = 0.0;
        let mut best_d2 = f64::INFINITY;
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let (p, _) = self.eval(t);
            let d2 = dist_sq(p, query);
            if d2 < best_d2 {
                best_d2 = d2;
                best_t = t;
            }
        }
        let dt = 1.0 / steps as f64;
        let mut lo = (best_t - dt).max(0.0);
        let mut hi = (best_t + dt).min(1.0);
        for _ in 0..6 {
            let m1 = lo + (hi - lo) / 3.0;
            let m2 = hi - (hi - lo) / 3.0;
            if dist_sq(self.eval(m1).0, query) < dist_sq(self.eval(m2).0, query) {
                hi = m2;
            } else {
                lo = m1;
            }
        }
        let t = 0.5 * (lo + hi);
        let (pos, tangent) = self.eval(t);
        let up = self.eval_up(t, tangent);
        SplineSample {
            pos,
            tangent,
            up,
            dist_sq: dist_sq(pos, query),
            chain_lift: self.chain_lift,
            chain_speed: self.chain_speed,
        }
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

pub fn compute_up(t: [f64; 3]) -> [f64; 3] {
    let dot = t[1];
    let ux = -dot * t[0];
    let uy = 1.0 - dot * t[1];
    let uz = -dot * t[2];
    let len = (ux * ux + uy * uy + uz * uz).sqrt();
    if len < 1e-4 {
        [0.0, 0.0, 1.0]
    } else {
        [ux / len, uy / len, uz / len]
    }
}

#[derive(Default)]
struct State {
    edges: HashMap<String, Vec<TrackEdge>>,
    pending_anchor: HashMap<u64, (String, [i32; 3])>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.get_or_init(|| Mutex::new(State::default())).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn set_pending(player: u64, dim: &str, pos: [i32; 3]) {
    lock().pending_anchor.insert(player, (dim.to_owned(), pos));
}

#[allow(dead_code)]
pub fn peek_pending(player: u64) -> Option<(String, [i32; 3])> {
    lock().pending_anchor.get(&player).cloned()
}

pub fn all_pending_in(dim: &str) -> Vec<[i32; 3]> {
    lock()
        .pending_anchor
        .values()
        .filter(|(d, _)| d == dim)
        .map(|(_, p)| *p)
        .collect()
}

pub fn take_pending(player: u64) -> Option<(String, [i32; 3])> {
    lock().pending_anchor.remove(&player)
}

pub fn clear_pending(player: u64) {
    lock().pending_anchor.remove(&player);
}

pub fn has_pending(player: u64) -> bool {
    lock().pending_anchor.contains_key(&player)
}

pub fn add_edge(dim: &str, a: [i32; 3], b: [i32; 3]) -> Option<TrackEdge> {
    let dx = (b[0] - a[0]) as f64;
    let dy = (b[1] - a[1]) as f64;
    let dz = (b[2] - a[2]) as f64;
    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
    if dist < 1.0 || dist > MAX_TRACK_SPAN {
        return None;
    }
    let mut s = lock();
    let list = s.edges.entry(dim.to_owned()).or_default();
    if list.iter().any(|e| (e.a == a && e.b == b) || (e.a == b && e.b == a)) {
        return None;
    }
    // Find incoming tangent at `a` from an existing connected span for smooth curves!
    let prev_tan = list.iter().rev().find_map(|e| {
        if e.b == a {
            Some(e.eval(1.0).1)
        } else if e.a == a {
            let t = e.eval(0.0).1;
            Some([-t[0], -t[1], -t[2]])
        } else {
            None
        }
    });
    let edge = TrackEdge::new(a, b, prev_tan);
    list.push(edge.clone());
    Some(edge)
}

pub fn remove_edges_at(dim: &str, pos: [i32; 3]) -> Vec<TrackEdge> {
    let mut s = lock();
    let Some(list) = s.edges.get_mut(dim) else { return Vec::new() };
    let mut removed = Vec::new();
    list.retain(|e| {
        if e.a == pos || e.b == pos {
            removed.push(e.clone());
            false
        } else {
            true
        }
    });
    removed
}

pub fn toggle_chain_lift(dim: &str, pos: [i32; 3]) -> Option<bool> {
    let mut s = lock();
    let list = s.edges.get_mut(dim)?;
    let mut next = None;
    for e in list.iter_mut() {
        if e.a == pos || e.b == pos {
            e.chain_lift = !e.chain_lift;
            next = Some(e.chain_lift);
        }
    }
    next
}

pub fn update_chain_speed(dim: &str, pos: [i32; 3], rpm: f64) {
    let mut s = lock();
    let Some(list) = s.edges.get_mut(dim) else { return };
    for e in list.iter_mut() {
        if e.chain_lift && (e.a == pos || e.b == pos) {
            e.chain_speed = if rpm.abs() > 1.0 {
                (rpm.abs() * 0.14).clamp(4.0, 14.0)
            } else {
                7.0
            };
        }
    }
}

pub fn adjust_lift(dim: &str, pos: [i32; 3], delta: f64) -> Option<f64> {
    let mut s = lock();
    let list = s.edges.get_mut(dim)?;
    let mut out = None;
    for e in list.iter_mut() {
        if e.a == pos || e.b == pos {
            e.lift += delta;
            if e.lift > 4.0 {
                e.lift = -2.0;
            }
            e.recompute_length();
            out = Some(e.lift);
        }
    }
    out
}

pub fn adjust_tilt(dim: &str, pos: [i32; 3], delta_deg: f64) -> Option<f64> {
    let mut s = lock();
    let list = s.edges.get_mut(dim)?;
    let mut out = None;
    for e in list.iter_mut() {
        if e.a == pos || e.b == pos {
            e.tilt_deg += delta_deg;
            if e.tilt_deg > 60.0 {
                e.tilt_deg = -60.0;
            }
            out = Some(e.tilt_deg);
        }
    }
    out
}

pub fn set_tint(dim: &str, pos: [i32; 3], rgb: Option<u32>) -> bool {
    let mut s = lock();
    let Some(list) = s.edges.get_mut(dim) else { return false };
    let mut hit = false;
    for e in list.iter_mut() {
        if e.a == pos || e.b == pos {
            e.tint_rgb = rgb;
            hit = true;
        }
    }
    hit
}

pub fn edges_in(dim: &str) -> Vec<TrackEdge> {
    let s = lock();
    s.edges.get(dim).cloned().unwrap_or_default()
}

pub fn nearest_sample(dim: &str, query: [f64; 3], max_dist: f64) -> Option<SplineSample> {
    let s = lock();
    let list = s.edges.get(dim)?;
    let max_d2 = max_dist * max_dist;
    let mut best: Option<SplineSample> = None;
    for e in list {
        let samp = e.nearest(query);
        if samp.dist_sq <= max_d2 && best.is_none_or(|b| samp.dist_sq < b.dist_sq) {
            best = Some(samp);
        }
    }
    best
}
