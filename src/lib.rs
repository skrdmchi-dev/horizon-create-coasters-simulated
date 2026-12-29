//! Create: Coasters Simulated for Horizon (MIT License).
//! Standalone Horizon native mod connecting to `physblock::api`.
//! Full workflow: Track Anchorpoints, auto-smoothed 3D spline tracks (with Wrench
//! lift/bank editing, Dye tinting, kinetic Chain Lifts), single & multi-block rideable
//! physics Coaster Carts (with launch/brake & chain coupling), Rivets, and Buoyant Red Balloons.

mod balloon;
mod cart;
mod render;
mod track;

use balloon::BalloonAnchor;
use mod_api::{
    BlockPart, BlockState, BlockUpdateFlags, Direction, Hand, Hooks, HostSide, InteractionResult,
    ItemPart, ItemStack, LevelHost, LevelTickPreEvent, LivingRef, Registrar, RegistrationContext,
    ServerHost, SoundSource, StateForPlacementEvent, Text, UseItemOnEvent, UseWithoutItemEvent,
};
use physblock::api as pb;
use physblock::api::kinetics::KineticBlock;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

static RIVET_ANGLES: LazyLock<Mutex<HashMap<(String, [i32; 3]), i32>>> = LazyLock::new(Default::default);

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

fn consume_one(host: &mut dyn ServerHost, player: mod_api::PlayerRef, hand: Hand, held: &ItemStack) {
    if player.is_creative(&*host).unwrap_or(false) {
        return;
    }
    let living = LivingRef::new(player.entity());
    let _ = living.set_hand_item(host, hand, held.clone().shrink(1));
}

fn dye_rgb(id: &str) -> Option<u32> {
    Some(match id {
        "minecraft:white_dye" => 0xF4F6F8,
        "minecraft:light_gray_dye" => 0xA8ADB4,
        "minecraft:gray_dye" => 0x565C64,
        "minecraft:black_dye" => 0x242830,
        "minecraft:brown_dye" => 0x8B5836,
        "minecraft:red_dye" => 0xD63B32,
        "minecraft:orange_dye" => 0xEB7E28,
        "minecraft:yellow_dye" => 0xF0C938,
        "minecraft:lime_dye" => 0x7ED132,
        "minecraft:green_dye" => 0x3D8A3B,
        "minecraft:cyan_dye" => 0x269BA8,
        "minecraft:light_blue_dye" => 0x52B4E8,
        "minecraft:blue_dye" => 0x355AD1,
        "minecraft:purple_dye" => 0x8B3BC9,
        "minecraft:magenta_dye" => 0xCE4BB8,
        "minecraft:pink_dye" => 0xF28EB4,
        _ => return None,
    })
}

fn connect_anchors(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    player: mod_api::PlayerRef,
    hand: Hand,
    held: &ItemStack,
    dim: &str,
    first: [i32; 3],
    second: [i32; 3],
) -> InteractionResult {
    let at = [second[0] as f64 + 0.5, second[1] as f64 + 0.5, second[2] as f64 + 0.5];
    if let Some(edge) = track::add_edge(dim, first, second) {
        for anchor_pos in [first, second] {
            if let Some(cur) = level.block_state(&*host, anchor_pos).and_then(|b| host.block_state_string(b))
                && let Some(next_id) = host.block_state_id(&pb::State::new(&cur).with("track_connected", "true"))
            {
                let _ = level.set_block(host, anchor_pos, next_id, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS);
            }
        }
        consume_one(host, player, hand, held);
        pb::play_sound(host, level, "minecraft:block.iron_trapdoor.close", at, SoundSource::Blocks, 0.9, 1.2);
        let _ = player.action_bar(host, Text::literal(format!("Connected coaster track ({:.1}m spline)", edge.length)));
        InteractionResult::Success
    } else {
        let _ = player.action_bar(host, Text::literal("Anchorpoints too far (>48m) or already connected"));
        InteractionResult::Fail
    }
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
        if c.hand != Hand::Main {
            return None;
        }
        let held = c.stack?.clone();
        let held_id = held.item().id(&*host).to_string();
        let player = host.player(c.player)?;
        let level = player.entity().level(&*host)?;
        let dim = level.dimension().id(&*host)?.as_str().to_owned();
        let pid = player.entity().id() as u64;
        let sneaking = player.entity().is_shift_key_down(&*host) == Some(true);
        let at = [c.pos[0] as f64 + 0.5, c.pos[1] as f64 + 0.5, c.pos[2] as f64 + 0.5];

        // 1. Coaster Track item connects two anchorpoints into a smooth 3D spline track!
        if held_id == "simulatedcoasters:coaster_track" {
            if sneaking && track::has_pending(pid) {
                track::clear_pending(pid);
                let _ = player.action_bar(host, Text::literal("Cleared coaster track selection"));
                return Some(InteractionResult::Success);
            }
            if let Some((pdim, first)) = track::take_pending(pid) {
                if pdim == dim && first != c.pos {
                    let res = connect_anchors(host, level, player, c.hand, &held, &dim, first, c.pos);
                    // Keep `c.pos` selected when chaining multiple spans continuously!
                    if res == InteractionResult::Success {
                        track::set_pending(pid, &dim, c.pos);
                    }
                    return Some(res);
                }
            }
            track::set_pending(pid, &dim, c.pos);
            pb::play_sound(host, level, "minecraft:block.note_block.pling", at, SoundSource::Blocks, 0.6, 1.4);
            let _ = player.action_bar(host, Text::literal("Anchorpoint selected — right-click another anchorpoint (or any block) with Coaster Track"));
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

        // 3. Wrench adjusts curve Lift arch (click) or Banking/Tilt angle (sneak-click)!
        if held_id == "create:wrench" {
            if sneaking {
                if let Some(deg) = track::adjust_tilt(&dim, c.pos, 15.0) {
                    pb::play_sound(host, level, "simulatedcoasters:rivet.rotate", at, SoundSource::Blocks, 0.7, 1.1);
                    let _ = player.action_bar(host, Text::literal(format!("Track bank tilt: {:+.0}°", deg)));
                    return Some(InteractionResult::Success);
                }
            } else if let Some(lift) = track::adjust_lift(&dim, c.pos, 0.5) {
                pb::play_sound(host, level, "simulatedcoasters:rivet.rotate", at, SoundSource::Blocks, 0.7, 1.25);
                let _ = player.action_bar(host, Text::literal(format!("Track curve lift: {:+.1}m", lift)));
                return Some(InteractionResult::Success);
            }
            return None;
        }

        // 4. Dye tints rails; Axe strips dye back to steel!
        if let Some(rgb) = dye_rgb(&held_id) {
            if track::set_tint(&dim, c.pos, Some(rgb)) {
                consume_one(host, player, c.hand, &held);
                pb::play_sound(host, level, "minecraft:item.dye.use", at, SoundSource::Blocks, 0.8, 1.1);
                let _ = player.action_bar(host, Text::literal("Tinted coaster track rails!"));
                return Some(InteractionResult::Success);
            }
        }
        if held_id.ends_with("_axe") {
            if track::set_tint(&dim, c.pos, None) {
                pb::play_sound(host, level, "minecraft:item.axe.strip", at, SoundSource::Blocks, 0.8, 1.0);
                let _ = player.action_bar(host, Text::literal("Stripped dye from coaster track"));
                return Some(InteractionResult::Success);
            }
        }

        // 5. Coaster Cart spawns a physics coaster cart snapped onto this anchorpoint's track!
        if held_id == "simulatedcoasters:coaster_cart" {
            let spawn = [c.pos[0], c.pos[1] + 1, c.pos[2]];
            cart::queue_spawn(&dim, level, spawn);
            consume_one(host, player, c.hand, &held);
            let _ = player.action_bar(host, Text::literal("Spawned physics Coaster Cart on track! (Right-click cart to launch, build seats on a static cart)"));
            return Some(InteractionResult::Success);
        }

        None
    }

    fn use_without_item(&self, host: &mut dyn ServerHost, e: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        let player = host.player(e.click.player)?;
        let _ = player.action_bar(
            host,
            Text::literal("Track Anchorpoint — Coaster Track to link • Wrench to bend/bank • Chain for lift • Cart to ride"),
        );
        Some(InteractionResult::Success)
    }
}

/// Coaster Track item: if you already selected an anchorpoint and right-click ANY solid block,
/// auto-places a second anchorpoint on that face and connects the 3D spline seamlessly!
struct CoasterTrackItemPart;

#[mod_api::horizon_part]
impl ItemPart for CoasterTrackItemPart {
    fn use_on(&self, host: HostSide<'_>, e: &mut mod_api::UseOnEvent<'_>) -> Option<InteractionResult> {
        if e.hand != Hand::Main {
            return None;
        }
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(e.player)?;
        let level = player.entity().level(&*host)?;
        let dim = level.dimension().id(&*host)?.as_str().to_owned();
        let pid = player.entity().id() as u64;

        // If target block is already an anchorpoint, let AnchorpointPart::use_item_on handle it!
        if level
            .block_state(&*host, e.pos)
            .and_then(|b| host.block_state_string(b))
            .is_some_and(|s| pb::State::new(&s).id() == "simulatedcoasters:coaster_anchorpoint")
        {
            return None;
        }

        if player.entity().is_shift_key_down(&*host) == Some(true) && track::has_pending(pid) {
            track::clear_pending(pid);
            let _ = player.action_bar(host, Text::literal("Cleared coaster track selection"));
            return Some(InteractionResult::Success);
        }

        // Place an anchorpoint on the clicked face (and auto-connect if one is pending!)
        let place_pos = [e.pos[0] + e.face[0], e.pos[1] + e.face[1], e.pos[2] + e.face[2]];
        let face_str = match e.face {
            [0, -1, 0] => "down",
            [0, 1, 0] => "up",
            [0, 0, -1] => "north",
            [0, 0, 1] => "south",
            [-1, 0, 0] => "west",
            [1, 0, 0] => "east",
            _ => "up",
        };
        let anchor_state = host
            .block_state_id(&format!("simulatedcoasters:coaster_anchorpoint[facing={face_str},chain_lift_shaft=false,track_connected=false]"))
            .or_else(|| host.block_state_id("simulatedcoasters:coaster_anchorpoint"))?;
        let _ = level.set_block(host, place_pos, anchor_state, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS);

        if let Some((pdim, first)) = track::take_pending(pid) {
            if pdim == dim && first != place_pos {
                let held = e.stack.clone();
                let res = connect_anchors(host, level, player, e.hand, &held, &dim, first, place_pos);
                if res == InteractionResult::Success {
                    track::set_pending(pid, &dim, place_pos);
                }
                return Some(res);
            }
        }
        track::set_pending(pid, &dim, place_pos);
        let at = [place_pos[0] as f64 + 0.5, place_pos[1] as f64 + 0.5, place_pos[2] as f64 + 0.5];
        pb::play_sound(host, level, "minecraft:block.note_block.pling", at, SoundSource::Blocks, 0.6, 1.4);
        let _ = player.action_bar(host, Text::literal("Placed & selected first anchorpoint — right-click next spot with Coaster Track!"));
        Some(InteractionResult::Success)
    }
}

/// Coaster Cart item: right-click near ANY spline track to spawn a live physics cart mid-track!
/// Sneak-right-click places a static `coaster_cart` block so you can build seats/planks on top.
struct CoasterCartItemPart;

#[mod_api::horizon_part]
impl ItemPart for CoasterCartItemPart {
    fn use_on(&self, host: HostSide<'_>, e: &mut mod_api::UseOnEvent<'_>) -> Option<InteractionResult> {
        if e.hand != Hand::Main {
            return None;
        }
        let HostSide::Server(host) = host else {
            return None;
        };
        let player = host.player(e.player)?;
        if player.entity().is_shift_key_down(&*host) == Some(true) {
            // Sneak-place leaves a static block so player can build seats/chassis on top!
            return None;
        }
        let level = player.entity().level(&*host)?;
        let dim = level.dimension().id(&*host)?.as_str().to_owned();
        let target = [e.pos[0] + e.face[0], e.pos[1] + e.face[1], e.pos[2] + e.face[2]];
        let query = [target[0] as f64 + 0.5, target[1] as f64 + 0.5, target[2] as f64 + 0.5];
        if let Some(samp) = track::nearest_sample(&dim, query, 3.5) {
            let snap_cell = [
                samp.pos[0].floor() as i32,
                (samp.pos[1] + 0.4).floor() as i32,
                samp.pos[2].floor() as i32,
            ];
            cart::queue_spawn(&dim, level, snap_cell);
            consume_one(host, player, e.hand, &e.stack.clone());
            let _ = player.action_bar(host, Text::literal("Spawned physics Coaster Cart on spline track!"));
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
        if c.hand != Hand::Main {
            return None;
        }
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
        if c.hand != Hand::Main {
            return None;
        }
        let held_id = c.stack?.item().id(&*host).to_string();
        let player = host.player(c.player)?;
        let level = player.entity().level(&*host)?;
        let dim = level.dimension().id(&*host)?.as_str().to_owned();
        let pid = player.entity().id() as u64;

        if matches!(held_id.as_str(), "minecraft:iron_chain" | "minecraft:chain") {
            if let Some(bid) = pb::bodies::shown_body(c.pos) {
                let msg = cart::link_click(pid, &dim, bid, 2.2);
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
        if held_id == "create:wrench" && pb::bodies::shown_body(c.pos).is_none() {
            let n = cart::queue_assemble_car(&*host, &dim, level, c.pos);
            let _ = player.action_bar(host, Text::literal(format!("Assembled {n}-block rideable Coaster Car onto track!")));
            return Some(InteractionResult::Success);
        }
        None
    }

    fn use_without_item(&self, host: &mut dyn ServerHost, e: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        let c = e.click;
        if c.hand != Hand::Main {
            return None;
        }
        let player = host.player(c.player)?;
        let level = player.entity().level(&*host)?;
        let dim = level.dimension().id(&*host)?.as_str().to_owned();
        let sneaking = player.entity().is_shift_key_down(&*host) == Some(true);

        if let Some(bid) = pb::bodies::shown_body(c.pos) {
            if sneaking {
                cart::queue_push(&dim, bid, 0.0);
                let _ = player.action_bar(host, Text::literal("Braked Coaster Cart"));
            } else {
                cart::queue_push(&dim, bid, 8.5);
                let _ = player.action_bar(host, Text::literal("Launched Coaster Cart along track!"));
            }
            return Some(InteractionResult::Success);
        }
        // Clicking a static placed coaster cart assembles it + any seats/blocks built on top!
        let n = cart::queue_assemble_car(&*host, &dim, level, c.pos);
        let _ = player.action_bar(host, Text::literal(format!("Assembled {n}-block Coaster Car onto track!")));
        Some(InteractionResult::Success)
    }
}

struct RedBalloonBlockPart;

#[mod_api::horizon_part]
impl BlockPart for RedBalloonBlockPart {
    fn use_item_on(&self, host: &mut dyn ServerHost, e: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let c = e.click;
        if c.hand != Hand::Main {
            return None;
        }
        let held_id = c.stack?.item().id(&*host).to_string();
        let player = host.player(c.player)?;
        let level = player.entity().level(&*host)?;
        let at = [c.pos[0] as f64 + 0.5, c.pos[1] as f64 + 0.5, c.pos[2] as f64 + 0.5];

        // Sneak + Wrench retrieves balloon cleanly without popping!
        if held_id == "create:wrench" && player.entity().is_shift_key_down(&*host) == Some(true) {
            if let Some(bid) = pb::bodies::shown_body(c.pos) {
                balloon::unregister(bid);
            }
            if let Some(air) = host.block_state_id("minecraft:air") {
                let _ = level.set_block(host, c.pos, air, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS);
            }
            if let Ok(ident) = mod_api::Identifier::parse("simulatedcoasters:red_balloon")
                && let Some(key) = host.item_key(&ident)
                && let Some(st) = ItemStack::new(key, 1)
            {
                let _ = player.give_stack(host, st);
            }
            pb::play_sound(host, level, "minecraft:entity.item.pickup", at, SoundSource::Blocks, 0.8, 1.2);
            let _ = player.action_bar(host, Text::literal("Retrieved Red Balloon"));
            return Some(InteractionResult::Success);
        }

        if held_id != "minecraft:shears" {
            return None;
        }
        if let Some(bid) = pb::bodies::shown_body(c.pos) {
            balloon::unregister(bid);
        }
        if let Some(air) = host.block_state_id("minecraft:air") {
            let _ = level.set_block(host, c.pos, air, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS);
        }
        pb::play_sound(host, level, "simulatedcoasters:balloon.pop", at, SoundSource::Blocks, 1.0, 1.0);
        let _ = player.action_bar(host, Text::literal("Popped red balloon!"));
        Some(InteractionResult::Success)
    }

    fn use_without_item(&self, host: &mut dyn ServerHost, e: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        let player = host.player(e.click.player)?;
        let _ = player.action_bar(host, Text::literal("Red Balloon — Shears to pop • Sneak + Wrench to retrieve"));
        Some(InteractionResult::Success)
    }
}

struct RedBalloonItemPart;

#[mod_api::horizon_part]
impl ItemPart for RedBalloonItemPart {
    fn use_on(&self, host: HostSide<'_>, e: &mut mod_api::UseOnEvent<'_>) -> Option<InteractionResult> {
        if e.hand != Hand::Main {
            return None;
        }
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(e.player)?;
        if player.entity().is_shift_key_down(&*host) == Some(true) {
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

    fn use_without_item(&self, host: &mut dyn ServerHost, e: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        let c = e.click;
        if c.hand != Hand::Main {
            return None;
        }
        let player = host.player(c.player)?;
        let level = player.entity().level(&*host)?;
        let dim = level.dimension().id(&*host)?.as_str().to_owned();
        let step = if player.entity().is_shift_key_down(&*host) == Some(true) { -15 } else { 15 };
        let deg = {
            let mut map = RIVET_ANGLES.lock().unwrap_or_else(|e| e.into_inner());
            let entry = map.entry((dim, c.pos)).or_insert(0);
            *entry = (*entry + step).rem_euclid(360);
            *entry
        };
        let at = [c.pos[0] as f64 + 0.5, c.pos[1] as f64 + 0.5, c.pos[2] as f64 + 0.5];
        pb::play_sound(host, level, "simulatedcoasters:rivet.rotate", at, SoundSource::Blocks, 0.7, 1.0);
        let _ = player.action_bar(host, Text::literal(format!("Rivet angle: {deg}°")));
        Some(InteractionResult::Success)
    }
}

#[derive(Default)]
struct SimulatedCoasters;

#[mod_api::horizon_mod]
impl Hooks for SimulatedCoasters {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        KineticBlock::new("simulatedcoasters:coaster_anchorpoint")
            .stress_impact(4.0)
            .register(r);
        let anchor_k = r.block_key("simulatedcoasters:coaster_anchorpoint");
        r.block_part(anchor_k, AnchorpointPart);
        pb::wrench::allow("simulatedcoasters:coaster_anchorpoint");

        let track_ik = r.item_key("simulatedcoasters:coaster_track");
        r.item_part(track_ik, CoasterTrackItemPart);

        let track_k = r.block_key("simulatedcoasters:coaster_track_material");
        r.block_part(track_k, TrackMaterialPart);
        pb::wrench::allow("simulatedcoasters:coaster_track_material");

        let cart_k = r.block_key("simulatedcoasters:coaster_cart");
        r.block_part(cart_k, CoasterCartBlockPart);
        let cart_ik = r.item_key("simulatedcoasters:coaster_cart");
        r.item_part(cart_ik, CoasterCartItemPart);
        pb::wrench::allow("simulatedcoasters:coaster_cart");

        let balloon_bk = r.block_key("simulatedcoasters:red_balloon");
        r.block_part(balloon_bk, RedBalloonBlockPart);
        let balloon_ik = r.item_key("simulatedcoasters:red_balloon");
        r.item_part(balloon_ik, RedBalloonItemPart);
        pb::wrench::allow("simulatedcoasters:red_balloon");

        let rivet_k = r.block_key("simulatedcoasters:rivet");
        r.block_part(rivet_k, RivetPart);
        pb::wrench::allow("simulatedcoasters:rivet");

        pb::bodies::on_tick(|host, bodies| {
            balloon::physics_tick(host, bodies);
            cart::physics_tick(host, bodies);
        });
    }

    fn level_tick_pre(&self, host: HostSide<'_>, _e: &mut LevelTickPreEvent) {
        let HostSide::Server(host) = host else { return };
        let dim = host.dimension().to_owned();
        // Update chain lift speeds from live kinetic RPM at anchorpoints!
        for edge in track::edges_in(&dim) {
            if edge.chain_lift {
                let rpm_a = pb::kinetics::speed_in(&dim, edge.a) as f64;
                let rpm_b = pb::kinetics::speed_in(&dim, edge.b) as f64;
                let rpm = if rpm_a.abs() > rpm_b.abs() { rpm_a } else { rpm_b };
                track::update_chain_speed(&dim, edge.a, rpm);
            }
        }
        balloon::flush_spawns(host, &dim);
        cart::flush_spawns(host, &dim);
    }

    fn submit_custom_geometry(&self, host: &dyn mod_api::ClientHost, e: &mut mod_api::SubmitCustomGeometryEvent<'_>) {
        let dim = host
            .local_player()
            .and_then(|p| p.entity().level(host))
            .and_then(|l| l.dimension().id(host))
            .map(|id| id.as_str().to_owned())
            .unwrap_or_else(|| "minecraft:overworld".to_owned());
        render::draw_world(&dim, &mut *e.draw, e.view.camera, e.view.partial_tick);
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut mod_api::BreakBlockEvent<'_>) -> mod_api::Flow {
        let dim = host.dimension().to_owned();
        let _ = track::remove_edges_at(&dim, event.pos);
        RIVET_ANGLES.lock().unwrap_or_else(|e| e.into_inner()).remove(&(dim, event.pos));
        mod_api::Flow::Continue
    }
}
