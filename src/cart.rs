//! Physics-driven coaster carts riding 3D track splines via `physblock::api::bodies`.
//! Supports single carts, multi-block coaster cars (with seats/planks built on top),
//! full 3-axis rail alignment (forward + banked up), launch/brake clicks, chain lifts,
//! and visible chain couplings between carts.

use crate::track;
use mod_api::{BlockUpdateFlags, LevelRef, ServerHost, SoundSource};
use physblock::api as pb;
use physblock::api::bodies::{self, Bodies, TICK};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};

const SNAP_RANGE: f64 = 3.2;
const RAIL_STIFFNESS: f64 = 200.0;
const RAIL_DAMPING: f64 = 24.0;
const ALIGN_UP_STRENGTH: f64 = 16.0;
const ALIGN_FWD_STRENGTH: f64 = 10.0;
const ALIGN_DAMP: f64 = 4.0;
const LINK_STIFFNESS: f64 = 130.0;
const LINK_DAMPING: f64 = 18.0;

#[derive(Clone, Debug)]
struct ActiveCart {
    dim: String,
    body_id: u64,
    last_pos: [f64; 3],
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
    cells: Vec<[i32; 3]>,
    place_cart_block: bool,
    initial_boost: f64,
}

#[derive(Clone, Debug)]
struct PendingImpulse {
    dim: String,
    body_id: u64,
    speed: f64, // >0 launch along track, 0 = brake
}

#[derive(Default)]
struct State {
    carts: HashMap<u64, ActiveCart>,
    links: Vec<CartLink>,
    pending_spawns: Vec<PendingCartSpawn>,
    pending_impulses: Vec<PendingImpulse>,
    pending_link: HashMap<u64, u64>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.get_or_init(|| Mutex::new(State::default())).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn queue_spawn(dim: &str, level: LevelRef, cell: [i32; 3]) {
    lock().pending_spawns.push(PendingCartSpawn {
        dim: dim.to_owned(),
        level,
        cells: vec![cell],
        place_cart_block: true,
        initial_boost: 10.5,
    });
}

/// Assemble an existing static `coaster_cart` block AND any car blocks (seats, slabs, planks, chassis)
/// built directly on top of it into a single rideable physics coaster car!
pub fn queue_assemble_car(host: &dyn ServerHost, dim: &str, level: LevelRef, cart_cell: [i32; 3]) -> usize {
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    let mut cells = Vec::new();
    visited.insert(cart_cell);
    queue.push_back(cart_cell);

    while let Some(p) = queue.pop_front() {
        cells.push(p);
        if cells.len() >= 32 {
            break;
        }
        // Collect connected non-air blocks at or above cart_cell (avoiding ground/track anchorpoints!)
        for [dx, dy, dz] in [[0, 1, 0], [1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]] {
            let np = [p[0] + dx, p[1] + dy, p[2] + dz];
            if np[1] < cart_cell[1] || !visited.insert(np) {
                continue;
            }
            if (np[0] - cart_cell[0]).abs() > 2 || (np[2] - cart_cell[2]).abs() > 2 || (np[1] - cart_cell[1]) > 3 {
                continue;
            }
            let Some(bs) = level.block_state(host, np).and_then(|b| host.block_state_string(b)) else {
                continue;
            };
            let id = pb::State::new(&bs).id();
            if id == "minecraft:air"
                || id == "minecraft:cave_air"
                || id == "simulatedcoasters:coaster_anchorpoint"
                || id == "simulatedcoasters:coaster_track_material"
                || id == "minecraft:bedrock"
            {
                continue;
            }
            queue.push_back(np);
        }
    }
    let count = cells.len();
    lock().pending_spawns.push(PendingCartSpawn {
        dim: dim.to_owned(),
        level,
        cells,
        place_cart_block: false,
        initial_boost: 2.5,
    });
    count
}

pub fn queue_push(dim: &str, body_id: u64, speed: f64) {
    lock().pending_impulses.push(PendingImpulse {
        dim: dim.to_owned(),
        body_id,
        speed,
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
    let cart_state = host
        .block_state_id("simulatedcoasters:coaster_cart[snap_engaged=true]")
        .or_else(|| host.block_state_id("simulatedcoasters:coaster_cart"));
    for job in jobs {
        if job.place_cart_block
            && let Some(cs) = cart_state
            && let Some(&first) = job.cells.first()
        {
            let _ = job.level.set_block(
                host,
                first,
                cs,
                BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS,
            );
        }
        if let Some(body_id) = bodies::assemble(host, &job.dim, &job.cells) {
            let p0 = job.cells[0];
            let com_guess = [p0[0] as f64 + 0.5, p0[1] as f64 + 0.5, p0[2] as f64 + 0.5];
            {
                let mut s = lock();
                s.carts.insert(
                    body_id,
                    ActiveCart {
                        dim: job.dim.clone(),
                        body_id,
                        last_pos: com_guess,
                    },
                );
                if job.initial_boost > 0.1 {
                    s.pending_impulses.push(PendingImpulse {
                        dim: job.dim.clone(),
                        body_id,
                        speed: job.initial_boost,
                    });
                }
            }
            pb::play_sound(host, job.level, "minecraft:block.anvil.land", com_guess, SoundSource::Blocks, 0.5, 1.4);
        }
    }
}

pub fn link_click(player: u64, dim: &str, body_id: u64, dist: f64) -> &'static str {
    let mut s = lock();
    if let Some(first) = s.pending_link.remove(&player) {
        if first == body_id {
            return "Cleared cart link selection";
        }
        if s.links.iter().any(|l| (l.a == first && l.b == body_id) || (l.a == body_id && l.b == first)) {
            return "These carts are already linked";
        }
        s.links.push(CartLink {
            dim: dim.to_owned(),
            a: first,
            b: body_id,
            rest_dist: dist.clamp(1.3, 6.0),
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

pub fn active_couplings(dim: &str) -> Vec<([f64; 3], [f64; 3])> {
    let s = lock();
    let mut out = Vec::new();
    for l in &s.links {
        if l.dim == dim
            && let (Some(a), Some(b)) = (s.carts.get(&l.a), s.carts.get(&l.b))
        {
            out.push((a.last_pos, b.last_pos));
        }
    }
    out
}

pub fn physics_tick(_host: &mut dyn ServerHost, bodies: &mut Bodies<'_>) {
    let dim = bodies.dimension.to_owned();
    let (carts, links, impulses): (Vec<ActiveCart>, Vec<CartLink>, Vec<PendingImpulse>) = {
        let mut s = lock();
        let mut imp = Vec::new();
        s.pending_impulses.retain(|i| {
            if i.dim == dim {
                imp.push(i.clone());
                false
            } else {
                true
            }
        });
        (
            s.carts.values().filter(|c| c.dim == dim).cloned().collect(),
            s.links.iter().filter(|l| l.dim == dim).cloned().collect(),
            imp,
        )
    };
    if carts.is_empty() {
        return;
    }

    // Apply user launch / brake impulses cleanly along track tangent!
    for imp in impulses {
        let Some(com) = bodies.center_of_mass(imp.body_id) else { continue };
        let mass = bodies.mass(imp.body_id).max(0.5);
        let vel = bodies.velocity(imp.body_id, com);
        if imp.speed <= 0.01 {
            // Brake!
            bodies.push(imp.body_id, [-vel[0] * mass * 0.85, -vel[1] * mass * 0.85, -vel[2] * mass * 0.85], com);
        } else if let Some(samp) = track::nearest_sample(&dim, com, SNAP_RANGE) {
            let t = samp.tangent;
            let v_along = vel[0] * t[0] + vel[1] * t[1] + vel[2] * t[2];
            let dir_sign = if v_along < -0.5 { -1.0 } else { 1.0 };
            let dv = imp.speed * dir_sign;
            bodies.push(imp.body_id, [t[0] * dv * mass, t[1] * dv * mass, t[2] * dv * mass], com);
        }
    }

    let mut defunct = Vec::new();
    let mut updated_pos = Vec::new();
    for c in carts {
        let Some(com) = bodies.center_of_mass(c.body_id) else {
            defunct.push(c.body_id);
            continue;
        };
        updated_pos.push((c.body_id, com));
        let Some(samp) = track::nearest_sample(&dim, com, SNAP_RANGE) else {
            continue;
        };
        let mass = bodies.mass(c.body_id).max(0.5);
        let vel = bodies.velocity(c.body_id, com);
        let t = samp.tangent;
        let u = samp.up;

        // Keep cart COM hovering 0.45m along the banked rail normal `up`
        let target = [
            samp.pos[0] + u[0] * 0.45,
            samp.pos[1] + u[1] * 0.45,
            samp.pos[2] + u[2] * 0.45,
        ];
        let ex = target[0] - com[0];
        let ey = target[1] - com[1];
        let ez = target[2] - com[2];
        let along = ex * t[0] + ey * t[1] + ez * t[2];
        let px = ex - along * t[0];
        let py = ey - along * t[1];
        let pz = ez - along * t[2];

        let v_along = vel[0] * t[0] + vel[1] * t[1] + vel[2] * t[2];
        let vpx = vel[0] - v_along * t[0];
        let vpy = vel[1] - v_along * t[1];
        let vpz = vel[2] - v_along * t[2];

        let mut fx = (px * RAIL_STIFFNESS - vpx * RAIL_DAMPING) * mass;
        let mut fy = (py * RAIL_STIFFNESS - vpy * RAIL_DAMPING) * mass;
        let mut fz = (pz * RAIL_STIFFNESS - vpz * RAIL_DAMPING) * mass;

        // Cancel gravity perpendicular to rail so cart glides smoothly on drops, hills & banked turns!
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
            let push = (samp.chain_speed - v_along).min(10.0) * 7.5 * mass;
            fx += t[0] * push;
            fy += t[1] * push;
            fz += t[2] * push;
        }

        // Track-end bumper: if the cart reaches an open endpoint (`along` points back onto the rail),
        // gently cushion and reverse it so it stays smoothly captured on the roller coaster rails!
        if along.abs() > 0.25 {
            let moving_outward = (along > 0.0 && v_along < 0.0) || (along < 0.0 && v_along > 0.0);
            let bumper = along * 110.0 * mass + if moving_outward { -v_along * 14.0 * mass } else { 0.0 };
            fx += t[0] * bumper;
            fy += t[1] * bumper;
            fz += t[2] * bumper;
        }

        let f_len = (fx * fx + fy * fy + fz * fz).sqrt();
        let max_f = mass * 260.0;
        let scale = if f_len > max_f { max_f / f_len } else { 1.0 };
        bodies.push(c.body_id, [fx * scale * TICK, fy * scale * TICK, fz * scale * TICK], com);

        // Full 3-axis alignment: align local +Y with banked rail `up` AND local +Z with rail `tangent`!
        let ang = bodies.angular_velocity(c.body_id);
        let mut tx = -ang[0] * ALIGN_DAMP;
        let mut ty = -ang[1] * ALIGN_DAMP;
        let mut tz = -ang[2] * ALIGN_DAMP;
        if let Some(cur_up) = bodies.direction(c.body_id, [0.0, 1.0, 0.0]) {
            tx += (cur_up[1] * u[2] - cur_up[2] * u[1]) * ALIGN_UP_STRENGTH;
            ty += (cur_up[2] * u[0] - cur_up[0] * u[2]) * ALIGN_UP_STRENGTH;
            tz += (cur_up[0] * u[1] - cur_up[1] * u[0]) * ALIGN_UP_STRENGTH;
        }
        if let Some(cur_fwd) = bodies.direction(c.body_id, [0.0, 0.0, 1.0]) {
            // Align with whichever rail direction (+t or -t) is closer to cart's current facing
            let sign = if cur_fwd[0] * t[0] + cur_fwd[1] * t[1] + cur_fwd[2] * t[2] >= 0.0 { 1.0 } else { -1.0 };
            let tf = [t[0] * sign, t[1] * sign, t[2] * sign];
            tx += (cur_fwd[1] * tf[2] - cur_fwd[2] * tf[1]) * ALIGN_FWD_STRENGTH;
            ty += (cur_fwd[2] * tf[0] - cur_fwd[0] * tf[2]) * ALIGN_FWD_STRENGTH;
            tz += (cur_fwd[0] * tf[1] - cur_fwd[1] * tf[0]) * ALIGN_FWD_STRENGTH;
        }
        bodies.twist(c.body_id, [tx * mass * TICK, ty * mass * TICK, tz * mass * TICK]);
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
        let f = (err * LINK_STIFFNESS + rel * LINK_DAMPING).clamp(-95.0, 95.0) * eff;
        let imp = [nx * f * TICK, ny * f * TICK, nz * f * TICK];
        bodies.push(l.a, imp, pa);
        bodies.push(l.b, [-imp[0], -imp[1], -imp[2]], pb_pos);
    }

    {
        let mut s = lock();
        for (id, p) in updated_pos {
            if let Some(c) = s.carts.get_mut(&id) {
                c.last_pos = p;
            }
        }
        for id in defunct {
            s.carts.remove(&id);
            s.links.retain(|l| l.a != id && l.b != id);
        }
    }
}
