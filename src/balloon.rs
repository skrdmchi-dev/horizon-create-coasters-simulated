//! Buoyant tethered red balloons (`BalloonTetherController` port on `physblock::api::bodies`).

use mod_api::{BlockUpdateFlags, LevelRef, ServerHost, SoundSource};
use physblock::api as pb;
use physblock::api::bodies::{self, Bodies, TICK};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub const TETHER_RADIUS: f64 = 4.0;
const LIFT_MULTIPLIER: f64 = 1.75;
const TETHER_STIFFNESS: f64 = 160.0;
const TETHER_DAMPING: f64 = 14.0;
const MAX_PAYLOAD_MASS: f64 = 48.0;
const UPRIGHT_ALIGN: f64 = 0.4;
const VERTICAL_HOVER_DAMP: f64 = 0.7;
const ANGULAR_DAMP: f64 = 0.2;

#[derive(Clone, Debug)]
pub enum BalloonAnchor {
    World([f64; 3]),
    Body { host_id: u64, host_plot_pt: [f64; 3] },
}

#[derive(Clone, Debug)]
struct ActiveBalloon {
    dim: String,
    balloon_body: u64,
    anchor: BalloonAnchor,
    tether_len: f64,
    prev_tie: [f64; 3],
    cur_tie: [f64; 3],
    prev_anchor: [f64; 3],
    cur_anchor: [f64; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct TetherRender {
    pub prev_anchor: [f64; 3],
    pub cur_anchor: [f64; 3],
    pub prev_tie: [f64; 3],
    pub cur_tie: [f64; 3],
    pub tether_len: f64,
}

#[derive(Clone, Debug)]
struct PendingSpawn {
    dim: String,
    level: LevelRef,
    spawn_cell: [i32; 3],
    anchor: BalloonAnchor,
}

#[derive(Default)]
struct State {
    active: HashMap<u64, ActiveBalloon>,
    pending: Vec<PendingSpawn>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.get_or_init(|| Mutex::new(State::default())).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn queue_spawn(dim: &str, level: LevelRef, spawn_cell: [i32; 3], anchor: BalloonAnchor) {
    lock().pending.push(PendingSpawn {
        dim: dim.to_owned(),
        level,
        spawn_cell,
        anchor,
    });
}

/// Process queued balloon spawns during regular `level_tick_pre` (safe to call `bodies::assemble`).
pub fn flush_spawns(host: &mut dyn ServerHost, dim: &str) {
    let jobs: Vec<PendingSpawn> = {
        let mut s = lock();
        let mut take = Vec::new();
        s.pending.retain(|j| {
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
    let Some(balloon_state) = host.block_state_id("simulatedcoasters:red_balloon") else { return };
    for job in jobs {
        let _ = job.level.set_block(
            host,
            job.spawn_cell,
            balloon_state,
            BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS,
        );
        if let Some(body_id) = bodies::assemble(host, &job.dim, &[job.spawn_cell]) {
            let init_tie = [
                job.spawn_cell[0] as f64 + 0.5,
                job.spawn_cell[1] as f64 + 0.05,
                job.spawn_cell[2] as f64 + 0.5,
            ];
            let init_anchor = match job.anchor {
                BalloonAnchor::World(p) => p,
                BalloonAnchor::Body { host_plot_pt, .. } => host_plot_pt,
            };
            lock().active.insert(
                body_id,
                ActiveBalloon {
                    dim: job.dim.clone(),
                    balloon_body: body_id,
                    anchor: job.anchor,
                    tether_len: TETHER_RADIUS,
                    prev_tie: init_tie,
                    cur_tie: init_tie,
                    prev_anchor: init_anchor,
                    cur_anchor: init_anchor,
                },
            );
            let at = [
                job.spawn_cell[0] as f64 + 0.5,
                job.spawn_cell[1] as f64 + 0.5,
                job.spawn_cell[2] as f64 + 0.5,
            ];
            pb::play_sound(host, job.level, "minecraft:block.wool.place", at, SoundSource::Blocks, 0.8, 1.3);
        }
    }
}

pub fn active_tethers(dim: &str) -> Vec<TetherRender> {
    let s = lock();
    s.active
        .values()
        .filter(|b| b.dim == dim)
        .map(|b| TetherRender {
            prev_anchor: b.prev_anchor,
            cur_anchor: b.cur_anchor,
            prev_tie: b.prev_tie,
            cur_tie: b.cur_tie,
            tether_len: b.tether_len,
        })
        .collect()
}

pub fn unregister(body_id: u64) {
    lock().active.remove(&body_id);
}

/// Apply balloon buoyancy, upright torque, and tether spring forces during `bodies::on_tick`.
pub fn physics_tick(_host: &mut dyn ServerHost, bodies: &mut Bodies<'_>) {
    let dim = bodies.dimension.to_owned();
    let list: Vec<ActiveBalloon> = {
        let s = lock();
        s.active.values().filter(|b| b.dim == dim).cloned().collect()
    };
    if list.is_empty() {
        return;
    }

    let g = bodies.gravity();
    let mut defunct = Vec::new();
    let mut updates: Vec<(u64, [f64; 3], [f64; 3])> = Vec::new();

    for b in list {
        let Some(balloon_com) = bodies.center_of_mass(b.balloon_body) else {
            defunct.push(b.balloon_body);
            continue;
        };
        let b_mass = bodies.mass(b.balloon_body).max(0.05);
        let b_vel = bodies.velocity(b.balloon_body, balloon_com);

        // 1. Upward buoyancy force on balloon (1.75 * mass * g, damped vertically)
        let mut lift_force = b_mass * g * LIFT_MULTIPLIER;
        lift_force -= b_vel[1] * b_mass * VERTICAL_HOVER_DAMP;
        bodies.push(b.balloon_body, [0.0, lift_force * TICK, 0.0], balloon_com);

        // 2. Upright alignment + angular damping so balloon floats upright smoothly
        if let Some(up_world) = bodies.direction(b.balloon_body, [0.0, 1.0, 0.0]) {
            // cross(up_world, [0, 1, 0]) = [-up_world.z, 0, up_world.x]
            let ang = bodies.angular_velocity(b.balloon_body);
            let tx = (-up_world[2] * UPRIGHT_ALIGN - ang[0] * ANGULAR_DAMP) * b_mass;
            let ty = (-ang[1] * ANGULAR_DAMP) * b_mass;
            let tz = (up_world[0] * UPRIGHT_ALIGN - ang[2] * ANGULAR_DAMP) * b_mass;
            bodies.twist(b.balloon_body, [tx * TICK, ty * TICK, tz * TICK]);
        }

        // 3. Tether spring constraint to world block or host physics body
        let (anchor_world, anchor_vel, host_body) = match b.anchor {
            BalloonAnchor::World(p) => (p, [0.0; 3], None),
            BalloonAnchor::Body { host_id, host_plot_pt } => {
                if let Some(w) = bodies.to_world(host_id, host_plot_pt) {
                    let v = bodies.velocity(host_id, w);
                    (w, v, Some(host_id))
                } else {
                    // Host contraption disassembled or gone; let balloon float freely
                    continue;
                }
            }
        };

        // Tie point at bottom of balloon
        let tie = [balloon_com[0], balloon_com[1] - 0.45, balloon_com[2]];
        updates.push((b.balloon_body, tie, anchor_world));
        let dx = tie[0] - anchor_world[0];
        let dy = tie[1] - anchor_world[1];
        let dz = tie[2] - anchor_world[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();

        if dist > b.tether_len && dist > 1e-5 {
            let stretch = dist - b.tether_len;
            let nx = dx / dist;
            let ny = dy / dist;
            let nz = dz / dist;
            let rvx = b_vel[0] - anchor_vel[0];
            let rvy = b_vel[1] - anchor_vel[1];
            let rvz = b_vel[2] - anchor_vel[2];
            let rel_n = rvx * nx + rvy * ny + rvz * nz;

            let eff_mass = b_mass.min(4.0);
            let f_mag = (stretch * TETHER_STIFFNESS + rel_n.max(0.0) * TETHER_DAMPING).min(eff_mass * 80.0);
            let imp = [nx * f_mag * TICK, ny * f_mag * TICK, nz * f_mag * TICK];
            // Pull balloon inward along tether
            bodies.push(b.balloon_body, [-imp[0], -imp[1], -imp[2]], tie);
            // Pull host contraption upward/toward balloon!
            if let Some(hid) = host_body {
                let h_mass = bodies.mass(hid).max(0.05);
                let payload = h_mass.min(MAX_PAYLOAD_MASS);
                // Add real buoyancy weight compensation when tether pulls upward
                let extra_lift = if ny > 0.1 { payload * g * ny * 0.85 * TICK } else { 0.0 };
                bodies.push(hid, [imp[0], imp[1] + extra_lift, imp[2]], anchor_world);
            }
        }
    }

    if !defunct.is_empty() || !updates.is_empty() {
        let mut s = lock();
        for (id, tie, anchor_w) in updates {
            if let Some(entry) = s.active.get_mut(&id) {
                entry.prev_tie = entry.cur_tie;
                entry.cur_tie = tie;
                entry.prev_anchor = entry.cur_anchor;
                entry.cur_anchor = anchor_w;
            }
        }
        for id in defunct {
            s.active.remove(&id);
        }
    }
}
