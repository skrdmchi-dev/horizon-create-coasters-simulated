//! Create: Coasters Simulated for Horizon (MIT License).
//! Standalone Horizon native mod connecting to `physblock::api`.

mod balloon;
mod cart;
mod track;

use balloon::BalloonAnchor;
use mod_api::{
    BlockPart, BlockState, BlockUpdateFlags, Direction, Hooks, HostSide, InteractionResult,
    ItemPart, ItemStack, LevelHost, LevelTickPreEvent, LivingRef, Registrar, RegistrationContext,
    ServerHost, SoundSource, StateForPlacementEvent, Text, UseItemOnEvent, UseWithoutItemEvent,
};
use physblock::api as pb;
use physblock::api::kinetics::KineticBlock;

fn dir_name(d: Direction) -> &'static str {
    match d {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

fn dir_offset(d: Direction) -> [i32; 3] {
    match d {
        Direction::Down => [0, -1, 0],
        Direction::Up => [0, 1, 0],
        Direction::North => [0, 0, -1],
        Direction::South => [0, 0, 1],
        Direction::West => [-1, 0, 0],
        Direction::East => [1, 0, 0],
    }
}

fn consume_one(host: &mut dyn ServerHost, player: mod_api::PlayerRef, hand: mod_api::Hand, held: &ItemStack) {
    if player.is_creative(&*host).unwrap_or(false) {
        return;
    }
    let living = LivingRef::new(player.entity());
    let _ = living.set_hand_item(host, hand, held.clone().shrink(1));
}

struct AnchorpointPart;

#[mod_api::horizon_part]
impl BlockPart for AnchorpointPart {
    fn state_for_placement(&self, level: &dyn LevelHost, e: &mut StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let base = level.state_string(e.state)?;
        let st = pb::State::new(&base).with("facing", dir_name(e.context.face));
        level.block_state_id(&st).map(Some)
    }

    fn use_item_on(&self, host: &mut dyn ServerHost, e: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let c = e.click;
        let held = c.stack?.clone();
        let held_id = held.item().id(&*host).to_string();
        let player = host.player(c.player)?;
        let level = player.entity().level(&*host)?;
        let dim = level.dimension().id(&*host)?.as_str().to_owned();
        let pid = player.entity().id() as u64;
        let at = [c.pos[0] as f64 + 0.5, c.pos[1] as f64 + 0.5, c.pos[2] as f64 + 0.5];

        // 1. Coaster Track item connects two anchorpoints into a 3D spline track!
        if held_id == "simulatedcoasters:coaster_track" {
            if player.entity().is_shift_key_down(&*host) == Some(true) && track::has_pending(pid) {
                track::clear_pending(pid);
                let _ = player.action_bar(host, Text::literal("Cleared coaster track selection"));
                return Some(InteractionResult::Success);
            }
            if let Some((pdim, first)) = track::take_pending(pid) {
                if pdim == dim && first != c.pos {
                    if let Some(edge) = track::add_edge(&dim, first, c.pos) {
                        // Mark both anchorpoints as track_connected=true
                        for anchor_pos in [first, c.pos] {
                            if let Some(cur) = level.block_state(&*host, anchor_pos).and_then(|b| host.block_state_string(b)) {
                                if let Some(next_id) = host.block_state_id(&pb::State::new(&cur).with("track_connected", "true")) {
                                    let _ = level.set_block(host, anchor_pos, next_id, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS);
                                }
                            }
                        }
                        // Place coaster_track_material blocks along the 3D spline span
                        if let Some(rail_id) = host.block_state_id("simulatedcoasters:coaster_track_material") {
                            for cell in edge.rail_cells() {
                                let is_air = level
                                    .block_state(&*host, cell)
                                    .and_then(|b| host.block_state_string(b))
                                    .is_some_and(|s| s.starts_with("minecraft:air") || s.starts_with("minecraft:cave_air"));
                                if is_air {
                                    let _ = level.set_block(host, cell, rail_id, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS);
                                }
                            }
                        }
                        consume_one(host, player, c.hand, &held);
                        pb::play_sound(host, level, "minecraft:block.iron_trapdoor.close", at, SoundSource::Blocks, 0.9, 1.2);
                        let _ = player.action_bar(host, Text::literal(format!("Connected coaster track ({:.1}m spline)", edge.length)));
                        return Some(InteractionResult::Success);
                    }
                    let _ = player.action_bar(host, Text::literal("Anchorpoints too far (>45m) or already connected"));
                    return Some(InteractionResult::Fail);
                }
            }
            track::set_pending(pid, &dim, c.pos);
            pb::play_sound(host, level, "minecraft:block.note_block.pling", at, SoundSource::Blocks, 0.6, 1.4);
            let _ = player.action_bar(host, Text::literal("Selected first anchorpoint — right-click second anchorpoint with Coaster Track"));
            return Some(InteractionResult::Success);
        }

        // 2. Iron chain toggles Chain Lift Shaft on connected spans!
        if matches!(held_id.as_str(), "minecraft:iron_chain" | "minecraft:chain") {
            if let Some(enabled) = track::toggle_chain_lift(&dim, c.pos) {
                if let Some(cur) = host.block_state_string(e.state) {
                    let word = if enabled { "true" } else { "false" };
                    if let Some(next_id) = host.block_state_id(&pb::State::new(&cur).with("chain_lift_shaft", word)) {
                        let _ = level.set_block(host, c.pos, next_id, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS);
                    }
                }
                pb::play_sound(host, level, "minecraft:block.chain.place", at, SoundSource::Blocks, 0.9, 1.0);
                let msg = if enabled { "Enabled chain lift on connected track!" } else { "Disabled chain lift" };
                let _ = player.action_bar(host, Text::literal(msg));
                return Some(InteractionResult::Success);
            }
            let _ = player.action_bar(host, Text::literal("Connect coaster track to this anchorpoint first"));
            return Some(InteractionResult::Success);
        }

        // 3. Coaster Cart spawns a physics coaster cart snapped onto this anchorpoint's track!
        if held_id == "simulatedcoasters:coaster_cart" {
            let spawn = [c.pos[0], c.pos[1] + 1, c.pos[2]];
            cart::queue_spawn(&dim, level, spawn);
            consume_one(host, player, c.hand, &held);
            let _ = player.action_bar(host, Text::literal("Spawned physics Coaster Cart on track!"));
            return Some(InteractionResult::Success);
        }

        None
    }
}

struct TrackMaterialPart;

#[mod_api::horizon_part]
impl BlockPart for TrackMaterialPart {
    fn use_item_on(&self, host: &mut dyn ServerHost, e: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let c = e.click;
        let held = c.stack?.clone();
        if held.item().id(&*host).as_str() != "simulatedcoasters:coaster_cart" {
            return None;
        }
        let player = host.player(c.player)?;
        let level = player.entity().level(&*host)?;
        let dim = level.dimension().id(&*host)?.as_str().to_owned();
        let spawn = [c.pos[0], c.pos[1] + 1, c.pos[2]];
        cart::queue_spawn(&dim, level, spawn);
        consume_one(host, player, c.hand, &held);
        let _ = player.action_bar(host, Text::literal("Spawned physics Coaster Cart on track!"));
        Some(InteractionResult::Success)
    }
}

struct CoasterCartBlockPart;

#[mod_api::horizon_part]
impl BlockPart for CoasterCartBlockPart {
    fn use_item_on(&self, host: &mut dyn ServerHost, e: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let c = e.click;
        let held_id = c.stack?.item().id(&*host).to_string();
        let player = host.player(c.player)?;
        let level = player.entity().level(&*host)?;
        let dim = level.dimension().id(&*host)?.as_str().to_owned();
        let pid = player.entity().id() as u64;
        // Coupling with iron chain or unlinking with shears (when on a physics body)
        if matches!(held_id.as_str(), "minecraft:iron_chain" | "minecraft:chain") {
            if let Some(bid) = pb::bodies::shown_body(c.pos) {
                let msg = cart::link_click(pid, &dim, bid, 2.0);
                let _ = player.action_bar(host, Text::literal(msg));
                return Some(InteractionResult::Success);
            }
        }
        if held_id == "minecraft:shears" {
            if let Some(bid) = pb::bodies::shown_body(c.pos) {
                let n = cart::unlink_cart(bid);
                let _ = player.action_bar(host, Text::literal(format!("Unlinked {n} cart coupling(s)")));
                return Some(InteractionResult::Success);
            }
        }
        None
    }
}

struct RedBalloonBlockPart;

#[mod_api::horizon_part]
impl BlockPart for RedBalloonBlockPart {
    fn use_item_on(&self, host: &mut dyn ServerHost, e: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let c = e.click;
        if c.stack?.item().id(&*host).as_str() != "minecraft:shears" {
            return None;
        }
        let player = host.player(c.player)?;
        let level = player.entity().level(&*host)?;
        let at = [c.pos[0] as f64 + 0.5, c.pos[1] as f64 + 0.5, c.pos[2] as f64 + 0.5];
        if let Some(air) = host.block_state_id("minecraft:air") {
            let _ = level.set_block(host, c.pos, air, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS);
        }
        pb::play_sound(host, level, "simulatedcoasters:balloon.pop", at, SoundSource::Blocks, 1.0, 1.0);
        let _ = player.action_bar(host, Text::literal("Popped red balloon!"));
        Some(InteractionResult::Success)
    }

    fn use_without_item(&self, host: &mut dyn ServerHost, e: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        let player = host.player(e.click.player)?;
        let _ = player.action_bar(host, Text::literal("Red Balloon — right-click with Shears to pop"));
        Some(InteractionResult::Success)
    }
}

struct RedBalloonItemPart;

#[mod_api::horizon_part]
impl ItemPart for RedBalloonItemPart {
    fn use_on(&self, host: HostSide, e: &mut mod_api::UseOnEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(e.player)?;
        if player.entity().is_shift_key_down(&*host) == Some(true) {
            // Sneak-place puts a static red_balloon block normally
            return None;
        }
        let level = player.entity().level(&*host)?;
        let dim = level.dimension().id(&*host)?.as_str().to_owned();
        let off = e.face;
        let anchor_pt = [
            e.pos[0] as f64 + 0.5 + off[0] as f64 * 0.5,
            e.pos[1] as f64 + 0.5 + off[1] as f64 * 0.5,
            e.pos[2] as f64 + 0.5 + off[2] as f64 * 0.5,
        ];
        // Spawn buoyant balloon 2 blocks above the clicked face
        let spawn_cell = [e.pos[0] + off[0], e.pos[1] + off[1] + 2, e.pos[2] + off[2]];
        let anchor = if pb::bodies::in_plot(e.pos[0], e.pos[2]) {
            if let Some(hid) = pb::bodies::shown_body(e.pos) {
                BalloonAnchor::Body { host_id: hid, host_plot_pt: anchor_pt }
            } else {
                BalloonAnchor::World(anchor_pt)
            }
        } else {
            BalloonAnchor::World(anchor_pt)
        };
        balloon::queue_spawn(&dim, level, spawn_cell, anchor);
        consume_one(host, player, e.hand, &e.stack.clone());
        let _ = player.action_bar(host, Text::literal("Tethered buoyant Red Balloon!"));
        Some(InteractionResult::Success)
    }
}

struct RivetPart;

#[mod_api::horizon_part]
impl BlockPart for RivetPart {
    fn state_for_placement(&self, level: &dyn LevelHost, e: &mut StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let base = level.state_string(e.state)?;
        let st = pb::State::new(&base).with("facing", dir_name(e.context.face));
        level.block_state_id(&st).map(Some)
    }
}

#[derive(Default)]
struct SimulatedCoasters;

#[mod_api::horizon_mod]
impl Hooks for SimulatedCoasters {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        // 1. Coaster Anchorpoint (kinetic shaft when chain_lift_shaft=true + spline node)
        KineticBlock::new("simulatedcoasters:coaster_anchorpoint")
            .stress_impact(4.0)
            .register(r);
        let anchor_k = r.block_key("simulatedcoasters:coaster_anchorpoint");
        r.block_part(anchor_k, AnchorpointPart);
        pb::wrench::allow("simulatedcoasters:coaster_anchorpoint");

        // 2. Coaster Track Material
        let track_k = r.block_key("simulatedcoasters:coaster_track_material");
        r.block_part(track_k, TrackMaterialPart);
        pb::wrench::allow("simulatedcoasters:coaster_track_material");

        // 3. Coaster Cart
        let cart_k = r.block_key("simulatedcoasters:coaster_cart");
        r.block_part(cart_k, CoasterCartBlockPart);
        pb::wrench::allow("simulatedcoasters:coaster_cart");

        // 4. Red Balloon (block + buoyant tether item placement)
        let balloon_bk = r.block_key("simulatedcoasters:red_balloon");
        r.block_part(balloon_bk, RedBalloonBlockPart);
        let balloon_ik = r.item_key("simulatedcoasters:red_balloon");
        r.item_part(balloon_ik, RedBalloonItemPart);
        pb::wrench::allow("simulatedcoasters:red_balloon");

        // 5. Rivet
        let rivet_k = r.block_key("simulatedcoasters:rivet");
        r.block_part(rivet_k, RivetPart);
        pb::wrench::allow("simulatedcoasters:rivet");

        // 6. Wire coaster cart rail guidance & balloon buoyancy into physblock's physics tick!
        pb::bodies::on_tick(|host, bodies| {
            balloon::physics_tick(host, bodies);
            cart::physics_tick(host, bodies);
        });
    }

    fn level_tick_pre(&self, host: HostSide, _e: &mut LevelTickPreEvent) {
        let HostSide::Server(host) = host else { return };
        let dim = host.dimension().to_owned();
        balloon::flush_spawns(host, &dim);
        cart::flush_spawns(host, &dim);
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut mod_api::BreakBlockEvent<'_>) -> mod_api::Flow {
        let dim = host.dimension().to_owned();
        let removed = track::remove_edges_at(&dim, event.pos);
        if !removed.is_empty() {
            if let Some(level) = host.levels().into_iter().find(|l| {
                l.dimension().id(&*host).is_some_and(|i| i.as_str() == dim)
            }) {
                if let Some(air) = host.block_state_id("minecraft:air") {
                    for edge in removed {
                        for cell in edge.rail_cells() {
                            let is_rail = level
                                .block_state(&*host, cell)
                                .and_then(|b| host.block_state_string(b))
                                .is_some_and(|s| s.starts_with("simulatedcoasters:coaster_track_material"));
                            if is_rail {
                                let _ = level.set_block(host, cell, air, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS);
                            }
                        }
                    }
                }
            }
        }
        mod_api::Flow::Continue
    }
}
