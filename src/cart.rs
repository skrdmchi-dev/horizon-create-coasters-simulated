//! Physics-driven coaster carts riding 3D track splines via `physblock::api::bodies`.

use crate::track;
use mod_api::{BlockUpdateFlags, LevelRef, ServerHost, SoundSource};
use physblock::api as pb;
use physblock::api::bodies::{self, Bodies, TICK};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const SNAP_RANGE: f64 = 2.6;
const RAIL_STIFFNESS: f64 = 180.0;
const RAIL_DAMPING: f64 = 22.0;
const ALIGN_STRENGTH: f64 = 14.0;
const ALIGN_DAMP: f64 = 3.5;
const LINK_STIFFNESS: f64 = 120.0;
const LINK_DAMPING: f64 = 16.0;

#[derive(Clone, Debug)]
struct ActiveCart {
    dim: String,
    body_id: u64,
}

#[derive(Clone, Debug)]
struct CartLink {
    dim: String,
    a: u64,
    b: u64,
    rest_dist: f64,
}

#[derive(Clone, Debug)]
struct PendingCartSpawn {
    dim: String,
    level: LevelRef,
    cell: [i32; 3],
}

#[derive(Default)]
struct State {
    carts: HashMap<u64, ActiveCart>,
    links: Vec<CartLink>,
    pending_spawns: Vec<PendingCartSpawn>,
    pending_link: HashMap<u64, u64>, // player -> first cart body_id
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.get_or_init(|| Mutex::new(State::default())).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn queue_spawn(dim: &str, level: LevelRef, cell: [i32; 3]) {
    lock().pending_spawns.push(PendingCartSpawn {
        dim: dim.to_owned(),
        level,
        cell,
    });
}

pub fn flush_spawns(host: &mut dyn ServerHost, dim: &str) {
    let jobs: Vec<PendingCartSpawn> = {
        let mut s = lock();
        let mut take = Vec::new();
        s.pending_spawns.retain(|j| {
            if j.dim == dim {
                take.push(j.clone());
                false
            } else {
                true
            }
        });
        take
    };
    if jobs.is_empty() {
        return;
    }
    let Some(cart_state) = host
        .block_state_id("simulatedcoasters:coaster_cart[snap_engaged=true]")
        .or_else(|| host.block_state_id("simulatedcoasters:coaster_cart"))
    else {
        return;
    };
    for job in jobs {
        let _ = job.level.set_block(
            host,
            job.cell,
            cart_state,
            BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS,
        );
        if let Some(body_id) = bodies::assemble(host, &job.dim, &[job.cell]) {
            lock().carts.insert(body_id, ActiveCart { dim: job.dim.clone(), body_id });
            let at = [job.cell[0] as f64 + 0.5, job.cell[1] as f64 + 0.5, job.cell[2] as f64 + 0.5];
            pb::play_sound(host, job.level, "minecraft:block.anvil.land", at, SoundSource::Blocks, 0.5, 1.4);
        }
    }
}

pub fn link_click(player: u64, dim: &str, body_id: u64, dist: f64) -> &'static str {
    let mut s = lock();
    if let Some(first) = s.pending_link.remove(&player) {
        if first == body_id {
            return "Cleared cart link selection";
        }
        s.links.push(CartLink {
            dim: dim.to_owned(),
            a: first,
            b: body_id,
            rest_dist: dist.clamp(1.2, 6.0),
        });
        "Coupled coaster carts into a train!"
    } else {
        s.pending_link.insert(player, body_id);
        "Selected first coaster cart — chain-click another cart to couple"
    }
}

pub fn unlink_cart(body_id: u64) -> usize {
    let mut s = lock();
    let before = s.links.len();
    s.links.retain(|l| l.a != body_id && l.b != body_id);
    before - s.links.len()
}

pub fn physics_tick(_host: &mut dyn ServerHost, bodies: &mut Bodies<'_>) {
    let dim = bodies.dimension.to_owned();
    let (carts, links): (Vec<ActiveCart>, Vec<CartLink>) = {
        let s = lock();
        (
            s.carts.values().filter(|c| c.dim == dim).cloned().collect(),
            s.links.iter().filter(|l| l.dim == dim).cloned().collect(),
        )
    };
    if carts.is_empty() {
        return;
    }

    let mut defunct = Vec::new();
    for c in carts {
        let Some(com) = bodies.center_of_mass(c.body_id) else {
            defunct.push(c.body_id);
            continue;
        };
        let Some(samp) = track::nearest_sample(&dim, com, SNAP_RANGE) else {
            continue;
        };
        let mass = bodies.mass(c.body_id).max(0.5);
        let vel = bodies.velocity(c.body_id, com);
        let t = samp.tangent;

        // Error from spline centerline (projected perpendicular to rail tangent so cart rolls freely!)
        let ex = samp.pos[0] - com[0];
        let ey = (samp.pos[1] + 0.55) - com[1];
        let ez = samp.pos[2] - com[2];
        let along = ex * t[0] + ey * t[1] + ez * t[2];
        let px = ex - along * t[0];
        let py = ey - along * t[1];
        let pz = ez - along * t[2];

        let v_along = vel[0] * t[0] + vel[1] * t[1] + vel[2] * t[2];
        let vpx = vel[0] - v_along * t[0];
        let vpy = vel[1] - v_along * t[1];
        let vpz = vel[2] - v_along * t[2];

        // Lateral + vertical rail-guidance spring-damper force
        let mut fx = (px * RAIL_STIFFNESS - vpx * RAIL_DAMPING) * mass;
        let mut fy = (py * RAIL_STIFFNESS - vpy * RAIL_DAMPING) * mass;
        let mut fz = (pz * RAIL_STIFFNESS - vpz * RAIL_DAMPING) * mass;

        // Counteract gravity component perpendicular to rail (keeps cart locked on loops & inversions!)
        let g = bodies.gravity();
        let g_along = -g * t[1];
        let g_perp_x = -g_along * t[0];
        let g_perp_y = -g - g_along * t[1];
        let g_perp_z = -g_along * t[2];
        fx -= g_perp_x * mass;
        fy -= g_perp_y * mass;
        fz -= g_perp_z * mass;

        // Chain lift propulsion along track tangent
        if samp.chain_lift && v_along < samp.chain_speed {
            let push = (samp.chain_speed - v_along).min(8.0) * 6.0 * mass;
            fx += t[0] * push;
            fy += t[1] * push;
            fz += t[2] * push;
        }

        // Clamp impulse magnitude for stability
        let f_len = (fx * fx + fy * fy + fz * fz).sqrt();
        let max_f = mass * 220.0;
        let scale = if f_len > max_f { max_f / f_len } else { 1.0 };
        bodies.push(c.body_id, [fx * scale * TICK, fy * scale * TICK, fz * scale * TICK], com);

        // Smoothly align cart's local up (+Y) with spline up normal
        if let Some(cur_up) = bodies.direction(c.body_id, [0.0, 1.0, 0.0]) {
            let u = samp.up;
            let cx = cur_up[1] * u[2] - cur_up[2] * u[1];
            let cy = cur_up[2] * u[0] - cur_up[0] * u[2];
            let cz = cur_up[0] * u[1] - cur_up[1] * u[0];
            let ang = bodies.angular_velocity(c.body_id);
            let tx = (cx * ALIGN_STRENGTH - ang[0] * ALIGN_DAMP) * mass;
            let ty = (cy * ALIGN_STRENGTH - ang[1] * ALIGN_DAMP) * mass;
            let tz = (cz * ALIGN_STRENGTH - ang[2] * ALIGN_DAMP) * mass;
            bodies.twist(c.body_id, [tx * TICK, ty * TICK, tz * TICK]);
        }
    }

    // Cart-to-cart train coupling springs
    for l in links {
        let (Some(pa), Some(pb_pos)) = (bodies.center_of_mass(l.a), bodies.center_of_mass(l.b)) else {
            continue;
        };
        let dx = pb_pos[0] - pa[0];
        let dy = pb_pos[1] - pa[1];
        let dz = pb_pos[2] - pa[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        if dist < 1e-4 {
            continue;
        }
        let err = dist - l.rest_dist;
        let nx = dx / dist;
        let ny = dy / dist;
        let nz = dz / dist;
        let va = bodies.velocity(l.a, pa);
        let vb = bodies.velocity(l.b, pb_pos);
        let rel = (vb[0] - va[0]) * nx + (vb[1] - va[1]) * ny + (vb[2] - va[2]) * nz;
        let ma = bodies.mass(l.a).max(0.5);
        let mb = bodies.mass(l.b).max(0.5);
        let eff = (ma * mb) / (ma + mb);
        let f = (err * LINK_STIFFNESS + rel * LINK_DAMPING).clamp(-80.0, 80.0) * eff;
        let imp = [nx * f * TICK, ny * f * TICK, nz * f * TICK];
        bodies.push(l.a, imp, pa);
        bodies.push(l.b, [-imp[0], -imp[1], -imp[2]], pb_pos);
    }

    if !defunct.is_empty() {
        let mut s = lock();
        for id in defunct {
            s.carts.remove(&id);
            s.links.retain(|l| l.a != id && l.b != id);
        }
    }
}
