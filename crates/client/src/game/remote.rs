//! A game on a server (D179): `ClientWorld` driven by `ClientNetworkHandler` instead of the integrated server. The world is the
//! chunks the server sends (`net_client`), the body is the `LocalClientPlayerEntity` - walked by the keys with the client's
//! prediction, sending its position at the vanilla rate (`sendMovement`) - and the other entities are the server's, interpolated.
//! Nothing here ticks the world as a server would: no random ticks, no scheduled ticks, no spawning.
//!
//! The windows (every kind a server opens: the player's, the creative inventory, containers, the trader and the horse), attacking and
//! using entities, riding, the player list and the sounds of packets 61 / 62 are ported (D179, D195). Not ported on this path: the
//! client's prediction of `useOn` (the server's block change arrives instead), scoreboards and teams, chat links.

use super::*;

thread_local! {
    /// `MC_TRACE_P86_BOUNDS`: the block bounds at the start of this tick.
    static P86_PRE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}
use crate::net_client::interaction::Interaction;
use crate::net_client::{Event, Failure, LoginInfo, Remote, WireAttribute, WireMods};
use mc_core::chunk::Chunk;
use mc_core::inventory::PlayerInventory;
use mc_core::menu::MenuKind;
use mc_core::world::EntityEvent;
use mc_net::packets::CommandSuggestions;
use mc_net::packets_gen::{CloseInventoryMenu, KeepAlive};

pub(super) struct RemoteGame {
    pub net: Box<Remote>,
    pub inter: Interaction,
    pub info: LoginInfo,
    /// Ticks spent before the first position packet (`DownloadingTerrainScreen.ticks`).
    pub ticks: i32,
    /// The first position packet came (`started`).
    pub started: bool,
    /// Ticks left that the body is held after an arrival outside the vanilla height range, while the world's bands have not come (DESYNC-2).
    pub arrival_hold: u16,
    /// Position packets applied (`handlePlayerMove`): the scripts' `untiltp:N` waits for N (the first one is the login's).
    pub teleports: u32,
    /// The game just started: the downloading screen closes (`openScreen(null)`).
    pub entered: bool,
    /// A dimension change: the downloading screen again.
    pub downloading_again: bool,
    /// Instant travel (`instant_travel`, not vanilla): a dimension change showed no screen and its first position packet has not come.
    pub travelling: bool,
    /// `handleGameEvent` 4: the credits screen opens (the player left the End).
    pub credits: bool,
    /// `LocalClientPlayerEntity.healthInitialized`.
    pub health_initialized: bool,
    /// The server's last health, food and saturation (the body's own hunger and healing are not the client's).
    pub vitals: (f32, i32, f32),
    pub left: Option<Failure>,
    /// A container the server opened that this client cannot show was reported once.
    pub told_windows: bool,
    /// `handleCloseInventoryMenu`: the screen closes (`openScreen(null)`).
    pub close_screen: bool,
    /// A respawn packet made the player again (`respawnPlayer`): an open death screen closes after it (`openScreen(null)`).
    pub respawned: bool,
    /// An item that is used for a while (food, a bow, a drink, a raised sword) was started: letting go of the button stops it.
    pub using: bool,
    /// `PlayerEntity.itemInUse` / `itemUseTimer` of the client's own player: the selected slot and the timer of the item it
    /// uses (food and drinks make their sounds while it runs; the server finishes it).
    pub use_state: Option<(usize, i32)>,
    /// `--walk N` (scripted runs): ticks left of walking forward (jumping) without keys.
    pub script_walk: i32,
    /// The network id of the entity the player rides (`attach`, packet 39).
    pub vehicle: Option<i32>,
    /// `horseJumpTimer` / `horseJumpSize` of the player: the jump bar while it rides a horse.
    pub horse_jump: super::horse_jump::HorseJump,
    /// `--do goto:NAME`: walk towards the entity of that name until within reach, looking at it.
    pub goto: Option<String>,
    /// `--do stand:X,Z`: walk to that point (within a third of a block), looking at it.
    pub stand: Option<(f64, f64)>,
    /// `--do keys:...`: keys held for some ticks.
    pub script_keys: Option<(WalkKeys, i32)>,
    /// `--do sneak:on`: the sneak key is held until `sneak:off`.
    pub script_sneak: bool,
    /// [`crate::options::saves`] as the settings last went out: a `GameOptions.save` since then sends `syncClientSettings` again.
    pub settings_saves: u64,
}

impl RemoteGame {
    /// A respawn makes a fresh `EntityClientPlayerMP`, which rides nothing (the server sends no Attach -1 on a death): the stored vehicle and the ride state go
    /// (audit 1115 #1; else the vehicle, tracked again, seats the new body and the player cannot walk).
    pub(super) fn forget_ride(&mut self) {
        self.vehicle = None;
        self.net.entities.local_ride = None;
        self.net.entities.vehicle_out = None;
        self.net.entities.ride_turn = None;
    }

    /// A game on a connection that has logged in.
    pub(super) fn new(net: Box<Remote>, info: LoginInfo) -> Self {
        // (the purple levels belong to the rework's servers: this connection's Config has not come yet)
        crate::item_render::set_rework_tooltips(false);
        RemoteGame {
                net,
                inter: Interaction::new(info.entity_id),
                info,
                ticks: 0,
                started: false,
                arrival_hold: 0,
                teleports: 0,
                entered: false,
                downloading_again: false,
                travelling: false,
                credits: false,
                health_initialized: false,
                vitals: (20.0, 20, 5.0),
                left: None,
                told_windows: false,
                close_screen: false,
                respawned: false,
                using: false,
                use_state: None,
                script_walk: 0,
                vehicle: None,
                horse_jump: super::horse_jump::HorseJump::default(),
                goto: None,
                stand: None,
                script_keys: None,
                script_sneak: false,
                settings_saves: crate::options::saves(),
        }
    }
}

impl Drop for RemoteGame {
    fn drop(&mut self) {
        crate::item_render::set_rework_tooltips(false);
    }
}

/// `MC_TRACE_BODY=1`: every tick of the body prints its position (the checks compare the fall during the terrain download).
fn trace_body() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_TRACE_BODY").is_some())
}

/// `MC_TRACE_HEALTH=1`: every write of the own body's health (packet 8, the synced data of packet 40, the status of packet 38) and
/// every hurt shake it starts (P7-7: a shake with no damage).
fn trace_health() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_TRACE_HEALTH").is_some())
}

/// The boxes of the entities that block building (`Entity.blocksBuilding`, not removed) on this client: the server's entities in the
/// table and the player's own body (`LocalClientPlayerEntity` is in the client world's list in vanilla, and a `LivingEntity`).
/// `FoodItem.startUsing`: `player.canEat(alwaysEdible)` (`(alwaysEdible || needsFood) && !abilities.invulnerable`, so never in
/// creative) starts the use for 32 ticks (`setItemInUse`); else nothing starts.
pub(super) fn food_use_timer(food_level: i32, invulnerable: bool, always_edible: bool) -> Option<i32> {
    ((always_edible || food_level < 20) && !invulnerable).then_some(32)
}

/// `handleAttachEntity`'s mount hint: `GameGui.setOverlayMessage(text, false)`, white (the record's overlay is the tinted one).
pub(super) const MOUNT_HINT_TINTED: bool = false;

/// `handleAttachEntity`: the hint is due when the player was on no vehicle (`var2.vehicle == null`) and the vehicle is one the client
/// has (`var3 != null`).
pub(super) fn mount_hint_due(first_mount: bool, vehicle_known: bool) -> bool {
    first_mount && vehicle_known
}

/// The items whose `startUsing` hands the client back another stack or one of another size (`ClientPlayerInteractionManager.useItem`
/// answers true for them, so `Minecraft.handleMouseClick` drops the hand): the kind of use, None for every other item (the same stack back).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AirUse {
    Bucket,
    LilyPad,
    Boat,
    Bottle,
    Armor,
    Map,
    /// A snowball, an egg, an ender pearl, an experience bottle, a splash potion: `stack.size--` outside creative (an ender pearl does
    /// nothing at all in creative), the entity only on a server.
    Throw,
}

pub(super) fn air_use(id: i32, metadata: i32) -> Option<AirUse> {
    Some(match id {
        325..=327 => AirUse::Bucket,
        111 => AirUse::LilyPad,
        333 => AirUse::Boat,
        374 => AirUse::Bottle,
        395 => AirUse::Map,
        332 | 344 | 368 | 384 => AirUse::Throw,
        373 if mc_core::potion::is_splash(metadata) => AirUse::Throw,
        _ if mc_core::world::mining::armor_item(id).is_some() => AirUse::Armor,
        _ => return None,
    })
}

/// `SnowballItem` / `EggItem` / `ExperienceBottleItem` / splash `PotionItem` / `EnderPearlItem.startUsing` on the client's world: one fewer
/// outside creative (an ender pearl returns first in creative), the sound of `playSound(player, ...)` is silent here but its pitch draws
/// the static `Item.random`, and no entity is added (`world.isMultiplayer`). True when the stack changed.
pub(super) fn throw_item(w: &mut World, b: &mut mc_core::entity::PlayerEntity, id: i32) -> bool {
    let creative = b.abilities.creative_mode;
    if id == 368 && creative {
        return false;
    }
    if !creative {
        let sel = b.selected_slot as usize;
        if let Some(st) = b.inventory.items[sel].as_mut() {
            st.size -= 1;
            if st.size <= 0 {
                b.inventory.items[sel] = None;
            }
        }
    }
    if let Some(r) = w.item_random.as_ref() {
        r.next_float();
    }
    !creative
}

/// `Minecraft.rightClickMouse`: `onItemUsed` (the hand drops) only when `useItem` answers true, which needs `startUsing` to hand back
/// another stack. `FoodItem.startUsing` hands back the same one, so eating does not drop the hand.
pub(super) fn in_air_use_drops_hand(bump: bool, food: bool) -> bool {
    bump && !food
}

pub(super) fn blocking_boxes(net: &Remote, own: Option<&mc_core::entity::PlayerEntity>) -> Vec<mc_core::entity::Aabb> {
    let mut out: Vec<mc_core::entity::Aabb> = net.entities.map.values().filter(|e| !e.entity.base().removed && e.entity.blocks_building()).map(|e| e.entity.base().shape).collect();
    if let Some(b) = own {
        if !b.base.removed {
            out.push(b.base.shape);
        }
    }
    out
}

/// `ClientPlayerInteractionManager.useBlock` after the block's own `use` (`block_uses`): a held `BlockItem` asks `onPlace` and, if the
/// cell refuses it, nothing is sent (false: the caller goes on to `useItem`); otherwise the click is sent (true). `at` is the clicked
/// block and face. An item below 256 that the port cannot place (`is_placeable_item`) is not asked: its click is sent, as before.
#[allow(clippy::too_many_arguments)]
pub(super) fn click_block(
    inter: &mut Interaction,
    net: &mut Remote,
    world: &mut World,
    own: Option<&mc_core::entity::PlayerEntity>,
    slot: i32,
    held: &Option<ItemStack>,
    block_uses: bool,
    at: (i32, i32, i32, usize),
    cursor: (f32, f32, f32),
) -> bool {
    // (`updateSelectedHotbarSlot` comes first: the slot is told even when the click is refused)
    inter.update_slot(net, slot);
    if !block_uses {
        if let Some(s) = held.as_ref().filter(|s| (1..256).contains(&s.id) && mc_core::world::mining::is_placeable_item(s.id)) {
            let others = blocking_boxes(net, own);
            if crate::flight::enabled() {
                let cell = (at.0 + [0, 0, 0, 0, -1, 1][at.3.min(5)], at.1 + [-1, 1, 0, 0, 0, 0][at.3.min(5)], at.2 + [0, 0, -1, 1, 0, 0][at.3.min(5)]);
                // (the shape `onPlace` tests the cell with: a fence's, slab's or stair's are the bounds the last trace / collision / render left)
                let shape = world.collision_shape(s.id, cell.0, cell.1, cell.2).map(|b| format!("{:.3},{:.3},{:.3}..{:.3},{:.3},{:.3}", b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z));
                crate::flight::event("place-check", format_args!("item {} at {:?} cell {:?} shape {:?} against {} entity boxes (own included: {})", s.id, at, cell, shape, others.len(), own.is_some()));
            }
            if !world.client_block_item_on_place(s, at.0, at.1, at.2, at.3 as i32, &others) {
                return false;
            }
        }
    }
    inter.use_block(net, slot, held, at.0, at.1, at.2, at.3, cursor);
    true
}

/// The boxes of the hanging entities (paintings, item frames, lead knots) the server told this client about: `DecorationEntity.canSurvive`
/// asks `getEntities(this, box)` for another `DecorationEntity` in the way.
pub(super) fn hanging_boxes(net: &Remote) -> Vec<mc_core::entity::Aabb> {
    net.entities.map.values().filter(|e| !e.entity.base().removed && matches!(e.entity, mc_core::entity::Entity::Hanging(_))).map(|e| e.entity.base().shape).collect()
}

/// The shapes of the entities the server told this client about, with `hasCollision()` (`BoatItem.startUsing` looks for one around the eyes,
/// and the new boat's box is tested against every entity's shape).
pub(super) fn entity_shapes(net: &Remote) -> Vec<(mc_core::entity::Aabb, bool)> {
    net.entities.map.values().filter(|e| !e.entity.base().removed).map(|e| (e.entity.base().shape, e.entity.has_collision())).collect()
}

/// `Minecraft.handleMouseClick` after `useBlock`: `if (stack.size == 0) slot = null; else if (stack.size != sizeBefore || creative)
/// itemInHandRenderer.onBlockUsed()` - whether the hand drops. (`size_after`: the stack's size once `useBlock` is done; a creative
/// player's is restored to the size before.)
pub(super) fn block_click_hand(size_before: i32, size_after: i32, creative: bool) -> bool {
    size_after != 0 && (size_after != size_before || creative)
}

/// What one right click on a block sent: `took` - `useBlock` returned true (the swing; no in-air use); `sent` - the block click went
/// out; `air` - `useItem` sent the in-air use (packet 15 with -1) here; `used` - the held stack as the client's own `useOn` left it
/// (a placed block item: one less), for the caller to put in the hand.
#[derive(Debug, Default)]
pub(super) struct RightClick {
    pub took: bool,
    #[allow(dead_code)] // (read by the tests)
    pub sent: bool,
    pub air: bool,
    pub used: Option<ItemStack>,
}

/// `Minecraft.handleMouseClick(1)` on a block (not air): `useBlock` (`click_block`: the click, unless `onPlace` refuses it), which
/// returns true when the block's `use` took the click or the click went out and the held item's client `useOn` took it (a `BlockItem`
/// the port cannot ask is taken as used, as before); when it did not and something is held, `useItem` follows with the in-air use.
#[allow(clippy::too_many_arguments)]
pub(super) fn right_click_block(
    inter: &mut Interaction,
    net: &mut Remote,
    world: &mut World,
    own: Option<&mut mc_core::entity::PlayerEntity>,
    slot: i32,
    held: &Option<ItemStack>,
    block_uses: bool,
    at: (i32, i32, i32, usize),
    cursor: (f32, f32, f32),
) -> RightClick {
    // (MC_TRACE_P86_BOUNDS: the bounds of some stairs / slabs / fences when the click starts, as the original's `USE` line logs them)
    let bounds0 = if std::env::var_os("MC_TRACE_P86_BOUNDS").is_some() {
        [67, 44, 85, 53, 126]
            .map(|id| {
                let s = world.block_bounds.get(&id).unwrap_or_else(|| mc_core::block::by_id(id).map_or([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], |b| b.shape));
                format!("{id}[{:?},{:?},{:?},{:?},{:?},{:?}]", s[0], s[1], s[2], s[3], s[4], s[5])
            })
            .join(";")
    } else {
        String::new()
    };
    let own_box_text = own.as_deref().filter(|_| crate::flight::enabled()).map(|b| {
        let s = &b.base.shape;
        format!("{:.4},{:.4},{:.4}..{:.4},{:.4},{:.4}", s.min_x, s.min_y, s.min_z, s.max_x, s.max_y, s.max_z)
    });
    let sent = click_block(inter, net, world, own.as_deref(), slot, held, block_uses, at, cursor);
    // `useBlock` after the packet: `item.useOn(player, world, x, y, z, face, ...)` on the client's own world, so a placed block is there
    // (and one less in the hand) at once; the server's answer comes later and says the same. The player is ignored by `canPlace`
    // (`onPlace` already refused a cell with the player in it), the other entities count.
    // (`ItemStack.useOn` for every item: a block item places its block, a door / seed / dust / flint and steel / skull ... does what it does on a
    // server, and the items that leave it to the server answer true or false as their `isMultiplayer` test says: `Item.useOn` is false for the rest)
    let mut used = None;
    let mut predicted = None;
    if let (true, false, Some(s), Some(body)) = (sent, block_uses, held.as_ref().filter(|s| s.id >= 256 || (1..256).contains(&s.id) && mc_core::world::mining::is_placeable_item(s.id)), own) {
        let others = blocking_boxes(net, None);
        let mut all = others.clone();
        all.push(body.base.shape);
        let hanging = hanging_boxes(net);
        let mut stack = s.clone();
        predicted = Some(world.client_item_use_on(body, &mut stack, at.0, at.1, at.2, at.3 as i32, cursor, &others, &all, &hanging));
        used = Some(stack);
    }
    if std::env::var_os("MC_TRACE_P86_BOUNDS").is_some() {
        eprintln!("[p86click] at={:?} cursor={:?} sent={sent} predicted={predicted:?} b={bounds0}", at, cursor);
    }
    // (the flight recorder: the click, what the client's own `useOn` made of it, and where the own box was)
    if crate::flight::enabled() {
        let (hx, hy, hz, hf) = at;
        let (ox, oy, oz) = (hx + [0, 0, 0, 0, -1, 1][hf.min(5)], hy + [-1, 1, 0, 0, 0, 0][hf.min(5)], hz + [0, 0, -1, 1, 0, 0][hf.min(5)]);
        let now = world.get_block(ox, oy, oz);
        let (id, size) = held.as_ref().map_or((0, 0), |s| (s.id, s.size));
        let body = own_box_text.as_deref().unwrap_or("-");
        crate::flight::event(
            "place",
            format_args!("click {hx},{hy},{hz} face {hf} held {id}x{size} block_uses {block_uses} sent {sent} predicted {predicted:?} cell {ox},{oy},{oz} now block {now} own box {body}"),
        );
    }
    // (a block the port cannot place, or no body to ask: the click is taken as used, as before)
    let took = block_uses || predicted.unwrap_or_else(|| held.as_ref().is_some_and(|s| sent && s.id < 256));
    let air = !took && held.is_some();
    if air {
        inter.use_item(net, slot, held);
    }
    RightClick { took, sent, air, used }
}

/// What the keys make of a rider's input fields: `KeyboardInput.tick` (the sneaking key scales both by 0.3), then `LivingEntity.mobTick`'s
/// `sidewaysSpeed *= 0.98F; forwardSpeed *= 0.98F`. `LocalClientPlayerEntity.tick` sends the fields after the tick's `mobTick`
/// (`PlayerInputPacket(sidewaysSpeed, forwardSpeed, ...)`), so a vehicle (the server's horse, the client's boat) reads these
/// numbers, not the keys'. Returns `(sideways, forward)`.
pub(super) fn ride_input(keys: &WalkKeys) -> (f32, f32) {
    let mut forward = (keys.forward as i32 - keys.back as i32) as f32;
    let mut sideways = (keys.left as i32 - keys.right as i32) as f32;
    if keys.sneak {
        forward = (forward as f64 * 0.3) as f32;
        sideways = (sideways as f64 * 0.3) as f32;
    }
    (sideways * 0.98f32, forward * 0.98f32)
}

/// The part of `LocalClientPlayerEntity.tick` for a player that rides (`isRiding()`): its tick (the horse jump of `tickMovement`), the
/// vehicle puts it on its seat (`rideTick`), and only the angles and the input go out. False (and the body's `vehicle` cleared) when the
/// vehicle is not among the entities the server told about.
pub(super) fn tick_riding(r: &mut RemoteGame, w: &mut World, b: &mut PlayerEntity, keys: &WalkKeys, yaw: f32, pitch: f32) -> bool {
    // (`Entity.vehicle` of the body: the model sits, the body follows a living vehicle's, the HUD shows its health or the jump bar)
    b.base.vehicle = None;
    let Some(vid) = r.vehicle else { return false };
    let Some(e) = r.net.entities.map.get(&vid) else { return false };
    b.base.vehicle = Some(vid as u64);
    let on_horse = e.kind == "horse";
    // `vehicle.updateRiderPositon()` of the vehicle it is (a boat sits aside, a pig's back is higher than a cart's floor)
    let seat = w.vehicle_rider_position(&e.entity, &b.base, true, false);
    let before = (b.base.x, b.base.y, b.base.z);
    super::third_person::seat_rider(b, seat, yaw, pitch);
    // `PlayerEntity.tickRidingRelatedStats(x - x0, y - y0, z - z0)`: the distance ridden (local statistics; the kilometre achievement is the server's)
    let (dx, dy, dz) = (b.base.x - before.0, b.base.y - before.1, b.base.z - before.2);
    let cm = (mc_core::math_helper::sqrt_d(dx * dx + dy * dy + dz * dz) * 100.0f32 + 0.5f32).floor() as i32;
    if cm > 0 {
        match e.kind.as_str() {
            "minecart" => b.local_stat(mc_core::stats::CM_MINECART, cm),
            "boat" => b.local_stat(mc_core::stats::CM_SAILED, cm),
            "pig" => b.local_stat(mc_core::stats::CM_PIG, cm),
            // `bp_more_stats`: the horse has a distance of its own in modern Minecraft
            "horse" if w.backports.is(mc_backports::Feature::MoreStats) => b.local_stat(mc_core::bp_ext::stats::CM_HORSE, cm),
            _ => {}
        }
    }
    super::third_person::rider_body_on(b, &e.entity);
    b.base.velocity_x = 0.0;
    b.base.velocity_y = 0.0;
    b.base.velocity_z = 0.0;
    // `InputClientPlayerEntity.tickMovement`'s horse jump (inside `tick`, before the input packets): the release of the key
    // sends `PlayerMovementActionPacket(6, power)`
    if let Some(power) = r.horse_jump.tick(on_horse, keys.jump) {
        let id = r.info.entity_id;
        r.net.send(&mc_net::packets_gen::PlayerMovementAction { id, action: 6, data: power });
    }
    let (sideways, forward) = ride_input(keys);
    r.net.entities.local_ride = Some((forward, yaw));
    r.net.entities.local_ride_side = sideways;
    r.net.send_ride(yaw, pitch, b.base.on_ground, sideways, forward, keys.jump, keys.sneak);
    true
}

/// The `ClientWorld` of a login: `new ClientWorld(handler, settings, dimension, difficulty)` with the spawn point at (8, 64, 8).
/// What the chunk renderer (and every `addCollisions`) leaves in the shared `Block` objects of the blocks that set their bounds apart from the
/// constructor's: `BrewingStandBlock.resetShape()` ends both `tesselateBrewingStand` and `addCollisions`, so a stand a player can click has the
/// base plate (0.125 high) as its bounds - the ray passes over it to the floor behind (the original's pick, INTERACT-AUDIT `hand_brewing`).
pub fn renderer_shapes(w: &mut World) {
    w.block_bounds.insert(117, [0.0, 0.0, 0.0, 1.0, 0.125, 1.0]);
}

pub fn client_world(info: &LoginInfo) -> World {
    let mut w = World::new(info.dimension != -1 && info.dimension != 1);
    // (the client relight's overlay belongs to one world: a login or a dimension change starts it over)
    crate::client_light::reset(w.has_sky_light);
    w.dimension = info.dimension;
    // (`ClientWorld.getData().getGeneratorType()`: the login packet's, shared by the dimensions)
    w.generator_flat = info.generator == "flat";
    w.difficulty = info.difficulty;
    w.spawn_point = (8, 64, 8);
    w.log_changes = false;
    w.empty_for_missing = true;
    w.is_multiplayer = true;
    // the extension `modern-trapdoors`: predicted only when the server announces it (`MCRS|Ext`, `Remote::ext_message`); vanilla until then
    w.modern_trapdoors = false;
    // the backports (BP-1): predicted only when the server announces them (`MCRS|Ext` v2); vanilla until then
    w.backports = mc_backports::Backports::none();
    // the static `Item.random` (the pitch of flint and steel's sound): unseeded in vanilla
    w.item_random = Some(mc_jvm::JavaRandom::new(crate::clock_seed()));
    // the renderer follows the changes the packets make: a world made at a dimension change needs it as much as the first (without
    // it the blocks changed in the Nether or the End were stored and never meshed)
    w.track_dirty = true;
    renderer_shapes(&mut w);
    w
}

/// The world a dimension change makes: [`client_world`] with the `modern-trapdoors` switch the server announced at the login
/// (`Remote::modern_trapdoors`) set again. The new world starts vanilla and the server does not announce the switch again on a respawn.
pub fn client_world_announced(info: &LoginInfo, modern_trapdoors: bool, backports: mc_backports::Backports) -> World {
    let mut w = client_world(info);
    w.modern_trapdoors = modern_trapdoors;
    w.backports = backports;
    w
}

/// What `Minecraft.setWorld(world)` does to the old world's leftovers when a respawn packet names another dimension: `soundEngine.playRecord(null)` and
/// `soundEngine.stop()` (a music disc and the minecart's rolling loops end) and `ParticleManager.setWorld` (all four layers empty). A respawn in the same
/// dimension never gets here.
fn old_world_leaves(particles: &mut crate::particles::ParticleManager) {
    crate::sound::world_changed();
    // (a disc still downloading or waiting for a fallback must not start in the new world)
    crate::custom_disc::world_changed();
    particles.clear();
}

/// The world handed to `Game::new` for a login: empty (the chunks come as packets), seen from above the spawn point.
pub fn loaded_world(info: &LoginInfo, atlas: Arc<Atlas>, colors: Arc<Colormaps>, ao: i32, fancy: bool) -> LoadedWorld {
    LoadedWorld {
        chunks: Default::default(),
        camera: (8.0, 65.62, 8.0, 0.0, 0.0),
        hardcore: info.hardcore,
        notes: Vec::new(),
        meshes: Vec::new(),
        atlas: Some(atlas),
        ao,
        world: Some(crate::world_load::SendWorld(Box::new(client_world(info)))),
        colors: Some(colors),
        fancy,
        sky: crate::sky::SkyEnv::default(),
    }
}

/// `handleExplosion`: `player.velocity += packet.getPlayerVelocity()` (the packet's floats widened).
fn add_explosion_velocity(b: &mut PlayerEntity, v: (f32, f32, f32)) {
    b.base.velocity_x += v.0 as f64;
    b.base.velocity_y += v.1 as f64;
    b.base.velocity_z += v.2 as f64;
}

/// What the two velocity packets do to the local player's body: a blast (60) adds the packet's velocity, the server's own entity
/// velocity (28: what its body has after a blow or a blast) replaces the body's.
pub(crate) fn apply_velocity_event(b: &mut PlayerEntity, ev: &Event) {
    match ev {
        Event::OwnVelocity(vx, vy, vz) => (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z) = (*vx, *vy, *vz),
        Event::Explosion { velocity, .. } => add_explosion_velocity(b, *velocity),
        _ => {}
    }
}

/// The body of `minecraft.player`: made away from the real world (the chunks around the player may not be there yet) and put
/// where the first position packet says.
/// `handlePlayerXp`: the body's experience, and the level in the shared player too (`sync_levels` does nothing in a server game: the
/// enchanting table's and the anvil's screens read the level from the shared player, so the server's packet 43 has to set it - they
/// refused every survival click at level 0).
/// `new StatusEffectInstance(effect, duration, amplifier)` of packet 41, `setPermanent(packet.isPermanent())`: the duration 32767. (A later
/// packet for the same effect combines into the instance and leaves the flag alone.)
fn effect_of_packet(effect: i32, duration: i32, amplifier: i32) -> mc_core::entity::EffectInstance {
    let mut inst = mc_core::entity::EffectInstance::new(effect, duration, amplifier);
    inst.permanent = duration == 32767;
    inst
}

fn mods_of(wire: &WireMods) -> mc_core::entity::ModList {
    // (`new AttributeModifier(id, "Unknown synced attribute modifier", value, operation)`)
    wire.iter().map(|&(amount, operation, id)| mc_core::entity::AttrMod { name: mc_jvm::JString::from("Unknown synced attribute modifier"), amount, operation, id }).collect::<Vec<_>>().into()
}

/// `ClientNetworkHandler.handleEntityAttributes` for the local player: each attribute the packet names gets the packet's base value and
/// exactly its modifiers (`setBase`, `clearModifiers`, `addModifier`). The movement speed's base is the walk speed again each tick
/// (`PlayerEntity.tickMovement`: `setBase(abilities.getWalkSpeed())`), so only its modifiers (the speed effects, the sprint) stay.
/// Attributes the body does not keep (the follow range, the knockback resistance) are not stored.
fn apply_attributes(body: &mut PlayerEntity, entries: &[WireAttribute]) {
    for (name, base, wire) in entries {
        let mods = mods_of(wire);
        match name.as_str() {
            "generic.movementSpeed" => {
                body.living.speed_mods = mods.into();
                body.living.speed_dirty = true;
            }
            "generic.maxHealth" => {
                body.living.max_health = mc_core::entity::attribute_value(*base, &mods) as f32;
                body.living.health_base = Some(*base);
                body.living.health_mods = mods.into();
            }
            "generic.attackDamage" => body.attack_mods = mods,
            _ => {}
        }
    }
}

fn apply_xp(body: Option<&mut PlayerEntity>, player: &SharedPlayer, progress: f32, total: i32, level: i32) {
    if let Some(b) = body {
        b.xp_progress = progress;
        b.xp = total;
        b.xp_level = level;
    }
    player.borrow_mut().xp_level = level;
}

/// `LocalClientPlayerEntity.damageTo` / `InputClientPlayerEntity.damageTo` (`handlePlayerHealth`, packet 8): the first one only sets
/// the health; a later one compares with `getHealth()` - a decrease is damage (the hurt shake, the red flash), an increase the
/// half invulnerability.
fn player_damage_to(b: &mut PlayerEntity, initialized: &mut bool, health: f32) {
    if trace_health() {
        eprintln!("[health] packet8 {} -> {health} (initialized {})", b.living.health, *initialized);
    }
    if !*initialized {
        b.living.health = health;
        *initialized = true;
        return;
    }
    let lost = b.living.health - health;
    if lost <= 0.0 {
        b.living.health = health;
        if lost < 0.0 {
            b.living.invulnerable_timer = 20 / 2;
        }
    } else {
        b.living.last_damage_taken = lost;
        b.living.invulnerable_timer = 20;
        b.living.health = health;
        b.living.damaged_timer = 10;
        b.living.damaged_time = 10;
        if trace_health() {
            eprintln!("[health] SHAKE lost {lost}");
        }
    }
}

/// `Entity.doEvent(2)` of the own player (`handleEntityEvent` 38 -> `LivingEntity.doEvent`): the hurt state - the walk animation, the
/// invulnerability (`invulnerableTicks`, which the heart flash reads), `damagedTimer = damagedTime = 10` (the camera tilt and the red
/// flash of the model) and `damagedSwingDir = 0`. The sound is the caller's (it needs the world), and `takeDamage(GENERIC, 0)` is
/// `LocalClientPlayerEntity.takeDamage`: nothing. The server sends this status first (`setEntityState` at the hit), before the
/// health of packets 8 and 40, so every damage shakes by it whatever the health packets then say.
fn player_hurt_status(b: &mut PlayerEntity) {
    b.living.walk_animation_speed = 1.5;
    b.living.invulnerable_timer = 20;
    b.living.damaged_timer = 10;
    b.living.damaged_time = 10;
    b.living.damaged_swing_dir = 0.0;
    if trace_health() {
        eprintln!("[health] status 2: SHAKE");
    }
}

/// The synced data of the own player's entity that `PlayerEntity` and `Entity` read on the client (`handleEntityData` 40 writes the
/// `DataWatcher`, the getters read it): the air (1) the bubbles show, the cape bit (16), the absorption (17) the hearts show and the
/// score (18) of the death screen.
pub fn own_synced_event(b: &mut PlayerEntity, ev: &Event) {
    match *ev {
        // (the server's count replaces the client's own: Respiration rolls differ between the two)
        Event::SelfAir(v) => b.living.breath = v,
        Event::SelfPlayerFlags(v) => b.player_flags = v,
        // (damage the server's absorption took shows in the hearts)
        Event::SelfAbsorption(v) => b.living.absorption = v,
        Event::SelfScore(v) => b.score = v,
        _ => {}
    }
}

/// The own player's health events as the client applies them, in the order they arrive: packet 8 (`handlePlayerHealth`: `damageTo`,
/// the food and the saturation), the synced health of packet 40 (silent) and the status 2 of packet 38 (the hurt state). One function
/// so a test replays a server's packet sequence through exactly what the game does.
pub fn own_health_event(b: &mut PlayerEntity, initialized: &mut bool, ev: &Event) {
    match *ev {
        Event::Health { health, food, saturation } => {
            player_damage_to(b, initialized, health);
            b.food_level = food;
            b.saturation = saturation;
        }
        Event::SelfHealthData(h) => {
            if trace_health() {
                eprintln!("[health] data {} -> {h}", b.living.health);
            }
            b.living.health = h;
        }
        Event::SelfStatus(2) => player_hurt_status(b),
        _ => {}
    }
}

pub fn make_remote_body(name: &str, creative: bool) -> Box<PlayerEntity> {
    let mut scratch = World::new(true);
    for cx in 0..2 {
        for cz in 0..2 {
            scratch.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    let mut b = survival::make_body(&mut scratch, name, (8, 64, 8), creative);
    b.living.client_fall = true;
    b
}

/// Whether the held attack button mines (`handleMouseDown`): a playing, living body of any mode but SPECTATOR (modern: a spectator touches nothing, so no
/// crack, no swing and no block break; the server drops the packets as well).
pub(super) fn button_holds_mining(playing: bool, orbit_blocked: bool, mouse_down: bool, dead: bool, spectator: bool) -> bool {
    playing && !orbit_blocked && mouse_down && !dead && !spectator
}

/// SPECTATOR: the fly speed after these wheel notches (`d` > 0 is a turn up: a fifth faster; down: a fifth slower), kept in 0.01 to 0.5.
pub(super) fn spectator_fly_speed(speed: f32, events: &[i32]) -> f32 {
    events.iter().fold(speed, |s, &d| (s * if d > 0 { 1.2f32 } else { 1.0 / 1.2 }).clamp(0.01, 0.5))
}

/// `WorldSettings.GameMode.apply(abilities)`.
fn apply_mode(b: &mut PlayerEntity, mode: i32) {
    // SPECTATOR (extension): the one mode the server sends that this body does not read off its abilities
    if mode == mc_core::entity::SPECTATOR {
        b.game_mode = mode;
        b.apply_game_mode();
        return;
    }
    b.base.no_clip = false;
    let creative = mode == 1;
    b.abilities.invulnerable = creative;
    b.abilities.allow_flying = creative;
    b.abilities.creative_mode = creative;
    if !creative {
        b.abilities.flying = false;
    }
    b.abilities.may_build = mode != 2;
    b.game_mode = mode;
}

impl Game {
    /// `Minecraft.setWorld` / `respawnPlayer`: `createPlayer(world)` (at the client world's spawn point, one block up: the
    /// `PlayerEntity` constructor) and `resetPos()` (nothing collides in a world without chunks). It ticks from now on, whatever
    /// the first position packet and the chunks say (`ClientChunkCache.hasChunk` is always true).
    fn new_remote_body(&mut self, mode: i32) {
        let creative = self.player.borrow().creative;
        let mut b = make_remote_body(&self.local_name, creative);
        apply_mode(&mut b, mode);
        let spawn = self.world.as_ref().map_or((8, 64, 8), |w| w.spawn_point);
        World::set_position_and_angles(&mut b.base, &mut b.living, spawn.0 as f64 + 0.5, (spawn.1 + 1) as f64, spawn.2 as f64 + 0.5, 0.0, 0.0);
        b.base.velocity_x = 0.0;
        b.base.velocity_y = 0.0;
        b.base.velocity_z = 0.0;
        self.pos = (b.base.x, b.base.y, b.base.z);
        self.prev = self.pos;
        self.yaw = 0.0;
        self.pitch = 0.0;
        // (the body counts its local statistics for `Minecraft.stats`)
        b.local_stats = Some(Vec::new());
        self.body = Some(b);
    }

    /// SPECTATOR (the extension `spectator-mode`): the body is in game mode 3 (flies always, through blocks, touches nothing, no hotbar).
    pub fn is_spectator(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.is_spectator())
    }

    /// SPECTATOR: the wheel sets the fly speed instead of the hotbar slot (`d` > 0 is a turn up: faster). Between 0.01 and 0.5, a fifth
    /// per notch; the server resends the vanilla 0.05 with the next change of game mode.
    pub fn spectator_wheel(&mut self, events: &[i32]) {
        if let Some(b) = self.body.as_mut() {
            b.abilities.fly_speed = spectator_fly_speed(b.abilities.fly_speed, events);
        }
    }

    /// `LocalClientPlayerEntity.incrementStat` for what the tick counted: the body's local statistics (minutes played, distances, jumps),
    /// the drops of the menus (`player.dropItem(stack)`: the statistic is counted by the client too), and `InputClientPlayerEntity.tick`'s
    /// hint while the inventory was never opened.
    fn tick_client_stats(&mut self, ctx: &Ctx) {
        let creative = self.player.borrow().creative;
        let drops = std::mem::take(&mut self.player.borrow_mut().stat_drops);
        let local: Vec<(i32, i32)> = self.body.as_mut().and_then(|b| b.local_stats.as_mut()).map(std::mem::take).unwrap_or_default();
        // (the game mode: the body's, which also tells adventure from survival; creative alone when there is no body)
        let mode = self.body.as_ref().map_or(i32::from(creative), |b| b.game_mode);
        ctx.stats.borrow_mut().tick_player(mode, local, drops, ctx.time_ms());
    }

    /// `ClientNetworkHandler.handleLogin` for the game: the connection is the game's from now on.
    pub fn enter_remote(&mut self, net: Box<Remote>, info: LoginInfo) {
        let mode = info.game_mode;
        {
            let mut p = self.player.borrow_mut();
            p.inv = PlayerInventory::default();
            p.net = true;
            p.net_out.clear();
            p.open = None;
            p.window0_counter = 0;
            p.sort.reset_connection();
            p.creative = info.game_mode == 1;
            p.selected = 0;
        }
        // (an integrated server's world and this one are one JVM's: the block objects, and what the rays and the collisions left in them, are shared)
        if let (Some(b), Some(w)) = (net.shared_block_bounds(), self.world.as_mut()) {
            w.share_block_bounds(b);
        }
        if let Some(w) = self.world.as_mut() {
            renderer_shapes(w);
        }
        self.server_world = true;
        self.remote = Some(Box::new(RemoteGame::new(net, info)));
        // (a new connection: the new server's view distance is not known yet)
        self.served_radius = 0;
        #[cfg(feature = "perf-layer")]
        self.start_fill_gate();
        self.new_remote_body(mode);
    }

    /// `World.time` as the client counts it (`--do time`).
    pub fn script_time(&self) -> i64 {
        self.world.as_ref().map_or(-1, |w| w.time)
    }

    pub fn is_remote(&self) -> bool {
        self.remote.is_some()
    }

    /// VOICE: the other players of the server's world by entity id, with their names and heads (the voice engine places a voice at its speaker's head);
    /// `None` outside a game on a server.
    pub fn voice_places(&self) -> Option<std::collections::HashMap<i32, (String, [f32; 3])>> {
        let r = self.remote.as_ref()?;
        let mut m = std::collections::HashMap::new();
        for (id, e) in r.net.entities.map.iter() {
            if let mc_core::entity::Entity::Player(p) = &e.entity {
                if !p.base.removed {
                    m.insert(*id, (p.name.clone(), [p.base.x as f32, p.base.y as f32 + 1.62, p.base.z as f32]));
                }
            }
        }
        Some(m)
    }

    /// VOICE: what the voice module wants of the server game once a frame: the players' places, the names on the player list (without `own_name`) and the
    /// server's address; `None` outside a game on a server.
    pub fn voice_view(&self, own_name: &str) -> Option<crate::voice::WorldView> {
        let r = self.remote.as_ref()?;
        // (the entity walk only for a client that has a voice session: with voice off it is never done)
        let places = if crate::voice::net::has_session() { self.voice_places().unwrap_or_default() } else { Default::default() };
        let roster: Vec<String> = r.net.online.iter().map(|o| o.name.clone()).filter(|n| !n.eq_ignore_ascii_case(own_name)).collect();
        Some(crate::voice::WorldView { places, roster, server: format!("{}:{}", r.net.host, r.net.port).to_ascii_lowercase() })
    }

    /// `--walk N`: the player walks forward, jumping, for N ticks (a scripted run has no keyboard).
    pub fn script_walk(&mut self, ticks: i32) {
        if let Some(r) = self.remote.as_mut() {
            r.script_walk = ticks;
        }
    }

    /// Scripted runs: look in a direction.
    pub fn script_look(&mut self, yaw: f32, pitch: f32) {
        self.yaw = yaw;
        self.pitch = pitch;
    }

    /// Scripted runs: walk to the entity called `name`.
    pub fn script_goto(&mut self, name: &str) {
        if let Some(r) = self.remote.as_mut() {
            r.goto = Some(name.to_string());
        }
    }

    pub fn goto_active(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| r.goto.is_some() || r.stand.is_some())
    }

    /// Scripted runs (`blocks:x0,y0,z0,x1,y1,z1`, `untilair:x,y,z`): the block id and metadata of every cell of the box as hex pairs (x
    /// outermost, then y, then z), as the client's world has them.
    pub fn script_blocks(&self, b: [i32; 6]) -> String {
        let mut out = String::new();
        for x in b[0]..=b[3] {
            for y in b[1]..=b[4] {
                for z in b[2]..=b[5] {
                    let (id, meta) = self.block_at(x, y, z);
                    out.push_str(&format!("{:02x}{:02x}", id as u8, meta as u8));
                }
            }
        }
        out
    }

    /// Scripted runs: the block id the client's world has at the cell.
    pub fn script_block_id(&self, x: i32, y: i32, z: i32) -> i32 {
        self.block_at(x, y, z).0
    }

    /// Scripted runs (`resync`, the container audit's harness; not vanilla): a click on no slot that carries a stack the server will not
    /// agree with, so that it answers with the whole window and the cursor (`onMenuChanged`): what the client then shows is the server's
    /// own state. The client's confirmation of the refusal follows by itself.
    pub fn script_resync(&mut self) {
        let id = self.player.borrow_mut().script_resync();
        eprintln!("[client] resync: transaction {id}");
    }

    /// Scripted runs (`untilxp`): the experience total the body has.
    pub fn script_xp(&self) -> i32 {
        self.body.as_ref().map_or(0, |b| b.xp)
    }

    /// `--do state`: where the body is, its dimension, health, experience and the hotbar.
    pub fn script_state(&self) -> String {
        let hot: Vec<String> = {
            let p = self.player.borrow();
            (0..9).map(|i| p.inv.items[i].as_ref().map_or("-".to_string(), |s| format!("{}x{}", s.id, s.size))).collect()
        };
        let dim = self.world.as_ref().map_or(0, |w| w.dimension);
        let (health, xp) = self.body.as_ref().map_or((0.0, 0), |b| (b.living.health, b.xp_level));
        format!(
            "pos {:.3} {:.3} {:.3} yaw {:.1} pitch {:.1} dim {dim} health {health} xplevel {xp} creative {} hotbar [{}] selected {} sleeping {} stime {} box {:.2} burning {}",
            self.pos.0,
            self.pos.1 - 1.62,
            self.pos.2,
            self.yaw,
            self.pitch,
            self.player.borrow().creative,
            hot.join(" "),
            self.player.borrow().selected,
            self.sleeping(),
            self.sleeping_time(),
            self.body.as_ref().map_or(0.0, |b| b.base.height),
            self.body_on_fire()
        )
    }

    /// The `peers` step: `name x y z last_y h eye sleeping pos` of every other player in the client's entity table.
    pub fn script_peers(&self) -> String {
        let Some(r) = self.remote.as_ref() else { return String::new() };
        let mut out = Vec::new();
        for e in r.net.entities.map.values() {
            if let Entity::Player(p) = &e.entity {
                out.push(format!(
                    "{} {:.4} {:.4} {:.4} lasty {:.4} h {:.2} eye {:.2} sleeping {} bed {:?}",
                    p.name, p.base.x, p.base.y, p.base.z, p.living.last_y, p.base.height, p.base.eye_height, p.living.sleeping, p.sleeping_pos
                ));
            }
        }
        out.join(" | ")
    }

    /// `MC_PHASE_LOG` (P7-1): `dim chunks dirty compiled total portal started age x y z` of this frame - the client world's dimension and
    /// loaded columns, the sections still to mesh, the sections drawn (F3 `C:` numerator) and in the window, the portal time, whether the
    /// first position packet came, the game's age in ticks and the player's feet.
    pub fn phase_state(&self) -> String {
        let (dim, chunks) = self.world.as_ref().map_or((i32::MIN, 0), |w| (w.dimension, w.chunk_map().len()));
        let started = self.remote.as_ref().is_some_and(|r| r.started);
        format!(
            "{dim} {chunks} {} {} {} {:.3} {} {} {:.2} {:.2} {:.2}",
            self.mesh.len(),
            self.render_counts.compiled,
            self.render_counts.chunks,
            self.walk.portal_time,
            started as i32,
            self.age,
            self.pos.0,
            self.pos.1 - 1.62,
            self.pos.2
        )
    }

    /// Scripted runs: walk to the point (x, z).
    pub fn script_stand(&mut self, x: f64, z: f64) {
        if let Some(r) = self.remote.as_mut() {
            r.stand = Some((x, z));
        }
    }

    /// Scripted runs (`untildim:N`): the dimension of the client's world.
    pub fn script_dimension(&self) -> i32 {
        self.world.as_ref().map_or(i32::MIN, |w| w.dimension)
    }

    /// Scripted runs (`block:x,y,z`): the block the client's world has there, `id:metadata`, and whether the render chunk of it has been
    /// told of the changes (`dirty` is drained into the meshes every frame: it is empty unless nobody follows the world).
    pub fn script_block(&self, x: i32, y: i32, z: i32) -> String {
        let Some(w) = self.world.as_ref() else { return "no world".into() };
        let (id, meta) = w.chunk(x >> 4, z >> 4).map_or((-1, -1), |c| (c.get_block(x & 15, y, z & 15), c.get_metadata(x & 15, y, z & 15)));
        format!("{id}:{meta} dimension {} dirty-tracking {}", w.dimension, w.track_dirty)
    }

    /// Scripted runs: look at the middle of the first server entity called `name` (its box's middle height, as `isLookedAtBy` aims).
    pub fn script_lookat_entity(&mut self, name: &str) {
        let target = self.remote.as_ref().and_then(|r| {
            r.net.entities.map.values().find(|e| e.kind.eq_ignore_ascii_case(name) || e.name.eq_ignore_ascii_case(name)).map(|e| {
                let b = e.entity.base();
                (b.x, (b.shape.min_y + b.shape.max_y) / 2.0, b.z)
            })
        });
        if let Some((x, y, z)) = target {
            self.script_lookat(x, y, z);
        } else {
            eprintln!("[client] lookatent:{name}: no such entity");
        }
    }

    /// Scripted runs: look at the point (x, y, z) from the eyes.
    pub fn script_lookat(&mut self, x: f64, y: f64, z: f64) {
        let (dx, dy, dz) = (x - self.pos.0, y - self.pos.1, z - self.pos.2);
        let flat = (dx * dx + dz * dz).sqrt();
        self.yaw = (-dx.atan2(dz)).to_degrees() as f32;
        self.pitch = (-dy.atan2(flat)).to_degrees() as f32;
    }

    /// Scripted runs: the sneak key is held (or let go).
    pub fn script_sneak(&mut self, on: bool) {
        if let Some(r) = self.remote.as_mut() {
            r.script_sneak = on;
        }
    }

    /// `Minecraft.runTick`'s inventory key while the player rides a horse (`hasRidingInventory`): `openRidingInventory` asks the
    /// server for the horse's window (`PlayerMovementActionPacket(7)`) instead of opening the player's. False when not on a horse.
    pub fn riding_inventory(&mut self) -> bool {
        let Some(r) = self.remote.as_mut() else { return false };
        let Some(v) = r.vehicle else { return false };
        if !r.net.entities.map.get(&v).is_some_and(|e| e.kind == "horse") {
            return false;
        }
        let id = r.info.entity_id;
        r.net.send(&mc_net::packets_gen::PlayerMovementAction { id, action: 7, data: 0 });
        true
    }

    /// P8-6 harness (`pin:x,eyeY,z,yaw,pitch,ground`): the body is put there at once, still, as the original scene harness pins its player
    /// until the live ticks start; the next movement packet tells the server.
    /// Scripted runs (`untiltp:N`): position packets applied so far.
    pub fn script_teleports(&self) -> u32 {
        self.remote.as_ref().map_or(0, |r| r.teleports)
    }

    /// Scripted runs (`sndev:TYPE,X,Y,Z,DATA,GLOBAL,SEED`, SNDAUDIT): the world event of a packet 61, handled as `WorldRenderer.doEvent` /
    /// `doGlobalEvent` do, with the world's Random seeded first (the original's harness seeds `world.random` the same way).
    pub fn script_sound_event(&mut self, n: &[f64]) {
        let g = |i: usize| n.get(i).copied().unwrap_or(0.0);
        let (event, x, y, z, data) = (g(0) as i32, g(1) as i32, g(2) as i32, g(3) as i32, g(4) as i32);
        self.drop_random.set_seed(g(6) as i64);
        let heard = if g(5) != 0.0 { EntityEvent::GlobalEvent { event, x, y, z, data } } else { EntityEvent::WorldEvent { event, x, y, z, data, except: None } };
        let camera = self.pos;
        let rng = &self.drop_random;
        crate::sound::with(|e| super::audio::play_event(e, camera, &heard, rng));
    }

    pub fn script_pin(&mut self, x: f64, y: f64, z: f64, yaw: f32, pitch: f32, on_ground: bool) {
        let Some(b) = self.body.as_mut() else { return };
        World::update_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, pitch);
        b.base.velocity_x = 0.0;
        b.base.velocity_y = 0.0;
        b.base.velocity_z = 0.0;
        b.base.on_ground = on_ground;
        b.base.fall_distance = 0.0;
        self.pos = (b.base.x, b.base.y, b.base.z);
        self.prev = self.pos;
        self.yaw = b.base.yaw;
        self.pitch = b.living.pitch;
    }

    /// The flight recorder's line of this tick: the body, the keys, the prediction and dig state, the health (and a health change nothing
    /// else explained).
    fn flight_tick(&self, ctx: &Ctx, playing: bool, keys: &WalkKeys) {
        crate::flight::set_tick(self.age);
        let (Some(b), Some(r)) = (self.body.as_ref(), self.remote.as_ref()) else { return };
        let held = {
            let p = self.player.borrow();
            let sel = p.selected;
            p.selected_stack().map_or(format!("{sel}:-"), |s| format!("{sel}:{}x{}@{}", s.id, s.size, s.metadata))
        };
        let k = |on: bool, c: char| if on { c } else { '.' };
        let keytext: String = [k(keys.forward, 'F'), k(keys.back, 'B'), k(keys.left, 'L'), k(keys.right, 'R'), k(keys.jump, 'J'), k(keys.sneak, 'S'), k(keys.sprint, 'P')].iter().collect();
        let sh = &b.base.shape;
        crate::flight::tick_line(format_args!(
            "pos {} {} {} box {}..{} vel {} {} {} ground {} coll h{} v{} any{} yaw {} pitch {} sneak {} sprint {} held {held} keys {keytext} mouse {}{} play {playing} cd {} use {:?}/{} dig [{}] hp {} food {} tp {} started {}",
            b.base.x,
            b.base.y,
            b.base.z,
            sh.min_y,
            sh.max_y,
            b.base.velocity_x,
            b.base.velocity_y,
            b.base.velocity_z,
            b.base.on_ground as u8,
            b.base.colliding_horizontally as u8,
            b.base.colliding_vertically as u8,
            b.base.colliding as u8,
            b.base.yaw,
            b.living.pitch,
            b.base.sneaking as u8,
            b.base.sprinting as u8,
            if ctx.mouse_down { 'L' } else { '.' },
            if ctx.mouse_right { 'R' } else { '.' },
            self.use_key_cooldown,
            r.use_state,
            r.using as u8,
            r.inter.flight_state(),
            b.living.health,
            r.vitals.1,
            r.teleports,
            r.started as u8,
        ));
        if let Some(old) = crate::flight::health_seen(b.living.health) {
            crate::flight::event("health", format_args!("source: none seen (local change or another path): {old} -> {} hurt timers {}/{}", b.living.health, b.living.damaged_time, b.living.damaged_timer));
        }
    }

    /// `MC_TRACE_P86_BOUNDS=1` (P7-2): the bounds the shared block objects of some stairs, slabs and fences hold when a tick starts (the original logs the same
    /// as `pre=` of its `SIM` line), kept for this tick's `[p86]` line.
    pub fn p86_pre_tick(&mut self) {
        if !super::trace_p86() || std::env::var_os("MC_TRACE_P86_BOUNDS").is_none() {
            return;
        }
        let Some(w) = self.world.as_ref() else { return };
        let one = |id: i32| {
            let s = w.block_bounds.get(&id).unwrap_or_else(|| block::by_id(id).map_or([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], |b| b.shape));
            format!("{id}[{:?},{:?},{:?},{:?},{:?},{:?}]", s[0], s[1], s[2], s[3], s[4], s[5])
        };
        let line = [67, 44, 85, 53, 126].map(one).join(";");
        P86_PRE.with(|p| *p.borrow_mut() = line);
    }

    /// `MC_TRACE_P86`: the line of this tick (see `trace_p86`): the body's feet and speed, the client world's blocks in its column
    /// (`y:id/metadata` for y 3..=30) and the held stack.
    pub(super) fn p86_trace_line(&self) {
        let (Some(b), Some(w)) = (self.body.as_ref(), self.world.as_ref()) else { return };
        let (bx, bz) = (b.base.x.floor() as i32, b.base.z.floor() as i32);
        let mut col = String::new();
        for y in 3..=30 {
            let (id, meta) = self.block_at(bx, y, bz);
            if id != 0 {
                col.push_str(&format!("{y}:{id}/{meta},"));
            }
        }
        let (held, heldd) = {
            let p = self.player.borrow();
            let s = p.selected_stack();
            (s.map_or("-".to_string(), |s| format!("{}x{}", s.id, s.size)), s.map_or("-".to_string(), |s| s.metadata.to_string()))
        };
        let _ = w;
        // (P8-6b: the damage of the held stack and the cells of `MC_TRACE_P86_WATCH=x:y:z;x:y:z`, as `x:y:z=id/meta,`)
        let mut watch = String::new();
        if let Ok(cells) = std::env::var("MC_TRACE_P86_WATCH") {
            for c in cells.split(';').filter(|c| !c.trim().is_empty()) {
                let v: Vec<i32> = c.trim().split(':').filter_map(|n| n.parse().ok()).collect();
                if let [x, y, z] = v[..] {
                    let (id, meta) = self.block_at(x, y, z);
                    watch.push_str(&format!("{x}:{y}:{z}={id}/{meta},"));
                }
            }
        }
        let mut extra = String::new();
        if std::env::var_os("MC_TRACE_P86_BOUNDS").is_some() {
            let ct = self.target.map_or("none".to_string(), |t| format!("{}:{}:{}:{}:{:?}:{:?}:{:?}", t.x, t.y, t.z, t.face, t.fx, t.fy, t.fz));
            extra = format!(" ct={ct} pre={}", P86_PRE.with(|p| p.borrow().clone()));
        }
        // (MVAUDIT: the flags and counters the movement chain leaves, and the `sent*` memory of `sendMovement`; the original's `simMove`)
        let sent = self.remote.as_ref().map_or(String::new(), |r| r.net.sent_trace(b.base.on_ground));
        let mv = format!(
            "fd={} chz={} cvt={} spr={} snk={} inw={} wd={} dm={} web={} dts={} spt={} pjt={} spd={} sent={sent}",
            b.base.fall_distance, b.base.colliding_horizontally, b.base.colliding_vertically, b.base.sprinting, b.base.sneaking, b.living.in_water, b.base.walk_distance,
            b.base.distance_moved, b.base.in_cobweb, self.walk.double_tap_sprint_time, self.walk.sprint_timer, b.pressed_jump_twice_timer, World::walk_attribute(b)
        );
        eprintln!(
            "[p86] x={} y={} z={} minY={} ground={} vx={} vy={} vz={} yaw={} pitch={} col={col} held={held} heldd={heldd} watch={watch} handh={} swing={} jt={} dig={} {mv}{extra}",
            b.base.x, b.base.y, b.base.z, b.base.shape.min_y, b.base.on_ground, b.base.velocity_x, b.base.velocity_y, b.base.velocity_z, b.base.yaw, b.living.pitch,
            self.hand.height, b.living.attack_animation_progress, crate::sound::with(|e| e.trace_tick).unwrap_or(-1),
            self.remote.as_ref().map_or(String::new(), |r| r.inter.dig_trace())
        );
    }

    /// Scripted runs: hold keys (`f` forward, `b` back, `l`, `r`, `j` jump, `s` sneak) for `ticks`.
    pub fn script_keys(&mut self, keys: &str, ticks: i32) {
        let mut k = WalkKeys::default();
        for c in keys.chars() {
            match c {
                'f' => k.forward = true,
                'b' => k.back = true,
                'l' => k.left = true,
                'r' => k.right = true,
                'j' => k.jump = true,
                's' => k.sneak = true,
                _ => {}
            }
        }
        if let Some(r) = self.remote.as_mut() {
            r.script_keys = Some((k, ticks));
        }
    }

    pub fn script_keys_active(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| r.script_keys.is_some())
    }

    /// What a scripted run prints at `dump`: the player's window, the cursor, the open window and the entity table.
    pub fn remote_dump(&self) -> String {
        let fmt = |s: Option<&ItemStack>| s.map_or(String::new(), |s| format!("{}*{}@{}", s.id, s.size, s.metadata));
        let p = self.player.borrow();
        let w0: Vec<String> = (0..45).filter_map(|i| p.menu_slot(i).map(|s| format!("{i}={}", fmt(Some(s))))).collect();
        let open = p.open.as_ref().map(|o| {
            let n = o.menu.slots();
            let items: Vec<String> = (0..n).filter_map(|i| mc_core::menu::slot_of(&p.inv, &o.menu, i).map(|s| format!("{i}={}", fmt(Some(s))))).collect();
            format!(" open[{}/{:?}]={{{}}} data={:?}", o.network_id, crate::container_screens::Kind::of(&o.menu.kind), items.join(" "), o.furnace)
        });
        let ents = self.remote.as_ref().map_or(String::new(), |r| {
            r.net
                .entities
                .map
                .values()
                .map(|e| {
                    let b = e.entity.base();
                    let hp = match e.data.get(&6) {
                        Some(mc_net::packets::SyncedValue::Float(h)) => format!("#{h}"),
                        _ => String::new(),
                    };
                    format!("{}:{}@{:.2},{:.2},{:.2}{hp}", e.id, if e.name.is_empty() { &e.kind } else { &e.name }, b.x, b.y, b.z)
                })
                .collect::<Vec<_>>()
                .join(";")
        });
        let list = self.remote.as_ref().map_or(String::new(), |r| r.net.online.iter().map(|o| format!("{}:{}", o.name, o.ping)).collect::<Vec<_>>().join(";"));
        // the open trader menu's offers: payment(s) -> result, uses
        let offers = match p.open.as_ref().map(|o| &o.menu.kind) {
            Some(MenuKind::Trade(c)) => c
                .offers
                .iter()
                .map(|o| format!("{}+{}->{}:{}/{}", fmt(Some(&o.primary)), fmt(o.secondary.as_ref()), fmt(Some(&o.result)), o.uses, o.max_uses))
                .collect::<Vec<_>>()
                .join(";"),
            _ => String::new(),
        };
        // the animation fields the checks read: `id:field=value` (a chicken's wings, a squid's tentacles, a slime's stretch, what stands on
        // the ground, who holds a lead), the moving blocks of the pistons in the world
        let anim = self.remote.as_ref().map_or(String::new(), |r| {
            let mut v = Vec::new();
            for e in r.net.entities.map.values() {
                use mc_core::entity::Entity as En;
                match &e.entity {
                    En::PathMob(m) => {
                        let g = m.base.on_ground as i32;
                        match m.kind {
                            mc_core::entity::MobKind::Chicken => v.push(format!("{}:chicken;g={g};fs={:.3};fp={:.3};fl={:.3}", e.id, m.flap_speed, m.flap_progress, m.flapping)),
                            mc_core::entity::MobKind::Squid => v.push(format!("{}:squid;g={g};tr={:.3};bp={:.2};br={:.2};tm={:.3}", e.id, m.squid.tentacle_rotation, m.squid.body_pitch, m.squid.body_roll, m.squid.tentacle_movement)),
                            mc_core::entity::MobKind::Slime | mc_core::entity::MobKind::MagmaCube => v.push(format!("{}:slime;g={g};st={:.3};ts={:.3};sz={}", e.id, m.slime.stretch, m.slime.target_stretch, m.slime.size)),
                            mc_core::entity::MobKind::EnderDragon => {
                                let d = m.living.dragon.as_deref();
                                v.push(format!("{}:dragon;wing={:.3};seg={};crystal={}", e.id, d.map_or(0.0, |d| d.wing_position), d.map_or(-9, |d| d.latest_segment), d.and_then(|d| d.connected_crystal).map_or(-1, |c| c as i64)));
                            }
                            mc_core::entity::MobKind::Wither => {
                                let w = m.living.wither.as_deref();
                                v.push(format!("{}:wither;invul={};hy={:.1}", e.id, w.map_or(0, |w| w.invulnerability), w.map_or(0.0, |w| w.side_head_yaws[0])));
                            }
                            mc_core::entity::MobKind::Sheep => v.push(format!("{}:sheep;g={g};eat={};yaw={:.1};body={:.1};head={:.1}", e.id, m.eat_grass_timer, m.base.yaw, m.living.body_yaw, m.living.head_yaw)),
                            mc_core::entity::MobKind::Wolf => v.push(format!("{}:wolf;g={g};wet={};shaking={};shake={:.3};roll={:.3}", e.id, m.tame.wet as i32, m.tame.shaking as i32, m.tame.shake_progress, m.tame.head_roll)),
                            mc_core::entity::MobKind::Enderman => v.push(format!("{}:ender;angry={}", e.id, m.living.ender_angry as i32)),
                            _ if m.living.leashed => v.push(format!("{}:{:?};leash={}", e.id, m.kind, m.living.leash_holder.map_or(-1, |h| h as i64))),
                            _ => {}
                        }
                    }
                    En::FallingBlock(f) => v.push(format!("{}:falling;block={};meta={};ft={}", e.id, f.block, f.metadata, f.falling_ticks)),
                    En::EnderEye(_) => v.push(format!("{}:eye", e.id)),
                    En::Bat(b) => v.push(format!("{}:bat;roost={};y={:.3};vy={:.3}", e.id, b.roosting as i32, b.base.y, b.base.velocity_y)),
                    En::Minecart(m) => v.push(format!("{}:cart;shake={};dir={};damage={:.1}", e.id, m.damaged_timer, m.swing_direction, m.damage)),
                    En::Fireball(f) => v.push(format!("{}:fireball;small={};wither={};charged={}", e.id, f.small as i32, f.wither as i32, f.charged as i32)),
                    En::Crystal(c) => v.push(format!("{}:crystal;rt={}", e.id, c.render_ticks)),
                    En::Hanging(_) => v.push(format!("{}:hanging;{}", e.id, e.kind)),
                    _ => {}
                }
            }
            v.join("|")
        });
        let moving = self.world.as_ref().map_or(0, |w| w.moving_list.len());
        format!(
            "w0={{{}}} cursor={} sel={}{} health={} pos={:.2},{:.2},{:.2} ride={} entities=[{}] list=[{}] offers=[{}] xp={}/{} using={}/{} particles={} crits={} arrows=[{}] moving={} anim={{{}}} fx=[{}] spd={:.4} ench={:?} signs=[{}]",
            w0.join(" "),
            fmt(p.inv.cursor.as_ref()),
            p.selected,
            open.unwrap_or_default(),
            self.body.as_ref().map_or(0.0, |b| b.living.health),
            self.pos.0,
            self.pos.1,
            self.pos.2,
            self.remote.as_ref().and_then(|r| r.vehicle).unwrap_or(-1),
            ents,
            list,
            offers,
            self.body.as_ref().map_or(0, |b| b.xp),
            self.body.as_ref().map_or(0, |b| b.xp_level),
            self.body.as_ref().and_then(|b| b.item_in_use).map_or(-1, |s| s as i32),
            self.body.as_ref().map_or(0, |b| b.item_use_timer),
            format!("{:?}", self.particles.counts()).replace(" ", ""),
            self.particles.crit_count(),
            self.remote.as_ref().map_or(String::new(), |r| {
                r.net
                    .entities
                    .map
                    .values()
                    .filter_map(|e| match &e.entity {
                        Entity::Arrow(a) => Some(format!("{}:{}:{}", e.id, a.critical as i32, a.in_ground as i32)),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(";")
            }),
            moving,
            anim,
            self.body.as_ref().map_or(String::new(), |b| b.living.effects.values().map(|e| format!("{}:{}:{}", e.id, e.amplifier, e.duration)).collect::<Vec<_>>().join(";")),
            self.body.as_ref().map_or(0.0, |b| World::walk_attribute(b)),
            p.open.as_ref().map_or([0; 3], |o| o.menu.enchant.costs),
            self.sign_dump()
        )
    }

    /// The live particles by kind (a debug line of the scripted `dump`).
    pub fn particle_kinds(&self) -> String {
        self.particles.kind_histogram()
    }

    /// The first position packet came: the screen of the download closes.
    pub fn take_remote_entered(&mut self) -> bool {
        self.remote.as_mut().is_some_and(|r| std::mem::take(&mut r.entered))
    }

    /// The server closed the window: the open screen closes (`openScreen(null)`).
    pub fn take_remote_close(&mut self) -> bool {
        self.remote.as_mut().is_some_and(|r| std::mem::take(&mut r.close_screen))
    }

    /// A respawn packet made the player again: the open death screen closes (`respawnPlayer`'s `openScreen(null)`).
    pub fn take_remote_respawned(&mut self) -> bool {
        self.remote.as_mut().is_some_and(|r| std::mem::take(&mut r.respawned))
    }

    /// The server sent game event 4: `openScreen(new CreditsScreen())`.
    pub fn take_remote_credits(&mut self) -> bool {
        self.remote.as_mut().is_some_and(|r| std::mem::take(&mut r.credits))
    }

    /// A dimension change: the downloading screen opens again.
    pub fn take_downloading_again(&mut self) -> bool {
        self.remote.as_mut().is_some_and(|r| std::mem::take(&mut r.downloading_again))
    }

    /// The connection ended (kicked or lost).
    pub fn take_remote_failure(&mut self) -> Option<Failure> {
        self.remote.as_mut().and_then(|r| r.left.take())
    }

    /// The player stands in the world and has been for a few ticks (the scripted run sends its chat line then).
    pub fn remote_ready(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| r.started && r.net.chunks_loaded > 0) && self.age > 30
    }

    /// What a scripted run reports at its screenshot: the chunks and entities the server's packets made.
    pub fn remote_summary(&self) -> Option<String> {
        let r = self.remote.as_ref()?;
        let chunks = self.world.as_ref().map_or(0, |w| w.chunk_map().len());
        Some(format!(
            "chunks={chunks} entities={} players={} packets={} player={:.2},{:.2},{:.2} peers=[{}] ids={:?}",
            r.net.entities.map.len(),
            r.net.entities.map.values().filter(|e| e.kind == "player").count(),
            r.net.packets_in.values().sum::<u32>(),
            self.pos.0,
            self.pos.1,
            self.pos.2,
            r.net
                .entities
                .map
                .values()
                .filter(|e| e.kind == "player")
                .map(|e| format!("{}@{:.2},{:.2}", e.name, e.entity.base().x, e.entity.base().z))
                .collect::<Vec<_>>()
                .join(" "),
            r.net.packets_in
        ))
    }

    /// `Minecraft.tick`: `gameRenderer.pick(1.0F)` runs at the start of every tick, before the tick's mouse events, so a click uses the aim of that
    /// moment (the mouse has turned the view every frame since the last tick) and the position the last tick left. The port's `target` is found at the
    /// end of a tick, up to one tick of mouse movement older: a click made while the mouse was moving landed where the crosshair had been (P7-2).
    pub fn pick_for_clicks(&mut self) {
        if self.remote.is_some() && self.body.is_some() && !self.is_dead() {
            self.target = self.raycast();
            self.tick_pick = self.target;
        }
    }

    /// The same `pick(1.0F)` of a tick whose buttons did not change: its ray trace still leaves the shapes of the blocks it crosses in their
    /// shared bounds, and its hit is what the held left button works on this tick (`tick_pick`; `target`, for the use button, is found in the tick).
    pub fn pick_effect_at_tick_start(&mut self) {
        if self.remote.is_some() && self.body.is_some() && !self.is_dead() {
            self.tick_pick = self.raycast();
        }
    }

    /// What a flight recorder capture says of the game besides the timeline: the prediction and dig state, the body, the vitals.
    pub fn flight_summary(&self) -> Option<String> {
        let r = self.remote.as_ref()?;
        let b = self.body.as_ref();
        Some(format!(
            "client state: dig [{}]; use_state {:?}, using {}, use_key_cooldown {}; teleports {}; started {}; vitals (health, food, saturation) {:?}; body {:?}; target {:?}; screens open for the game: {}",
            r.inter.flight_state(),
            r.use_state,
            r.using,
            self.use_key_cooldown,
            r.teleports,
            r.started,
            r.vitals,
            b.map(|b| (b.base.x, b.base.y, b.base.z, b.base.shape.min_y, b.base.shape.max_y, b.base.on_ground)),
            self.target.map(|t| (t.x, t.y, t.z, t.face)),
            r.close_screen,
        ))
    }

    /// The lines the debug screen adds for a server game.
    pub(super) fn remote_debug_lines(&self) -> Vec<String> {
        let Some(r) = self.remote.as_ref() else { return Vec::new() };
        vec![format!(
            "Server: {}:{}  entity {}  chunks received: {}  entities: {}  in {} / out {} bytes",
            r.net.host,
            r.net.port,
            r.info.entity_id,
            r.net.chunks_loaded,
            r.net.entities.map.len(),
            r.net.bytes_received(),
            r.net.bytes_sent()
        )]
    }

    /// `DownloadingTerrainScreen.tick` of a paused game (the integrated server's: the screen pauses it, as every screen that does not
    /// say otherwise): the keep-alive every 20 ticks, and the network handler, which reads the packets and applies them. The world and
    /// the body do not tick (`Minecraft.tick`: `if (!paused)`).
    pub fn tick_remote_network(&mut self, ctx: &Ctx) {
        let Some(mut r) = self.remote.take() else { return };
        if !r.started {
            r.ticks += 1;
            if r.ticks % 20 == 0 {
                r.net.send(&KeepAlive { timeMillis: 0 });
            }
        }
        let Some(world) = self.world.take() else {
            self.remote = Some(r);
            return;
        };
        let (world, events) = self.remote_net_tick(ctx, &mut r, world);
        self.world = Some(world);
        for e in events {
            self.remote_event(ctx, &mut r, e);
        }
        {
            let dimension = r.net.dimension();
            self.lod_tick(ctx, dimension, &mut r.net);
        }
        self.remote = Some(r);
    }

    /// LOD (L2, `lod_client`), once a tick: starts or ends the distant-terrain cache with the setting (checked once a second; it needs the Vulkan renderer), drops
    /// it when the dimension changed, and hands the chunks that are due to its workers. In a single-player world the save and the chunks fill the cache; on a
    /// server (LOD-SERVER-CACHE) the client says Hello on `MCRS|Lod`, and a server that answers fills the cache with sections it built (the client asks for
    /// the nodes its view needs), while one that does not leaves the client to build its own from the chunks it holds. Everything it costs this thread is a few
    /// snapshot copies and message routing; with `lod` off nothing runs.
    fn lod_tick(&mut self, ctx: &Ctx, dimension: i32, net: &mut Remote) {
        let t0 = std::time::Instant::now();
        self.lod_tick_inner(ctx, dimension, net);
        self.lod_ns += t0.elapsed().as_nanos() as u64;
        self.lod_ticks += 1;
    }

    fn lod_tick_inner(&mut self, ctx: &Ctx, dimension: i32, net: &mut Remote) {
        let _ = ctx;
        let server = self.lod_server.clone();
        if self.lod_site.is_none() && server.is_none() {
            return;
        }
        if self.lod.as_ref().is_some_and(|l| l.dimension() != dimension) {
            self.lod = None; // (its chunks left with the old world; it starts again below, from the new one's)
        }
        if self.lod_opening.as_ref().is_some_and(|o| o.dimension() != dimension) {
            self.lod_opening = None; // (the thread ends the cache it opens by itself)
        }
        // (SESSION-AUDIT 1115: the cache opens on a thread; the client starts on the tick it is there)
        if let Some(o) = self.lod_opening.as_mut() {
            match o.poll() {
                crate::lod_client::OpenPoll::Waiting => {}
                crate::lod_client::OpenPoll::Failed => self.lod_opening = None,
                crate::lod_client::OpenPoll::Ready(mut l) => {
                    self.lod_opening = None;
                    let p = crate::lod_cfg::params();
                    if let Some(w) = self.world.as_deref() {
                        l.adopt_world(w, std::time::Instant::now());
                    }
                    if let Some(site) = self.lod_site.as_ref() {
                        // (SEEDGEN-LOD: the save's seed and generator config, for the terrain nobody has seen)
                        l.set_seed_save(site.save_dir.clone());
                        l.set_seed_populate(p.seed_populate);
                        l.apply_seed(p.seed, p.seed_threads);
                    }
                    self.lod = Some(*l);
                }
            }
        }
        self.lod_age = self.lod_age.wrapping_add(1);
        // (the server's messages: capabilities, sections, answers)
        for data in net.take_lod_inbox() {
            if let Some(l) = self.lod.as_mut() {
                if let Some(c) = l.remote_message(&data) {
                    self.lod_caps = Some(c);
                }
            } else if let Some(mc_net::lod_channel::ToClient::Caps { world_uid, max_distance_chunks, top_level }) = mc_net::lod_channel::ToClient::decode(&data) {
                self.lod_caps = Some(crate::lod_remote::Caps { world_uid, max_distance_chunks, top_level });
            }
        }
        // (L4: the server's seed and generator config, for the terrain nobody has seen: a client of a server reads it; single player reads its save)
        if let Some(bytes) = net.take_gen_info() {
            let n = self.lod_gen.as_ref().map_or(1, |g| g.0 + 1);
            self.lod_gen = Some((n, std::sync::Arc::new(bytes)));
        }
        if self.lod_site.is_none() {
            if let (Some(l), Some((id, bytes))) = (self.lod.as_mut(), self.lod_gen.as_ref()) {
                l.offer_seed_wire(*id, bytes);
            }
        }
        if self.lod_age % 20 == 1 {
            let p = crate::lod_cfg::params();
            let covered = dimension == 0 || dimension == 1;
            if p.enabled && covered && crate::gfx_options::vulkan_running() {
                let mut reopen_lod = false;
                match (self.lod.as_mut(), self.lod_site.as_ref(), server.as_ref()) {
                    (None, _, _) if self.lod_opening.is_some() => {}
                    (Some(l), _, _) => {
                        let cap = l.server_cap();
                        l.apply_settings(p.distance_for(cap), p.cache_mb);
                        l.set_seed_populate(p.seed_populate);
                        l.apply_seed(p.seed, p.seed_threads);
                        // (the server's generator names another world than the one this client-built cache is kept for: the next check opens the new world's cache)
                        reopen_lod = l.needs_reopen();
                        // (the distance changed: the server is told, it may serve less)
                        if l.is_server_fed() && self.lod_hello.map(|h| h.1) != Some(p.distance_chunks) {
                            net.send_lod(crate::lod_remote::Session::hello(p.distance_chunks));
                            self.lod_hello = Some((std::time::Instant::now(), p.distance_chunks));
                        }
                    }
                    (None, Some(site), _) => {
                        let has_sky = self.world.as_ref().is_none_or(|w| w.has_sky_light);
                        // (a dimension LOD does not cover, or a cache that cannot be opened: no ingest, asked again next second only for the first)
                        self.lod_opening = crate::lod_client::LodClient::open(site, dimension, has_sky, p.distance_chunks, p.cache_mb);
                    }
                    (None, None, Some((game_dir, key))) => {
                        let now = std::time::Instant::now();
                        let has_sky = self.world.as_ref().is_none_or(|w| w.has_sky_light);
                        let hello_due = match self.lod_hello {
                            None => true,
                            Some((_, d)) => d != p.distance_chunks && self.lod_caps.is_some(),
                        };
                        if hello_due {
                            net.send_lod(crate::lod_remote::Session::hello(p.distance_chunks));
                            self.lod_hello = Some((now, p.distance_chunks));
                        }
                        let waited = self.lod_hello.is_some_and(|h| now.duration_since(h.0) >= crate::lod_remote::CAPS_WAIT);
                        if self.lod_caps.is_some() || waited {
                            let wipe = !self.lod_wiped;
                            let opening = match self.lod_caps {
                                Some(c) => crate::lod_client::LodClient::open_remote(crate::lod_client::RemoteStart {
                                    game_dir,
                                    server_key: key,
                                    world_key: &format!("{:016x}", c.world_uid),
                                    dimension,
                                    has_sky,
                                    distance_chunks: p.distance_for(Some(c.max_distance_chunks as u32)),
                                    cache_mb: p.cache_mb,
                                    caps: Some(c),
                                    wipe: false,
                                    seed_wire: None,
                                }),
                                None => crate::lod_client::LodClient::open_remote(crate::lod_client::RemoteStart {
                                    game_dir,
                                    server_key: key,
                                    world_key: "client-built",
                                    dimension,
                                    has_sky,
                                    distance_chunks: p.distance_chunks,
                                    cache_mb: p.cache_mb,
                                    caps: None,
                                    wipe,
                                    // (the world the server told: its client-built cache is kept per world, not wiped per connection)
                                    seed_wire: self.lod_gen.as_ref().map(|g| g.1.clone()),
                                }),
                            };
                            // (the client-built cache is started empty once per connection: a dimension round trip or LOD off and on keeps it)
                            if opening.is_some() && self.lod_caps.is_none() {
                                self.lod_wiped = true;
                            }
                            self.lod_opening = opening;
                        }
                    }
                    (None, None, None) => {}
                }
                if reopen_lod {
                    self.lod = None;
                    self.lod_opening = None;
                }
            } else {
                self.lod = None;
                self.lod_opening = None;
                self.lod_hello = None;
            }
        }
        let center = ((self.pos.0.floor() as i32) >> 4, (self.pos.2.floor() as i32) >> 4);
        if self.lod_age.is_multiple_of(200) && std::env::var_os("MC_LOD_LOG").is_some() {
            let p = crate::lod_cfg::params();
            eprintln!("[lod] age {} enabled {} ring {} n {} client {} world {}", self.lod_age, p.enabled, p.ring, p.ring_chunks, self.lod.is_some(), self.world.is_some());
        }
        // (P19-9: the window keys the drawing side's masks and plan follow, taken before the cache is borrowed)
        #[cfg(feature = "vulkan")]
        let (window_key, target_key) = (self.pass_key(ctx), self.lod_target_key(ctx));
        if let (Some(l), Some(w)) = (self.lod.as_mut(), self.world.as_deref()) {
            let now = std::time::Instant::now();
            // (GP-1 R1: the full detail ring's N, for the ingest's quiet times; the drawing side below takes it from the same words)
            let p = crate::lod_cfg::params();
            let ring_n = {
                (p.ring && cfg!(feature = "vulkan")).then_some(p.ring_chunks as i32)
            };
            l.set_ring(ring_n);
            l.tick(w, center, now);
            // (L3: the distant terrain is picked, meshed on workers and handed to the renderer's pass; this thread does hash-map bookkeeping)
            #[cfg(feature = "vulkan")]
            {
                let renderer = &self.renderer;
                let mesh = &self.mesh;
                l.draw_tick(crate::lod_draw::DrawArgs {
                    now,
                    dim: dimension as i8,
                    pos: self.pos,
                    yaw: self.yaw,
                    distance_chunks: p.distance_for(l.server_cap()),
                    quality_px: p.quality.pixels() as f64,
                    served_radius: self.served_radius,
                    window: renderer.window_chunks(),
                    window_count: render_world::chunk_count(window_key),
                    target_count: render_world::chunk_count(target_key),
                    ring_chunks: ring_n,
                    // (LOD-VERTICAL-HOLES: up to the highest section of any band: a tall world's peak over y 256 lies in the high band, whose sections arrive and
                    // compile after the core's; the core's top alone hid the distant terrain over a peak that was not drawn yet; LOD-HIGH-PENDING: and while
                    // the high band of a core that reaches y 255 has not arrived at all, the distant terrain stays: a column waits for what is coming)
                    meshed: &|cx, cz| renderer.column_meshed(cx, cz) && w.chunk(cx, cz).is_none_or(|c| !c.high_pending && mesh.column_compiled_to(cx, cz, c.highest_offset_all() >> 4)),
                    meshed_gen: renderer.meshed_generation(),
                    complete: &|cx, cz| w.chunk(cx, cz).is_some_and(|c| mesh.column_compiled_to(cx, cz, c.highest_section_offset() >> 4)),
                    compile_gen: mesh.compile_generation(),
                    mesh_epoch: renderer.mesh_epoch(),
                    chunk_biomes: &|cx, cz| w.chunk(cx, cz).map(mc_core::lod_vox::tint_biomes),
                    atlas: &self.atlas,
                    colors: &self.colors,
                    fancy: self.fancy,
                    smooth_lighting: self.ao != 0,
                    plants: p.plants,
                    fade_in: p.fade_in,
                    haze: p.haze,
                    fade_band: p.fade_band,
                });
            }
            for msg in l.remote_tick(now) {
                net.send_lod(msg);
            }
            #[cfg(feature = "vulkan")]
            l.seed_tick();
            // LOD-V2 V2-0: the refine progress every second (`lod_look_shots.py` reads the time until the detail is sharp from these lines)
            #[cfg(feature = "vulkan")]
            // (`MC_LOD_LOG=fine`: every other tick, for the time a zoom takes to be sharp)
            if self.lod_age.is_multiple_of(if std::env::var("MC_LOD_LOG").as_deref() == Ok("fine") { 2 } else { 20 }) && std::env::var_os("MC_LOD_LOG").is_some() {
                if let Some(line) = l.ttd_line(u64::from(self.lod_age)) {
                    eprintln!("{line}");
                }
            }
            if self.lod_age.is_multiple_of(600) && std::env::var_os("MC_LOD_LOG").is_some() {
                eprintln!("[lod] {:?}, {} chunk snapshots handed over ({} at the worker, {} dropped at the cap), {} waiting; frame thread {} us a tick over {} ticks", l.stats(), l.submitted, l.live_waiting(), l.dropped, l.waiting(), self.lod_ns / 1000 / self.lod_ticks.max(1), self.lod_ticks);
                if let Some(rs) = l.remote_stats() {
                    eprintln!("[lod] server: {rs:?}");
                }
                if let Some(ss) = l.seed_stats() {
                    eprintln!("[lod] seed: {ss:?}");
                }
                #[cfg(feature = "vulkan")]
                if let Some(line) = l.draw_line() {
                    eprintln!("[lod] {line}");
                }
            }
        }
    }

    /// The start of a frame: the main thread's time for putting chunks in the world starts again (1 ms; the screen of the first download takes more:
    /// nothing moves behind it).
    pub fn begin_remote_frame(&mut self) {
        // `chunk_apply_cap` on: the budget and the cap are a share of the frame (`apply_pace`: 1 ms / 64 columns at 500+ fps, more on a slow frame);
        // off: the fixed 1 ms of the port
        let on = crate::ext_options::chunk_apply_cap();
        let (paced, paced_cap) = if on { super::apply_pace::begin(std::time::Instant::now()) } else { (std::time::Duration::from_millis(1), u32::MAX) };
        let budget = if self.downloading_screen { paced.max(std::time::Duration::from_millis(8)) } else { paced };
        // a burst of arrivals (a teleport: hundreds of columns at once) is put in over a few frames; the download screen takes all it can
        let cap = if self.downloading_screen || !on { u32::MAX } else { paced_cap };
        if let Some(r) = self.remote.as_mut() {
            r.net.begin_frame(budget);
            r.net.set_chunk_cap(cap);
        }
    }

    /// Between two ticks of the frame: the chunk packets that wait at the head of the network queue go into the world, as far as the frame's
    /// time allows (see `Remote::pump_chunks`).
    pub fn pump_remote_chunks(&mut self, ctx: &Ctx) {
        let Some(mut r) = self.remote.take() else { return };
        let Some(mut world) = self.world.take() else {
            self.remote = Some(r);
            return;
        };
        let events = r.net.pump_chunks(&mut world);
        // (VOICE: the engine's messages and fallback frames go out every frame)
        r.net.voice_pump();
        self.world = Some(world);
        for e in events {
            self.remote_event(ctx, &mut r, e);
        }
        self.remote = Some(r);
    }

    /// `ClientNetworkHandler.tick` with the world switches of respawn packets: the packets are handled in order, and the ones after
    /// a respawn packet that changed the dimension go into the new world (`handlePlayerRespawn` made it on the spot) - the chunks of
    /// the new dimension that follow it in the same read must not land in the world that is being left.
    fn remote_net_tick(&mut self, ctx: &Ctx, r: &mut RemoteGame, mut world: Box<World>) -> (Box<World>, Vec<Event>) {
        let mut events = crate::frame_log::span("net_tick", || r.net.tick(&mut world));
        // (SRV-RD) our render distance to the server, and the far chunks that fell outside it dropped
        let center = ((self.pos.0.floor() as i32) >> 4, (self.pos.2.floor() as i32) >> 4);
        events.extend(r.net.far_tick(&mut world, center, ctx.options.render_distance_value()));
        while r.net.take_world_switch() {
            self.world = Some(world);
            for e in std::mem::take(&mut events) {
                self.remote_event(ctx, r, e);
            }
            world = self.world.take().expect("the world the respawn packet made");
            events = r.net.tick(&mut world);
        }
        (world, events)
    }

    /// The frame loop's keep-alive answers (`Remote::answer_keepalives`): between two ticks, so a reply does not wait for the next one.
    pub fn answer_keepalives(&mut self) {
        if let Some(r) = self.remote.as_mut() {
            r.net.answer_keepalives();
        }
    }

    /// What `ClientNetworkHandler` does in a client tick, then the player's own update (`LocalClientPlayerEntity.tick`).
    pub(super) fn tick_remote(&mut self, ctx: &Ctx, playing: bool, keys: &WalkKeys) {
        // `Minecraft.runTick`: the held left button (`handleMouseDown`) comes after the tick's clicks and before the world's tick (the player's
        // update and the connection). It works on the crosshair the tick began with (`gameRenderer.pick(1.0F)`): a click made earlier in the
        // same tick has not changed it, so the block that click broke is air by now and `tickBlockMining` starts mining that air; the next tick's
        // pick finds the block behind it (one instant block per tick, not two in the tick of the click)
        // (`ClientPlayerInteractionManager.tick` -> `updateSelectedHotbarSlot` came first, with the dig's packets after the slot's)
        let selected = self.player.borrow().selected as i32;
        if let Some(r) = self.remote.as_mut() {
            r.inter.update_slot(&mut r.net, selected);
        }
        // (ORBIT-CAM, not vanilla: no attacking, mining or using while the orbit view is on)
        let orbit = self.input_blocked();
        let holding = button_holds_mining(playing, orbit, ctx.mouse_down, self.is_dead(), self.is_spectator());
        // `handleMouseDown`: the button not held resets the cooldown; while it runs nothing else happens (not even the stop of a dig)
        if !holding {
            self.attack_cooldown = 0;
        }
        if self.attack_cooldown <= 0 {
            // (`handleMouseDown` works on a BLOCK crosshair target only: with a mob in front of the block the dig stops and nothing swings)
            let entity_ahead = holding && self.pick_remote_entity().is_some();
            match (holding && !entity_ahead, self.tick_pick) {
                (true, Some(h)) => {
                    let creative = self.player.borrow().creative;
                    self.remote_parts(|r, w, b| r.inter.tick(&mut r.net, w, b, creative, h.x, h.y, h.z, h.face));
                    self.adopt_selected_in_place();
                    self.swing_arm();
                    self.hit_particles(h);
                }
                _ => self.remote_stop_mining(),
            }
        }
        // (`Minecraft.runTick`: `if (attackCooldown > 0) attackCooldown--` comes before the next tick's clicks)
        if self.attack_cooldown > 0 {
            self.attack_cooldown -= 1;
        }
        let Some(mut r) = self.remote.take() else { return };
        ctx.stats.borrow_mut().creative = self.player.borrow().creative;
        ctx.chat.borrow_mut().ticks = self.player.borrow().gui_ticks;
        // the chat line sent and the Tab requests
        let (lines, tabs) = {
            let mut c = ctx.chat.borrow_mut();
            (std::mem::take(&mut c.outgoing), std::mem::take(&mut c.completions))
        };
        for l in lines {
            r.net.send_chat(&l);
        }
        for t in tabs {
            r.net.send(&CommandSuggestions { command: mc_net::JString::from(t.as_str()) });
        }
        // CMD-SUGGEST: the popup's requests, structured when the server has the channel, else packet 203's plain Tab request
        let (requests, via_channel) = {
            let mut c = ctx.chat.borrow_mut();
            c.suggest_server = r.net.suggest_server;
            (std::mem::take(&mut c.suggest_requests), r.net.suggest_server)
        };
        let looked_at = self.target.map(|h| (h.x, h.y, h.z));
        for q in requests {
            if via_channel {
                let data = mc_net::suggest_channel::encode_request(&mc_net::suggest_channel::Request { seq: q.seq, target: looked_at, line: q.line });
                r.net.send(&mc_net::packets::CustomPayload { channel: mc_net::JString::from(mc_net::suggest_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
            } else {
                r.net.send(&CommandSuggestions { command: mc_net::JString::from(q.line.as_str()) });
            }
        }
        // the clicks, closes and button presses of the menus (`clickSlot`, `closeMenu`, `clickMenuButton`) go out in order
        // (the sorting executor's clicks join the queue here, after the player's own of the tick)
        self.player.borrow_mut().sort_tick();
        let outs = std::mem::take(&mut self.player.borrow_mut().net_out);
        for o in outs {
            r.net.send_menu_out(o);
        }
        // PlayerInventory.tick: the pop animation of the stacks
        {
            let mut p = self.player.borrow_mut();
            for v in p.inv.pop.iter_mut() {
                if *v > 0 {
                    *v -= 1;
                }
            }
        }
        // ClientPlayerInteractionManager.tick -> updateSelectedHotbarSlot
        let selected = self.player.borrow().selected as i32;
        r.inter.update_slot(&mut r.net, selected);
        // `GameOptions.save()` ends with `syncClientSettings()` while a player exists: the options screens save on every Done / Back (the
        // difficulty of a single-player world, the chat visibility, the cape reach the server through this packet; one per tick here)
        let saves = crate::options::saves();
        if saves != r.settings_saves {
            r.settings_saves = saves;
            let s = crate::connect::client_settings(ctx);
            r.net.send_client_settings(&s);
        }
        // DownloadingTerrainScreen.tick: the keep-alive every 20 ticks until the first position packet
        if !r.started {
            r.ticks += 1;
            if r.ticks % 20 == 0 {
                r.net.send(&KeepAlive { timeMillis: 0 });
            }
        }
        // ClientWorld.tick: the weather, the clocks, then the connection
        let Some(mut world) = self.world.take() else {
            self.remote = Some(r);
            return;
        };
        // `Minecraft.tick` before `World.tickEntities`: `lightningCooldown--`, then the global entities tick first (a lightning bolt sets the
        // cooldown to 2 while it strikes, which flashes the sky)
        if world.lightning_cooldown > 0 {
            world.lightning_cooldown -= 1;
        }
        world.tick_global_entities();
        if world.has_sky_light {
            let wt = &mut world.weather;
            wt.prev_rain = wt.rain;
            wt.rain = if wt.raining { (wt.rain as f64 + 0.01) as f32 } else { (wt.rain as f64 - 0.01) as f32 };
            wt.rain = wt.rain.clamp(0.0, 1.0);
            wt.prev_thunder = wt.thunder;
            wt.thunder = if wt.thundering { (wt.thunder as f64 + 0.01) as f32 } else { (wt.thunder as f64 - 0.01) as f32 };
            wt.thunder = wt.thunder.clamp(0.0, 1.0);
        }
        world.time += 1;
        if world.game_rules.get_bool("doDaylightCycle") {
            world.day_time += 1;
        }
        // `MC_BENCH_SPEC` `daytime` / `clear` (LOD-V2 V2-0, the shot rig's deterministic sky; nothing without those keys)
        if let Some(sky) = crate::bench::sky() {
            if let Some(t) = sky.day_time {
                world.day_time = t;
            }
            if sky.clear {
                let wt = &mut world.weather;
                (wt.raining, wt.thundering, wt.rain, wt.prev_rain, wt.thunder, wt.prev_thunder) = (false, false, 0.0, 0.0, 0.0, 0.0);
            }
        }
        world.ambient_darkness = world.calculate_ambient_darkness(1.0);
        // (what the horse under the player reads of it, as the world's tick of the horse sees the rider: its angles of now)
        r.net.entities.own_look = Some((self.yaw, self.pitch));
        // `PlayerEntity.fishingBobber` of the local player: the first person hand shows the cast rod and the third person body a stick
        if let Some(b) = self.body.as_mut() {
            b.fish_hook = r.net.entities.own_hook;
        }
        // the block-entity phase of `World.tickEntities`: the moving blocks of the pistons
        crate::frame_log::span("t_blockents", || world.client_tick_block_entities());
        // `World.updateEntities` on the client: the items the server told about fall, slide and bounce on their own between its packets
        crate::frame_log::span("t_items", || r.net.entities.tick_items(&mut world));
        self.world = Some(world);
        // the player's update: the keys only while no screen is open (`Input.tick` after `unPressAllKeys`)
        let goto_keys = r.goto.clone().and_then(|name| {
            let target = r.net.entities.map.values().find(|e| e.name == name || e.kind == name).map(|e| {
                let b = e.entity.base();
                (b.x, (b.shape.min_y + b.shape.max_y) / 2.0, b.z)
            });
            let Some((tx, ty, tz)) = target else { return Some(WalkKeys::default()) };
            let (dx, dy, dz) = (tx - self.pos.0, ty - self.pos.1, tz - self.pos.2);
            let flat = (dx * dx + dz * dz).sqrt();
            self.yaw = (-dx.atan2(dz)).to_degrees() as f32;
            self.pitch = (-dy.atan2(flat)).to_degrees() as f32;
            if flat > 1.8 {
                Some(WalkKeys { forward: true, jump: true, ..WalkKeys::default() })
            } else {
                None
            }
        });
        if r.goto.is_some() && goto_keys.is_none() {
            r.goto = None;
        }
        let stand_keys = r.stand.and_then(|(tx, tz)| {
            let (dx, dz) = (tx - self.pos.0, tz - self.pos.2);
            if (dx * dx + dz * dz).sqrt() > 0.3 {
                self.yaw = (-dx.atan2(dz)).to_degrees() as f32;
                self.pitch = 0.0;
                Some(WalkKeys { forward: true, ..WalkKeys::default() })
            } else {
                None
            }
        });
        if r.stand.is_some() && stand_keys.is_none() {
            r.stand = None;
        }
        let keys = if let Some(k) = stand_keys {
            k
        } else if let Some(k) = goto_keys {
            k
        } else if let Some((k, n)) = r.script_keys.as_mut().map(|(k, n)| (*k, n)) {
            *n -= 1;
            if *n <= 0 {
                r.script_keys = None;
            }
            k
        } else if r.script_walk > 0 {
            r.script_walk -= 1;
            WalkKeys { forward: true, jump: true, ..WalkKeys::default() }
        } else if playing {
            *keys
        } else {
            WalkKeys::default()
        };
        let keys = WalkKeys { sneak: keys.sneak || r.script_sneak, ..keys };
        self.sneaking = keys.sneak;
        crate::frame_log::span("t_body", || self.tick_remote_body(&mut r, &keys));
        // `WorldRenderer.tick`: the old cracks expire
        r.inter.marks.tick();
        self.tick_client_stats(ctx);
        // `Minecraft.tick` runs the player's tick (`world.tickEntities`) BEFORE `ClientWorld.tick`, whose last steps are `networkHandler.tick()` (the packets that
        // came in while the client slept: a server correction, the echo of a sprint action, an attribute update) and `tickChunks`: what the server sent is seen by the
        // NEXT tick's player, one tick later than at the start of a tick (MVAUDIT: the sprint echoes of the original's integrated server)
        if let Some(world) = self.world.take() {
        let (mut world, events) = self.remote_net_tick(ctx, &mut r, world);
        // (`bp_boats`: the driven boat moves in the network phase after the body sat on it; the rider is drawn one tick behind it, as in 1.6.4)
        // ClientWorld.tick, after the connection: `tickChunks` - the light check near a random player and the border-light checks of
        // up to 10 ticking chunks (the players in list order: the own player first, the others by entity id)
        let mut players = vec![self.pos];
        players.extend(r.net.entities.map.iter().filter(|(id, _)| Some(**id) != r.net.entities.own_id).filter_map(|(_, e)| match &e.entity {
            Entity::Player(_) => {
                let b = e.entity.base();
                Some((b.x, b.y, b.z))
            }
            _ => None,
        }));
        crate::frame_log::span("t_chunks", || world.client_tick_chunks(&players));
        // (a spawner's `isNearPlayer` asks the same players)
        world.client_players = players;
            self.world = Some(world);
            crate::frame_log::span("t_events", || {
                for e in events {
                    let name = match &e {
                        Event::ChunkLoaded(..) | Event::ChunkUpdated(..) | Event::ChunkUnloaded(..) | Event::BandsLoaded(..) | Event::BiomesLoaded(..) => "ev_chunk",
                        Event::Sound { .. } | Event::Aux { .. } => "ev_sound",
                        Event::Particle { .. } => "ev_part",
                        _ => "ev_other",
                    };
                    crate::frame_log::span(name, || self.remote_event(ctx, &mut r, e));
                }
            });
        }
        // the target, and what the buttons do with it
        self.target = crate::frame_log::span("t_ray", || self.raycast());
        if self.use_key_cooldown > 0 {
            self.use_key_cooldown -= 1;
        }
        // LOD (the distant terrain's cache and drawing side): once a tick of a playing game too, not only of the downloading screen's network tick
        {
            let dimension = r.net.dimension();
            self.lod_tick(ctx, dimension, &mut r.net);
        }
        self.remote = Some(r);
        // (the use timer ran in the body's tick, and the server's status 9 may have finished the item)
        self.sync_use_to_body();
        // (SNDAUDIT: the right button is read at the end of this tick, which the original reads at the start of the next one: the sounds it makes are
        // stamped `b=1`, the harness counts them in the next tick)
        crate::sound::with(|e| e.trace_bias = 1);
        if playing && !orbit && ctx.mouse_right && self.use_key_cooldown == 0 && self.body.as_ref().is_some_and(|b| b.item_in_use.is_none()) && self.remote.as_ref().is_some_and(|r| r.use_state.is_none()) {
            self.use_item();
        }
        // `Minecraft.runTick`: the button released while an item is used: `stopUsingHand`
        if !ctx.mouse_right || orbit {
            let slot = self.player.borrow().selected as i32;
            let mut released = false;
            if let Some(r) = self.remote.as_mut() {
                if std::mem::take(&mut r.using) {
                    r.inter.stop_using(&mut r.net, slot);
                    released = true;
                }
            }
            if released {
                // `stopUsingHand`: `player.stopUsingItem()` after the packet, on the body that still holds the item in use (a released bow
                // wears and takes its arrow here too; one that wears out is heard by its own player)
                self.sync_use_to_body();
                self.with_body(|w, b| w.player_client_stop_using_item(b));
                self.adopt_selected_in_place();
            }
            if let Some(r) = self.remote.as_mut() {
                r.use_state = None;
            }
            self.sync_use_to_body();
        }
        crate::sound::with(|e| e.trace_bias = 0);
        if let Some(b) = self.body.as_ref() {
            self.player.borrow_mut().effects = b.living.effects.values().map(|e| (e.id, e.amplifier, e.duration, e.permanent)).collect();
        }
        // `Minecraft.tick`: the random displays around the player and the particles' ticks (the client's world makes no events here)
        if let Some(r) = self.remote.take() {
            crate::frame_log::span("t_emit", || self.fill_emit_boxes(&r));
            self.remote = Some(r);
        }
        let body = self.body.as_ref().map(|b| crate::particles::kinds::PlayerView { x: b.base.x, y: b.base.y, z: b.base.z, min_y: b.base.shape.min_y, velocity_y: b.base.velocity_y });
        if let Some(w) = self.world.as_mut() {
            crate::frame_log::span("t_part", || crate::particles::client_tick(&mut self.particles, w, &self.colors, self.pos, body));
        }
        // ATM-2 (not vanilla): the biome atmosphere's tick, after the vanilla particles' (its own random stream; idle and cheap while the master is off)
        self.atmos_tick();
        if super::trace_p86() {
            self.p86_trace_line();
        }
        if crate::flight::enabled() {
            self.flight_tick(ctx, playing, &keys);
        }
        self.remesh();
    }

    /// ATM-2 (not vanilla): one tick of the biome atmosphere's particles (`atmos_client.rs`). With `biome_atmosphere` off (the default) and nothing
    /// left from an earlier run it is a single comparison.
    fn atmos_tick(&mut self) {
        let opts = crate::gfx_options::atmos();
        if !opts.on && self.atmos.idle() {
            return;
        }
        let native = crate::vk_backend::particles_native();
        let entity_id = self.remote.as_ref().and_then(|r| r.net.login.as_ref()).map_or(0, |l| l.entity_id);
        let mut at = std::mem::take(&mut self.atmos);
        match self.world.as_ref() {
            Some(w) => {
                let this = &*self;
                let light = |x: i32, y: i32, z: i32| this.light_color(x, y, z);
                let input = crate::atmos_client::TickInput { world: w, cam: [this.pos.0, this.pos.1, this.pos.2], light: &light, entity_id };
                crate::frame_log::span("t_atmos", || at.tick(opts, native, &input));
            }
            None => at.stop(),
        }
        self.atmos = at;
    }

    /// `GameRenderer.pick` over the server's entities: the nearest with a collision box (or, for an ender dragon, one of its seven
    /// parts: the id is the dragon's + 1 + the part's index) that the view ray meets within the entity reach (3 blocks, 6 in
    /// creative; each box grown by its `getPickRadius`: 0.1, a fireball's 1.0) and before the targeted block.
    pub(super) fn pick_remote_entity(&self) -> Option<i32> {
        let r = self.remote.as_ref()?;
        let o = self.pos;
        let pick = crate::name_target::Pick {
            origin: o,
            yaw: self.yaw,
            pitch: self.pitch,
            extended_reach: self.player.borrow().creative,
            block_distance: self.target.map(|h| {
                let p = (h.x as f64 + h.fx as f64, h.y as f64 + h.fy as f64, h.z as f64 + h.fz as f64);
                ((p.0 - o.0).powi(2) + (p.1 - o.1).powi(2) + (p.2 - o.2).powi(2)).sqrt()
            }),
            vehicle: r.vehicle.map(|v| v as u64),
        };
        let all = r.net.entities.map.iter().filter(|(_, e)| !e.hidden).map(|(id, e)| (*id as u64, &e.entity));
        crate::name_target::targeted_any(all, &pick).map(|(id, _)| id as i32)
    }

    /// `f` with the connection, the world and the body, the body holding the inventory the player sees.
    fn remote_parts<R>(&mut self, f: impl FnOnce(&mut RemoteGame, &mut World, &mut PlayerEntity) -> R) -> Option<R> {
        let (Some(r), Some(w), Some(b)) = (self.remote.as_mut(), self.world.as_mut(), self.body.as_mut()) else { return None };
        swap_inventory(&self.player, b);
        let out = catch_unwind(AssertUnwindSafe(|| f(r, w, b)));
        swap_inventory(&self.player, b);
        match out {
            Ok(v) => {
                self.flush_breaks();
                Some(v)
            }
            Err(e) => {
                let t = panic_text(e);
                self.report(&format!("Not ported: {t}"));
                None
            }
        }
    }

    /// `stopMiningBlock` when the button is up: the dig is aborted on the server.
    fn remote_stop_mining(&mut self) {
        if let Some(r) = self.remote.as_mut() {
            r.inter.stop(&mut r.net);
        }
    }

    /// `LocalClientPlayerEntity.tick`: the movement (`InputClientPlayerEntity`, whether or not its chunk has arrived) and
    /// `sendMovement`. The server's health and hunger are the body's (the client neither heals nor starves).
    fn tick_remote_body(&mut self, r: &mut RemoteGame, keys: &WalkKeys) {
        let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_mut()) else { return };
        // (`LocalClientPlayerEntity.tick` asks `world.isChunkLoaded(x, 0, z)`, which is `ClientChunkCache.hasChunk`: always true.
        // The body ticks - and falls - before the first position packet and before its chunk arrives)
        // `MC_BENCH_SPEC` (perf tests, not vanilla): the scripted camera path pins the flying body at the start of every tick
        if r.started {
            if let Some((p, first)) = crate::bench::next_pose() {
                // (LOD-FIX-B: the rig's render distance drop)
                if let Some(n) = crate::bench::render_distance_due() {
                    crate::gfx_options::set_render_distance(n);
                }
                if first {
                    self.walk.ability_syncs.push(true);
                }
                b.abilities.flying = true;
                b.base.no_clip = true;
                b.base.velocity_x = 0.0;
                b.base.velocity_y = 0.0;
                b.base.velocity_z = 0.0;
                b.base.set_position(p.x, p.y, p.z);
                self.yaw = p.yaw;
                self.pitch = p.pitch;
            }
        }
        b.base.yaw = self.yaw;
        b.living.pitch = self.pitch;
        // riding (`startRiding`): the rider is where the vehicle puts it (`updateRiderPosition`: its mounted offset of -0.3 plus the
        // player's offset of 1.62 - 0.5), only the angles and the input go out
        r.net.entities.local_ride = None;
        // `bp_boats`: the driver's view turns with the boat (within 105 degrees of its heading)
        if let Some((turn, boat_yaw)) = r.net.entities.ride_turn.take() {
            self.yaw = mc_core::bp_ext::boats::camera_after_turn(self.yaw, turn, boat_yaw);
            b.base.yaw = self.yaw;
        }
        // (the local player's place and eye height, for what looks at it)
        r.net.entities.own_pos = Some((b.base.x, b.base.y, b.base.z, 0.12));
        r.net.entities.own_box = Some(b.base.shape);
        if tick_riding(r, w, b, keys, self.yaw, self.pitch) {
            self.pos = (b.base.x, b.base.y, b.base.z);
            // (the rest of the player's tick is the vehicle's to move: what still counts is the item in use and the portal / nausea timer)
            swap_inventory(&self.player, b);
            self.walk.rider_tick(w, b);
            if let Some((slot, _)) = r.use_state {
                r.use_state = b.item_in_use.map(|_| (slot, b.item_use_timer));
            }
            swap_inventory(&self.player, b);
            return;
        }
        // (DESYNC-2) the world below y 0 / above 256 is not there yet: no gravity, no walking, no movement packet until it is
        if r.arrival_hold > 0 {
            if super::arrival_hold::must_wait(w, b.base.x, b.base.shape.min_y, b.base.z) {
                r.arrival_hold -= 1;
                self.pos = (b.base.x, b.base.y, b.base.z);
                return;
            }
            r.arrival_hold = 0;
        }
        r.horse_jump.tick(false, keys.jump);
        self.last_walk_distance = b.base.walk_distance;
        swap_inventory(&self.player, b);
        let walk = &mut self.walk;
        super::third_person::pose_before(b);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let keys = if b.living.health <= 0.0 { WalkKeys::default() } else { *keys };
            // (`portal_death_screen`: a dead player is not in the portal for the portal step - it closes no screen, the overlay fades)
            if !crate::portal_death::portal_step_applies(b.living.health <= 0.0, crate::ext_options::portal_death_screen()) {
                b.base.in_portal = false;
            }
            walk.tick(w, b, &keys);
            // the item in use: `PlayerEntity.tick` (in the walk tick above) counted its timer down and made the bites' sounds
            // (a world that `isMultiplayer` never finishes it); the use state follows the body (P7-3: this was ticked twice)
            if let Some((slot, _)) = r.use_state {
                r.use_state = b.item_in_use.map(|_| (slot, b.item_use_timer));
            }
            // the sounds of the client's own player (D213): a landing (`Entity.checkFallDamage`)
            // (`checkFallDamage` ran inside the move, on its own `dy` and before the block collisions; here the landing's sounds)
            if b.living.health > 0.0 {
                w.player_client_landed(b);
            }
        }));
        swap_inventory(&self.player, b);
        super::third_person::pose_after(b);
        // (the client's health is the server's: LocalClientPlayerEntity.heal / takeDamage do nothing)
        b.food_level = r.vitals.1;
        b.saturation = r.vitals.2;
        b.exhaustion = 0.0;
        if let Err(e) = result {
            let t = panic_text(e);
            self.report(&format!("Not ported: {t}"));
            return;
        }
        self.pos = (b.base.x, b.base.y, b.base.z);
        if super::trace_cam() {
            eprintln!("[cam] tick ms={} age={} y={:.5} off={:.5} sneak={} fwd={} x={:.3} z={:.3}", super::trace_ms(), self.age, b.base.y, b.base.eye_height_sneak_offset, keys.sneak, keys.forward, b.base.x, b.base.z);
        }
        if trace_body() {
            eprintln!("[trace] body started={} chunk={} pos={:.6},{:.6},{:.6} ground={} vy={:.6}", r.started, w.is_chunk_loaded_at((b.base.x.floor() as i32) >> 4, (b.base.z.floor() as i32) >> 4), b.base.x, b.base.shape.min_y, b.base.z, b.base.on_ground, b.base.velocity_y);
        }
        // (`mobTick`'s portal step ran in `walk.tick`: the sound of the portal's first tick and the screen it closes)
        if let Some(pitch) = self.walk.portal_trigger.take() {
            crate::sound::with(|e| e.play_gui("portal.trigger", 1.0, pitch));
        }
        if std::mem::take(&mut self.walk.portal_close_screen) {
            r.close_screen = true;
        }
        // `syncAbilities` (the flight toggled by a double jump, dropped on landing) went out from inside `mobTick`, before the
        // movement packet: the server needs the flag (it applies gravity to a player that is not flying)
        for flying in std::mem::take(&mut self.walk.ability_syncs) {
            r.net.send(&mc_net::packets::PlayerAbilities {
                invulnerable: b.abilities.invulnerable,
                flying,
                allowFlying: b.abilities.allow_flying,
                creativeMode: b.abilities.creative_mode,
                flySpeed: b.abilities.fly_speed,
                walkSpeed: b.abilities.walk_speed,
            });
        }
        r.net.send_movement(b.base.x, b.base.shape.min_y, b.base.y, b.base.z, b.base.yaw, b.living.pitch, b.base.on_ground, keys.sneak, b.base.sprinting);
    }

    /// One thing a packet asked of the game.
    /// The boxes an `EmitterParticle` follows: every entity the server told about, and the local player's body under its own id.
    fn fill_emit_boxes(&mut self, r: &RemoteGame) {
        let boxes = &mut self.particles.emit_boxes;
        boxes.clear();
        for (id, e) in r.net.entities.map.iter() {
            let b = e.entity.base();
            boxes.insert(*id, (b.x, b.shape.min_y, b.z, b.width, b.height));
        }
        if let (Some(id), Some(b)) = (r.net.entities.own_id, self.body.as_ref()) {
            boxes.insert(id, (b.base.x, b.base.shape.min_y, b.base.z, b.base.width, b.base.height));
        }
    }

    fn remote_event(&mut self, ctx: &Ctx, r: &mut RemoteGame, ev: Event) {
        if super::trace_p86() && matches!(ev, Event::OwnVelocity(..) | Event::Health { .. } | Event::SelfStatus(_) | Event::Teleport { .. } | Event::SelfSprint(_)) {
            eprintln!("[p86e] {ev:?}");
        }
        match ev {
            Event::Chat(raw) => {
                let text = crate::net_client::text::build_chat_string(&ctx.lang, &raw);
                ctx.chat.borrow_mut().add_message(&ctx.font, &ctx.options, &text);
            }
            Event::GameMessage(key) => {
                let text = ctx.lang.translate(&key);
                ctx.chat.borrow_mut().add_message(&ctx.font, &ctx.options, &text);
            }
            Event::Disconnected(f) => {
                if r.left.is_none() {
                    r.left = Some(f);
                }
            }
            Event::Suggestions(list) => ctx.chat.borrow_mut().suggestions = Some(list),
            Event::SuggestAnswer(a) => ctx.chat.borrow_mut().suggest_answer = Some(a),
            Event::Teleport { x, eye_y, feet_y: _, z, yaw, pitch } => {
                r.teleports += 1;
                crate::flight::event("teleport", format_args!("server position packet {}: eye {x:.4},{eye_y:.4},{z:.4} yaw {yaw} pitch {pitch}; body was {:?}", r.teleports, self.body.as_ref().map(|b| (b.base.x, b.base.y, b.base.z))));
                let creative = self.player.borrow().creative;
                if self.body.is_none() {
                    let mut b = make_remote_body(&self.local_name, creative);
                    apply_mode(&mut b, r.info.game_mode);
                    self.body = Some(b);
                }
                let b = self.body.as_mut().expect("the body");
                b.base.velocity_x = 0.0;
                b.base.velocity_y = 0.0;
                b.base.velocity_z = 0.0;
                if super::trace_cam() {
                    eprintln!("[cam] teleport age={} y={:.5} -> {:.5} off={:.5}", self.age, b.base.y, eye_y, b.base.eye_height_sneak_offset);
                }
                World::update_position_and_angles(&mut b.base, &mut b.living, x, eye_y, z, yaw, pitch);
                if trace_body() {
                    eprintln!("[trace] teleport pos={:.6},{:.6},{:.6}", b.base.x, b.base.shape.min_y, b.base.z);
                }
                // handlePlayerMove: the packet goes back with where the player is now
                r.net.send_teleport_echo(b.base.x, b.base.shape.min_y, b.base.y, b.base.z, yaw, pitch);
                self.pos = (b.base.x, b.base.y, b.base.z);
                self.yaw = b.base.yaw;
                self.pitch = b.living.pitch;
                // `updatePositionAndAngles` sets the last-tick position as well: the camera is at the target at once, not drawn
                // sliding there from where it was
                self.prev = self.pos;
                if !r.started {
                    r.started = true;
                    // (DESYNC-2: a body arriving below y 0 or above 256 stands until the world has its bands, instead of sinking into the floor)
                    r.arrival_hold = super::arrival_hold::MAX_TICKS;
                    r.travelling = false;
                    r.entered = true;
                    eprintln!("[client] spawned at {:.2} {:.2} {:.2}", self.pos.0, self.pos.1, self.pos.2);
                } else if self.world.as_ref().is_some_and(|w| super::arrival_hold::must_wait(w, b.base.x, b.base.shape.min_y, b.base.z)) {
                    // (a respawn in the same dimension at a bed in the Deep, a `/tp` there: the sections of the new place are not here yet either)
                    r.arrival_hold = super::arrival_hold::MAX_TICKS;
                }
            }
            Event::Health { health, food, saturation } => {
                r.vitals = (health, food, saturation);
                if crate::flight::enabled() {
                    let old = self.body.as_ref().map(|b| b.living.health);
                    // (a drop is the hurt shake: damagedTime / damagedTimer 10, invulnerableTimer 20; a rise only the 10 ticks of invulnerability)
                    let shake = r.health_initialized && old.is_some_and(|o| o - health > 0.0);
                    crate::flight::event("health", format_args!("source: packet 8 (update health): {old:?} -> {health}, food {food}, saturation {saturation}, hurt shake triggered: {shake}"));
                    crate::flight::health_seen(health);
                }
                if let Some(b) = self.body.as_mut() {
                    own_health_event(b, &mut r.health_initialized, &Event::Health { health, food, saturation });
                }
            }
            Event::Xp { progress, total, level } => apply_xp(self.body.as_deref_mut(), &self.player, progress, total, level),
            Event::Stat { id, value } => {
                let creative = self.player.borrow().creative;
                let mut st = ctx.stats.borrow_mut();
                st.creative = creative;
                st.increment_remote(id, value, ctx.time_ms());
            }
            Event::Slot { window, slot, item } => self.player.borrow_mut().slot_content(window, slot, item),
            Event::Items { window, items } => self.player.borrow_mut().net_items(window, items),
            Event::MenuData { window, id, value } => {
                // `menu.setData(id, value)` of the open menu (the stonecutter's data 0 is the server's chosen cut, DESYNC-7)
                let mut guard = self.player.borrow_mut();
                if id == 0 {
                    guard.net_cutter_choice(window, value);
                }
                if let Some(o) = guard.open.as_mut().filter(|o| o.network_id == window) {
                    match &o.menu.kind {
                        MenuKind::Furnace(..) => match id {
                            0 => o.furnace.0 = value,
                            1 => o.furnace.1 = value,
                            2 => o.furnace.2 = value,
                            _ => {}
                        },
                        MenuKind::Enchant(..) => {
                            if (0..=2).contains(&id) {
                                o.menu.enchant.costs[id as usize] = value;
                            }
                        }
                        MenuKind::Brewing(..) => {
                            if id == 0 {
                                o.furnace.0 = value;
                            }
                        }
                        MenuKind::Beacon(..) => match id {
                            0 => o.furnace.0 = value,
                            1 => o.furnace.1 = value,
                            2 => o.furnace.2 = value,
                            _ => {}
                        },
                        MenuKind::Anvil(..) if id == 0 => o.menu.anvil.repair_cost = value,
                        _ => {}
                    }
                }
            }
            Event::OpenWindow { id, kind, title, slots, custom_name, owner, at } => {
                // `handleOpenInventoryMenu`: the screen of that kind over an inventory that is empty until the contents arrive
                // (`openChestMenu(new SimpleInventory(name, custom, size))`: `ChestMenu` shows `size / 9` rows, whatever the size)
                let chest = |size: usize| {
                    MenuKind::Chest(mc_core::world::chests::ChestInventory {
                        parts: vec![(0, 0, 0); size.div_ceil(27)],
                        name: if size == 27 { "container.chest" } else { "container.chestDouble" },
                        size,
                    })
                };
                // (a horse: the animal the packet names, `getEntity(ownerId)`; its type tells whether it has the armour slot)
                let horse = (kind == 11).then(|| r.net.entities.map.get(&owner).filter(|e| e.kind == "horse").map(|e| {
                    let htype = match e.data.get(&19) {
                        Some(mc_net::packets::SyncedValue::Byte(b)) => *b as i32,
                        _ => 0,
                    };
                    (e.entity.clone(), htype)
                })).flatten();
                let kind_of = match kind {
                    6 => Some(MenuKind::Trade(mc_core::menu::TradeCtx { villager: 0, offers: Vec::new(), offer_index: 0, current: None })),
                    11 => horse.as_ref().map(|(_, htype)| MenuKind::Horse(mc_core::menu::HorseCtx { horse: owner as u64, armor: *htype == 0, size: slots as usize, chest: slots > 2 })),
                    0 => Some(chest(slots as usize)),
                    1 => Some(MenuKind::CraftingTable(0, 0, 0)),
                    2 => Some(MenuKind::Furnace(0, 0, 0)),
                    3 | 10 => Some(MenuKind::Dispenser(0, 0, 0)),
                    4 => Some(MenuKind::Enchant(0, 0, 0)),
                    5 => Some(MenuKind::Brewing(0, 0, 0)),
                    7 => Some(MenuKind::Beacon(0, 0, 0)),
                    8 => Some(MenuKind::Anvil(0, 0, 0)),
                    9 => Some(MenuKind::Hopper(0, 0, 0)),
                    // `bp_stonecutter` (window type 12, `mc_backports::ids::WINDOW_STONECUTTER`)
                    12 => Some(MenuKind::Stonecutter(0, 0, 0)),
                    // CUSTOM-ART: the Disc Lathe (window type 14, `mc_core::custom_art::WINDOW_DISC_LATHE`)
                    14 => Some(MenuKind::DiscLathe(0, 0, 0)),
                    // CUSTOM-ART: the Easel (window type 13, `mc_core::custom_art::WINDOW_EASEL`)
                    13 => Some(MenuKind::Easel(0, 0, 0)),
                    _ => None,
                };
                match kind_of {
                    Some(k) => {
                        // (a trader's own name is the title only when the server says it has one)
                        let title = if kind == 6 && !custom_name { String::new() } else { title };
                        // (`openScreen` runs the `removed()` of the screen this one replaces)
                        self.player.borrow_mut().replaced_by_window();
                        let mut o = crate::player::OpenContainer::new(k, &title);
                        o.network_id = id;
                        o.menu.client = true;
                        // (EXT-SORT-7: the block a chest, dispenser or hopper window belongs to, for the remembered layouts)
                        if matches!(kind, 0 | 3 | 9 | 10) {
                            if let Some(w) = self.world.as_mut() {
                                let dim = w.dimension;
                                o.at = crate::inv_sort::remember::block_at(at, dim, slots.max(0) as usize, |x, y, z| w.get_block(x, y, z));
                            }
                            if let (true, Some(b), Some(scope)) = (crate::inv_sort::buttons_on(), o.at, crate::inv_sort::store::scope()) {
                                let key = crate::inv_sort::remember::key_of(&b, slots.max(0) as usize, &scope);
                                o.remembered = crate::inv_sort::remember::remembered(&ctx.game_dir, &ctx.local.name, &key).is_some();
                            }
                        }
                        // (the rework: the table of a server that gave this client the lapis slot has two slots; the anvil follows the same
                        // pure functions as the server's, so the client's own prediction and panel are the server's numbers)
                        let cfg = self.player.borrow().ench_cfg.clone();
                        if let Some(cfg) = cfg {
                            match kind {
                                4 => o.menu.ench_ext = Some(mc_core::menu::EnchExt { cfg, capable: slots == 2 }),
                                8 => o.menu.ench_ext = Some(mc_core::menu::EnchExt { cfg, capable: true }),
                                _ => {}
                            }
                        }
                        o.preview = horse.map(|(e, _)| Box::new(e));
                        self.player.borrow_mut().open = Some(o);
                        self.screen_request = true;
                    }
                    // `handleOpenInventoryMenu`: a type the switch does not know, or a horse window whose animal the client does not know
                    // (`getEntity(ownerId) instanceof HorseBaseEntity` fails), does nothing - no screen, no `networkId`, no close packet
                    None if kind == 11 || !(0..=12).contains(&kind) => {}
                    None => {
                        // (a window of a kind this client cannot show is closed again so the server does not wait on it)
                        r.net.send(&CloseInventoryMenu { id });
                        if !r.told_windows {
                            r.told_windows = true;
                            self.report(&format!("Not ported: the container screen {kind} ({title}) of a server"));
                        }
                    }
                }
            }
            // the rework's Config (ENCH-4, used by the table and anvil screens and the tooltips from ENCH-6 on): from here the windows
            // this server opens are the rework's, and the purple levels and the roman numerals past X apply
            Event::EnchConfig { text } => {
                if let Ok(cfg) = mc_core::ench_ext::EnchConfig::parse(&text) {
                    self.player.borrow_mut().ench_cfg = Some(std::sync::Arc::new(cfg));
                    crate::item_render::set_rework_tooltips(true);
                }
            }
            // the sorting one-step path (EXT-SORT-8): the server's Hello turns it on for this connection, Done / Refused answer an Apply
            Event::Sort(m) => {
                use mc_net::sort_channel::ToClient;
                let mut p = self.player.borrow_mut();
                match m {
                    ToClient::Hello { version, flags } => {
                        if version == mc_net::sort_channel::VERSION {
                            p.sort.set_assist(flags);
                        }
                    }
                    ToClient::Done { txn } => p.sort.observe(crate::inv_sort::Obs::SortDone { txn }),
                    ToClient::Refused { txn, reason } => p.sort.observe(crate::inv_sort::Obs::SortRefused { txn, reason }),
                }
            }
            Event::Skin { name, rgba } => {
                let mut inbox = ctx.skin_inbox.borrow_mut();
                // (a server could send without end; the inbox is emptied by every texture bind)
                if inbox.len() < 64 {
                    inbox.push((name, rgba));
                }
            }
            Event::Trades { window, offers } => {
                // the trader screen is showing that window: `getTrader().setOffers(offers)`
                let mut guard = self.player.borrow_mut();
                if let Some(o) = guard.open.as_mut().filter(|o| o.network_id == window) {
                    if let MenuKind::Trade(ctx) = &mut o.menu.kind {
                        ctx.offers = offers;
                    }
                }
            }
            Event::CloseWindow(_) => {
                // handleCloseInventoryMenu -> doCloseMenu: the cursor is gone and the screen closes
                self.player.borrow_mut().net_window_closed();
                r.close_screen = true;
            }
            Event::Confirm { window, id, accepted } => {
                // handleInventoryMenuConfirm: a refused click is answered with the same confirmation, accepted
                if !accepted {
                    eprintln!("[client] transaction {id} of window {window} refused by the server");
                }
                if self.player.borrow_mut().net_confirm(window, id, accepted) {
                    r.net.send_confirm(window, id);
                }
            }
            Event::Ragdoll(m) => self.ragdoll_event(r, m),
            Event::Played(played) => {
                if let Some(w) = self.world.as_mut() {
                    w.played_net = Some(played);
                }
            }
            Event::Time { time, day_time } => {
                if let Some(w) = self.world.as_mut() {
                    // handleWorldTime: setTime, then ClientWorld.setTimeOfDay - a negative value is the server saying the cycle is
                    // off (the doDaylightCycle rule flips) and its absolute value the time
                    w.time = time;
                    let mut day_time = day_time;
                    if day_time < 0 {
                        day_time = day_time.wrapping_neg();
                        w.game_rules.set("doDaylightCycle", "false");
                    } else {
                        w.game_rules.set("doDaylightCycle", "true");
                    }
                    w.day_time = day_time;
                }
            }
            Event::SpawnPoint(x, y, z) => {
                if let Some(w) = self.world.as_mut() {
                    w.spawn_point = (x, y, z);
                }
            }
            Event::SelectSlot(s) => {
                // handleSelectSlot: only a slot of the hotbar
                if (0..9).contains(&s) {
                    self.player.borrow_mut().select(s as usize);
                }
            }
            Event::GameMode(mode) => {
                self.player.borrow_mut().creative = mode == 1;
                if let Some(b) = self.body.as_mut() {
                    apply_mode(b, mode);
                }
            }
            Event::Rain(begin) => {
                if let Some(w) = self.world.as_mut() {
                    w.weather.raining = begin;
                    let v = if begin { 0.0 } else { 1.0 };
                    w.weather.rain = v;
                    w.weather.prev_rain = v;
                }
            }
            Event::Respawn { dimension, difficulty, game_mode } => {
                // handlePlayerRespawn: another dimension is a new world and a new download
                let same = dimension == r.info.dimension;
                if !same {
                    r.started = false;
                    r.info.dimension = dimension;
                    r.info.difficulty = difficulty;
                    let mut info = r.info.clone();
                    info.difficulty = difficulty;
                    // (the server announced `modern-trapdoors` at the login; the new world predicts it too)
                    self.world = Some(Box::new(client_world_announced(&info, r.net.modern_trapdoors, r.net.backports)));
                    if let (Some(b), Some(w)) = (r.net.shared_block_bounds(), self.world.as_mut()) {
                        w.share_block_bounds(b);
                    }
                    if let Some(w) = self.world.as_mut() {
                        renderer_shapes(w);
                    }
                    self.mesh = MeshQueue::new(render_world::chunk_count(ctx.options.window_key()));
                    // (the new world's renderers: nothing of the old dimension stays drawn)
                    self.renderer.clear_world();
                    // (DIMS-PANIC: the mesh workers' jobs and column copies belong to the old world; a copy of a Nether column handed to an
                    // overworld job has no sky light)
                    self.drop_mesh_jobs();
                    // (the server's view distance is the same in every dimension: `served_radius` stays)
                    r.net.chunks_loaded = 0;
                    r.downloading_again = true;
                    r.travelling = !crate::instant_travel::shows_screen(crate::instant_travel::enabled());
                    // `Minecraft.setWorld`: a record and the looping sounds stop, the particle layers empty
                    old_world_leaves(&mut self.particles);
                }
                // minecraft.respawnPlayer: `world.resetSpawnPoint()`, a new player (the server then puts it somewhere)
                if let Some(w) = self.world.as_mut() {
                    w.spawn_point = (8, 64, 8);
                }
                r.respawned = true;
                r.forget_ride();
                r.health_initialized = false;
                r.vitals = (20.0, 20, 5.0);
                self.walk = WalkClient::default();
                self.player.borrow_mut().creative = game_mode == 1;
                r.info.game_mode = game_mode;
                self.new_remote_body(game_mode);
            }
            Event::Abilities { invulnerable, flying, allow_flying, creative, fly_speed, walk_speed } => {
                if let Some(b) = self.body.as_mut() {
                    // setFlySpeed / setWalkSpeed
                    b.abilities.fly_speed = fly_speed;
                    b.abilities.walk_speed = walk_speed;
                    b.abilities.invulnerable = invulnerable;
                    b.abilities.flying = flying;
                    b.abilities.allow_flying = allow_flying;
                    b.abilities.creative_mode = creative;
                }
            }
            Event::Credits => r.credits = true,
            Event::OpenSignEditor { action, x, y, z } => self.open_sign_editor(action, x, y, z),
            Event::ChunkLoaded(x, z) => {
                if let Some(l) = self.lod.as_mut() {
                    l.chunk_loaded(x, z, std::time::Instant::now());
                }
                // the chunk packet's notifyRegionChanged over the whole column
                let chunks = self.world.as_ref().map(|w| w.chunk_map());
                let (smin, scount) = self.mesh.span();
                let loaded = |x: i32, z: i32| chunks.map_or(Some(0), |c| crate::render_world::column_air_mask(c, x, z, smin, scount));
                crate::frame_log::span("chunk_notify", || self.mesh.notify_chunk_arrived(x, z, &loaded));
            }
            Event::ChunkUpdated(x, z, mask) => {
                if let Some(l) = self.lod.as_mut() {
                    l.chunk_changed(x, z, std::time::Instant::now());
                }
                // a partial update: the sections it rewrote and the ones round them (lean marking; else the whole column as for a new chunk)
                let chunks = self.world.as_ref().map(|w| w.chunk_map());
                let (smin, scount) = self.mesh.span();
                let loaded = |x: i32, z: i32| chunks.map_or(Some(0), |c| crate::render_world::column_air_mask(c, x, z, smin, scount));
                self.mesh.notify_chunk_updated(x, z, mask, &loaded);
            }
            Event::ChunkUnloaded(x, z) => {
                if let Some(l) = self.lod.as_mut() {
                    l.chunk_unloaded(x, z);
                }
                let chunks = self.world.as_ref().map(|w| w.chunk_map());
                let (smin, scount) = self.mesh.span();
                let loaded = |x: i32, z: i32| chunks.map_or(Some(0), |c| crate::render_world::column_air_mask(c, x, z, smin, scount));
                // (lean marking: the meshes of the column are dropped at once, not compiled to nothing)
                for key in self.mesh.notify_chunk_unloaded(x, z, &loaded) {
                    self.renderer.replace(key, None);
                }
            }
            Event::BiomesLoaded(x, z) => {
                // (WG-E2) the tints of the column's blocks (and the columns beside it) read the new cells
                let chunks = self.world.as_ref().map(|w| w.chunk_map());
                let (smin, scount) = self.mesh.span();
                let loaded = |x: i32, z: i32| chunks.map_or(Some(0), |c| crate::render_world::column_air_mask(c, x, z, smin, scount));
                self.mesh.notify_chunk_biomes(x, z, &loaded);
            }
            Event::DustChanged(x, y, z) => {
                // (`bp_dust_dots`) the dust's own mesh
                self.mesh.notify_position(x, y, z);
            }
            Event::BandsLoaded(x, z, mask) => {
                if let Some(l) = self.lod.as_mut() {
                    l.chunk_changed(x, z, std::time::Instant::now());
                }
                // (WG-D6) the band sections that came or went, and the sections next to them
                self.mesh.notify_band_sections(x, z, mask);
            }
            Event::BlockAction { x, y, z, block, kind, data } => {
                if let Some(w) = self.world.as_mut() {
                    // `World.addBlockEvent`: the block's `doEvent` on the client's world
                    let known = w.client_block_event(x, y, z, block, kind, data);
                    // NoteBlock.onBlockEvent: the note particle (the sound is the server's packet 62)
                    self.particles.settings.camera = self.pos;
                    if block == 25 && kind == 0 {
                        self.particles.try_add(w, "note", x as f64 + 0.5, y as f64 + 1.2, z as f64 + 0.5, data as f64 / 24.0, 0.0, 0.0);
                    } else if !known && block != 25 {
                        self.particles.report_block_event(block);
                    }
                }
            }
            Event::MiningProgress { id, x, y, z, progress } => r.inter.marks.update(id, (x, y, z), progress),
            Event::Aux { event, x, y, z, data, global } => {
                // `World.doEvent` / `doGlobalEvent` -> `WorldRenderer.doEvent`: the sound, then (not for a global event) the particles
                let heard = if global { EntityEvent::GlobalEvent { event, x, y, z, data } } else { EntityEvent::WorldEvent { event, x, y, z, data, except: None } };
                let camera = self.pos;
                let rng = &self.drop_random;
                crate::sound::with(|e| {
                    e.in_net = true;
                    super::audio::play_event(e, camera, &heard, rng);
                    e.in_net = false;
                });
                self.take_record_overlay();
                if !global {
                    let colors = self.colors.clone();
                    if let Some(w) = self.world.as_mut() {
                        self.particles.settings.camera = self.pos;
                        self.particles.world_event(w, &colors, event, x, y, z, data);
                    }
                }
            }
            Event::SelfEffect { effect, amplifier, duration } => {
                if let Some(b) = self.body.as_mut() {
                    b.living.client_add_effect(false, effect_of_packet(effect, duration, amplifier));
                }
            }
            Event::SelfEffectRemoved(effect) => {
                if let Some(b) = self.body.as_mut() {
                    b.living.client_remove_effect(effect);
                }
            }
            Event::SelfAttributes(entries) => {
                if let Some(b) = self.body.as_mut() {
                    apply_attributes(b, &entries);
                }
            }
            Event::SelfPotionData { color, ambient } => {
                if let Some(b) = self.body.as_mut() {
                    if let Some(c) = color {
                        b.living.potion_color = c;
                    }
                    if let Some(a) = ambient {
                        b.living.potion_ambient = a;
                    }
                }
            }
            Event::SelfHealthData(h) => {
                // `DataWatcher` index 6 of the own entity (`handleEntityData` 40): `getHealth()` reads it, so it moves the health
                // with no hurt (packet 8's `damageTo` compares with it afterwards)
                if let Some(b) = self.body.as_mut() {
                    own_health_event(b, &mut r.health_initialized, &Event::SelfHealthData(h));
                }
            }
            Event::SelfInvisible(v) => {
                // `setInvisible` from the synced data: the client's own body (`isInvisible` of the local player)
                if let Some(b) = self.body.as_mut() {
                    b.base.invisible = v;
                }
            }
            Event::SelfArrows(n) => {
                // `ClientNetworkHandler.handleEntityData` on the local player: `getStuckArrows` (the arrows `renderStuckArrows` draws in the
                // third person views, and the lights it sets again for the entities drawn after the body; P7-12)
                if let Some(b) = self.body.as_mut() {
                    b.living.stuck_arrows = n;
                }
            }
            Event::SelfAir(_) | Event::SelfPlayerFlags(_) | Event::SelfAbsorption(_) | Event::SelfScore(_) => {
                if let Some(b) = self.body.as_mut() {
                    own_synced_event(b, &ev);
                }
            }
            Event::SelfSprint(v) => {
                // `handleEntityData` -> `SyncedData.update`: the server's flag byte replaces the client's (`isSprinting` reads bit 3). Over the memory
                // connection the packet holds the server's own entry object: what it says is the value now, not when the packet was sent
                let v = r.net.live_owner_flags().map_or(v, |f| f & 8 != 0);
                if let Some(b) = self.body.as_mut() {
                    b.base.sprinting = v;
                }
            }
            Event::SelfFire(v) => {
                // `getFlag(0)` of the synced data: what `isOnFire` of the client's own body reads (its timer is 0 on a client)
                if let Some(b) = self.body.as_mut() {
                    b.base.fire_flag = v;
                }
            }
            Event::SelfStatus(status) => {
                // `LivingEntity.doEvent` 2 / 3: the hurt / death sound; `PlayerEntity.doEvent` 9: `finishUsingItem` on the client
                if let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_mut()) {
                    // (the sounds these make are asked for inside `ClientNetworkHandler`, i.e. at once, as a packet's: played here, not with the tick's)
                    let before = w.heard.len();
                    match status {
                        2 | 3 => {
                            if trace_health() {
                                eprintln!("[health] status {status}: hurt sound");
                            }
                            // (`doEvent` sets the hurt state, then plays the sound)
                            own_health_event(b, &mut r.health_initialized, &Event::SelfStatus(status));
                            w.player_client_hurt_sound(b);
                        }
                        9 => {
                            if let Some((slot, _)) = r.use_state.take() {
                                swap_inventory(&self.player, b);
                                w.player_client_finish_using(b, slot);
                                swap_inventory(&self.player, b);
                            }
                        }
                        _ => {}
                    }
                    if w.heard.len() > before {
                        let made: Vec<EntityEvent> = w.heard.drain(before..).collect();
                        let (camera, rng) = (self.pos, &self.drop_random);
                        crate::sound::with(|e| {
                            e.in_net = true;
                            for ev in &made {
                                super::audio::play_event(e, camera, ev, rng);
                            }
                            e.in_net = false;
                        });
                    }
                }
            }
            Event::ArrowHit => {
                // `world.playSound(player.x, player.y + player.getEyeHeight(), player.z, "random.successful_hit", 0.18F, 0.45F, false)`
                if let Some(b) = self.body.as_ref() {
                    let (x, y, z) = (b.base.x, b.base.y + 0.12f32 as f64, b.base.z);
                    let camera = self.pos;
                    crate::sound::with(|e| {
                        e.in_net = true;
                        e.client_play(camera, x, y, z, "random.successful_hit", 0.18, 0.45, false);
                        e.in_net = false;
                    });
                }
            }
            Event::Sound { name, x, y, z, volume, pitch } => {
                let camera = self.pos;
                crate::sound::with(|e| {
                    e.in_net = true;
                    e.client_play(camera, x, y, z, &name, volume, pitch, false);
                    e.in_net = false;
                });
            }
            Event::Particle { name, x, y, z, vx, vy, vz } => {
                if let Some(w) = self.world.as_mut() {
                    self.particles.settings.camera = self.pos;
                    self.particles.try_add(w, &name, x, y, z, vx, vy, vz);
                }
            }
            // `handlePlayerSleep` / `handleEntityAnimation` 3: the player (the own body, or another player the client has) lies down
            // in the bed the server named / gets up
            Event::Sleep { id, x, y, z } => self.sleep_event(r, id, (x, y, z)),
            Event::WakeUp { id } => self.wake_event(r, id),
            Event::Emitter { id, magic } => {
                // `new EmitterParticle(world, entity[, "magicCrit"])`: the entity is the server's, or the local player's own body
                self.fill_emit_boxes(r);
                let velocity = match self.body.as_ref().filter(|_| r.net.entities.own_id == Some(id)) {
                    Some(b) => (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z),
                    None => r.net.entities.map.get(&id).map_or((0.0, 0.0, 0.0), |e| {
                        let b = e.entity.base();
                        (b.velocity_x, b.velocity_y, b.velocity_z)
                    }),
                };
                if let Some(w) = self.world.as_mut() {
                    self.particles.settings.camera = self.pos;
                    self.particles.add_emitter(w, id, magic, velocity);
                }
            }
            Event::Firework { x, y, z, velocity, explosions } => {
                // `FireworksEntity.doEvent(17)` -> `ClientWorld.addFireworksParticle`: the starter plays the blast
                self.particles.settings.camera = self.pos;
                self.particles.add_firework_starter((x, y, z), velocity, &explosions);
            }
            Event::Status { status, x, y, z, width, height } => {
                if let Some(w) = self.world.as_mut() {
                    self.particles.settings.camera = self.pos;
                    self.particles.entity_status(w, status, x, y, z, width, height);
                }
            }
            Event::OwnVelocity(vx, vy, vz) => {
                // (P8-6b harness: the original logs a tick after its connection's packets, this body after the tick: the harness shows the
                // velocity in the line before; see `parse_port` of `check_p8_6b_useon.py`)
                if super::trace_p86() {
                    eprintln!("[p86v] vx={vx:?} vy={vy:?} vz={vz:?}");
                }
                if let Some(b) = self.body.as_mut() {
                    apply_velocity_event(b, &Event::OwnVelocity(vx, vy, vz));
                }
            }
            Event::Explosion { x, y, z, power, blocks, velocity } => {
                if let Some(w) = self.world.as_mut() {
                    self.particles.settings.camera = self.pos;
                    let rec = mc_core::world::ExplosionRecord { x, y, z, power, blocks, velocities: Vec::new() };
                    self.particles.explosion(w, &rec);
                }
                if let Some(b) = self.body.as_mut() {
                    apply_velocity_event(b, &Event::Explosion { x, y, z, power, blocks: Vec::new(), velocity });
                }
            }
            Event::Pickup { entity, hidden, collector } => {
                // the collector is the entity with that id if the client has it, else the player (`minecraft.player`)
                let who = (collector != r.info.entity_id && r.net.entities.map.contains_key(&collector)).then_some(collector);
                self.pickup_effect(*entity, hidden, who);
            }
            Event::Attach { rider, vehicle } => {
                if rider == r.info.entity_id {
                    if vehicle >= 0 {
                        // handleAttachEntity: `startRiding`, and the hint of how to get off, `setOverlayMessage(text, false)` (white, the
                        // record's overlay above the hotbar): only the first time (`var2.vehicle == null`) and for a vehicle the client
                        // has (`var3 != null`); the key is the sneak key (`keyBindings[7]`, `GameOptions.getKeyName`)
                        if mount_hint_due(r.vehicle.is_none(), r.net.entities.map.contains_key(&vehicle)) {
                            let key = crate::keys::name(ctx.options.keys[7].code);
                            let text = ctx.lang.translate_format("mount.onboard", &[key.as_str()]);
                            self.player.borrow_mut().set_overlay_message(&text, MOUNT_HINT_TINTED);
                        }
                        r.vehicle = Some(vehicle);
                    } else if let Some(old) = r.vehicle.take() {
                        // `startRiding(null)`: put on top of the vehicle it leaves
                        if let (Some(e), Some(b)) = (r.net.entities.map.get(&old), self.body.as_mut()) {
                            let vb = e.entity.base();
                            let (yaw, pitch) = (b.base.yaw, b.living.pitch);
                            World::update_position_and_angles(&mut b.base, &mut b.living, vb.x, vb.shape.max_y + 1.62, vb.z, yaw, pitch);
                            self.pos = (b.base.x, b.base.y, b.base.z);
                        }
                        self.walk = WalkClient::default();
                    }
                }
            }
        }
    }

    /// `PlayerEntity.interact(target)` (`attack` with `attack`) on the client's own copy of the entity, after the packet went out
    /// (`ClientPlayerInteractionManager.interactEntity` / `attackEntity`). True when `interact` took the click. The camera's angles are
    /// the body's at once (a blow's knockback follows where the mouse looks); the hand keeps its stack when it only changed in size or damage
    /// (Java holds the same object).
    fn predict_entity_click(&mut self, id: i32, attack: bool) -> bool {
        let (yaw, pitch) = (self.yaw, self.pitch);
        if let Some(b) = self.body.as_mut() {
            b.base.yaw = yaw;
            b.living.pitch = pitch;
        }
        let taken = self
            .remote_parts(|r, w, b| {
                if attack {
                    r.net.entities.predict_attack(w, b, id);
                    false
                } else {
                    r.net.entities.predict_interact(w, b, id)
                }
            })
            .unwrap_or(false);
        let (sel, stack) = {
            let p = self.player.borrow();
            (p.selected, p.selected_stack().cloned())
        };
        if let Some(s) = stack {
            self.hand.adopt_in_place(sel, &s);
        }
        taken
    }

    /// The stack in the selected slot after the client's own call worked on it IN PLACE (a tool worn by a block, a bow worn by its shot, a
    /// flower pot's plant): Java holds the same object, so `ItemInHandRenderer.tick` does not take it for another item.
    fn adopt_selected_in_place(&mut self) {
        let (sel, stack) = {
            let p = self.player.borrow();
            (p.selected, p.selected_stack().cloned())
        };
        if let Some(s) = stack {
            self.hand.adopt_in_place(sel, &s);
        }
    }

    /// Left click in a server game: an entity is attacked (`attackEntity`); a block starts to be mined (`startMiningBlock`).
    pub(super) fn remote_break_block(&mut self) {
        // SPECTATOR: no swing, no attack, no mining
        if self.is_spectator() {
            return;
        }
        // `handleMouseClick(0)`: `player.swingArm()` whatever the crosshair is on
        self.swing_arm();
        // an entity under the crosshair (nearer than the block) is attacked: `attackEntity`
        if let Some(id) = self.pick_remote_entity() {
            let slot = self.player.borrow().selected as i32;
            if let Some(r) = self.remote.as_mut() {
                r.inter.attack_entity(&mut r.net, slot, id);
            }
            self.predict_entity_click(id, true);
            return;
        }
        let creative = self.player.borrow().creative;
        let Some(h) = self.target else {
            // `crosshairTarget == null`: `if (hasAttackCooldown()) attackCooldown = 10`
            if !creative {
                self.attack_cooldown = 10;
            }
            return;
        };
        self.remote_parts(|r, w, b| r.inter.start(&mut r.net, w, b, creative, h.x, h.y, h.z, h.face));
        self.adopt_selected_in_place();
    }

    /// Right click in a server game (`handleMouseClick(1)` for a block): `useBlock` sends the click with the held stack and runs the
    /// held block item's `useOn` on the client's own world (the block is there and one less in the hand at once, P8-6); what the
    /// other blocks and items do comes back as the server's changes. A click the client would not have used (food, a bow) is also
    /// the item used in the air (`useItem`).
    pub(super) fn remote_use_item(&mut self) {
        if self.is_dead() || self.is_spectator() {
            return;
        }
        // `useKeyCooldown = 4`: holding the button repeats the use every fourth tick
        self.use_key_cooldown = 4;
        let held = self.player.borrow().selected_stack().cloned();
        let slot = self.player.borrow().selected as i32;
        let sneaking = self.sneaking;
        // `interactEntity` first: the entity under the crosshair gets the click (the crosshair is on the entity, so the block behind
        // it is not used); when `player.interact` answers true on the client's copy of it (a lead, a feeding, a milking, a cart, a villager ...)
        // the held item is not used in the air as well
        let mut entity_hit = false;
        if super::trace_p86() {
            if let Some(r) = self.remote.as_ref() {
                let near: Vec<String> = r.net.entities.map.iter().filter(|(_, e)| (e.entity.base().x - self.pos.0).abs() < 6.0 && (e.entity.base().z - self.pos.2).abs() < 6.0).map(|(id, e)| format!("{id}@{:.2},{:.2},{:.2}", e.entity.base().x, e.entity.base().y, e.entity.base().z)).collect();
                eprintln!("[client] click from {:?} yaw {} pitch {}: entities near {near:?}", self.pos, self.yaw, self.pitch);
            }
        }
        if let Some(id) = self.pick_remote_entity() {
            if let Some(r) = self.remote.as_mut() {
                r.inter.interact_entity(&mut r.net, slot, id);
            }
            if self.predict_entity_click(id, false) {
                return;
            }
            entity_hit = true;
        }
        // (the hand may be another stack now: the shears wore, the lead was used up)
        let held = if entity_hit { self.player.borrow().selected_stack().cloned() } else { held };
        let mut in_air = true;
        // (the in-air use went out inside `right_click_block`, after the block click)
        let mut air_sent = false;
        if let Some(h) = self.target.filter(|_| !entity_hit) {
            let id = self.world.as_ref().and_then(|w| w.chunk(h.x >> 4, h.z >> 4)).map_or(0, |c| c.get_block(h.x & 15, h.y, h.z & 15));
            if id != 0 {
                eprintln!("[client] use on block {id} at {},{},{} face {} with {:?}", h.x, h.y, h.z, h.face, held.as_ref().map(|s| s.id));
                // (the client's own `Block.use` and `BlockItem.onPlace` predict the result: a placeable block or a block with a
                // use is taken as used here)
                let meta = self.world.as_deref_mut().map_or(0, |w| w.get_block_metadata(h.x, h.y, h.z));
                let block_uses = !(sneaking && held.is_some()) && Self::block_has_use(id, meta, held.as_ref());
                // `useBlock`: no `use` happened and the held item is a `BlockItem`: `onPlace` refuses a cell with an entity in it (the
                // client's own player too) and then no click is sent; the click falls through to `useItem`. The held item's client
                // `useOn` (an eye of ender, a bed ...) decides whether `useItem` follows; `right_click_block` sends its in-air use then.
                // (the camera's angles are the player's at once: a door faces where the mouse looks, not where the last tick did)
                if let Some(b) = self.body.as_deref_mut() {
                    b.base.yaw = self.yaw;
                    b.living.pitch = self.pitch;
                }
                // `useBlock`: the client's own `Block.use` first (unless sneaking with a stack): redstone ore sparks and lights, a dragon egg shows
                // its trail
                if !(sneaking && held.is_some()) {
                    if let Some(w) = self.world.as_deref_mut() {
                        w.client_block_touched(h.x, h.y, h.z);
                    }
                }
                // `Block.use` of the blocks with no `isMultiplayer` guard (a door, a gate, a button, a repeater, a cake, a flower pot ...) runs
                // before the packet is made: the packet carries the stack as that left it (`player.inventory.getSelectedItem()`)
                let mut held_now = held.clone();
                if block_uses {
                    let yaw = self.yaw;
                    self.remote_parts(|_, w, b| w.client_block_use(h.x, h.y, h.z, yaw, b));
                    held_now = self.player.borrow().selected_stack().cloned();
                    // (the stack object stays in the slot, worn or smaller: the hand does not take it for another item)
                    if let Some(s) = held_now.as_ref() {
                        let sel = self.player.borrow().selected;
                        self.hand.adopt_in_place(sel, s);
                    }
                }
                let click = match (self.remote.as_mut(), self.world.as_deref_mut()) {
                    (Some(r), Some(w)) => right_click_block(&mut r.inter, &mut r.net, w, self.body.as_deref_mut(), slot, &held_now, block_uses, (h.x, h.y, h.z, h.face), (h.fx, h.fy, h.fz)),
                    _ => RightClick::default(),
                };
                air_sent = click.air;
                // the client's own `CommandBlock.use`: `player.openSignEditor(blockEntity)` opens the command block editor
                if block_uses && id == 137 {
                    self.open_sign_editor(1, h.x, h.y, h.z);
                }
                // the client's own `Block.use` of a wooden door, a trap door or a fence gate plays its world event 1003 for the
                // player (the server sends it to the others only)
                if block_uses && matches!(id, 64 | 96 | 107) {
                    let ev = EntityEvent::WorldEvent { event: 1003, x: h.x, y: h.y, z: h.z, data: 0, except: None };
                    let camera = self.pos;
                    let rng = &self.drop_random;
                    crate::sound::with(|e| super::audio::play_event(e, camera, &ev, rng));
                }
                // `Minecraft.handleMouseClick` after `useBlock`: a stack the client's `useOn` used up leaves the slot (a creative player's was
                // restored by `useBlock`), and the hand drops when the count changed or in creative (`onBlockUsed`)
                let creative = self.player.borrow().creative;
                let mut hand_drop = false;
                if let Some(before) = held.as_ref() {
                    let after = click.used.as_ref().filter(|_| !creative);
                    // (the stack the client's `Block.use` used up: `Minecraft.handleMouseClick` reads the same object's size afterwards)
                    let size_now = held_now.as_ref().map_or(0, |s| s.size);
                    hand_drop = block_click_hand(before.size, after.map_or(size_now, |a| a.size), creative);
                    if let Some(after) = after {
                        let mut p = self.player.borrow_mut();
                        let sel = p.selected;
                        p.inv.items[sel] = if after.size == 0 { None } else { Some(after.clone()) };
                        if after.size > 0 {
                            self.hand.adopt_in_place(sel, after);
                        }
                    }
                }
                if hand_drop {
                    self.hand.on_item_used();
                }
                if click.took {
                    in_air = false;
                    self.swing_arm();
                }
            }
        }
        if in_air && held.is_some() {
            // (what `startUsing` would start on the client: the items that are used for a while, and only when they do start:
            // `setItemInUse` is what `stopUsingHand` answers to, so a creative player's food is not in use)
            let start = held.as_ref().and_then(|s| self.start_using_timer(s));
            let timed = start.is_some();
            // `useItem` answers true (and the hand drops) only when `startUsing` hands back another stack: `FoodItem.startUsing`
            // returns the same one, so eating never drops the hand
            let food = held.as_ref().is_some_and(|s| mc_core::world::mining::food(s.id).is_some());
            if let Some(r) = self.remote.as_mut() {
                if !air_sent {
                    r.inter.use_item(&mut r.net, slot, &held);
                }
                r.using = timed;
                // `Item.startUsing` on the client: `setItemInUse(stack, duration)` unless it is the stack in use already
                if r.use_state.is_none() {
                    r.use_state = start.map(|t| (slot as usize, t));
                }
            }
            // `startUsing` of the items that act on the client's own world or stack (after the packet went out): `useItem` answers true
            // (the hand drops) only when it handed back another stack or one of another size
            // (`useItem` false for the rest: nothing handed back, no hand bump)
            let changed = held.as_ref().and_then(|s| self.client_start_using(s)).unwrap_or(false);
            self.sync_use_to_body();
            if in_air_use_drops_hand(changed, food) {
                self.hand.on_item_used();
            }
            // `Item.startUsing` of a book and quill / a written book: `openEditBookScreen`
            if held.as_ref().is_some_and(|s| matches!(s.id, 386 | 387)) {
                self.open_edit_book_screen();
            }
            if held.as_ref().is_some_and(|s| s.id == 346) {
                self.client_use_rod();
            }
        }
    }

    /// `Item.startUsing` of the held item on the client's own world and stack, for what `ClientPlayerInteractionManager.useItem` stores:
    /// it answers true (and `Minecraft.handleMouseClick` drops the hand, `onItemUsed`) only when the item handed back another stack or one of
    /// another size (`air_use`). Some(that answer) for a bucket, a lily pad, a boat, a glass bottle, an armour piece (put on at once), the
    /// thrown items (one less outside creative; nothing is thrown here, `isMultiplayer`) and an empty map; None for every other item - its
    /// `startUsing` hands back the same stack (food, a bow, a sword, a rod, a book, a spawn egg ...): no bump, no swing.
    fn client_start_using(&mut self, s: &ItemStack) -> Option<bool> {
        let kind = air_use(s.id, s.metadata)?;
        // (the camera's angles are the player's at once: the mouse turns it between ticks)
        let (yaw, pitch) = (self.yaw, self.pitch);
        if let Some(b) = self.body.as_mut() {
            b.base.yaw = yaw;
            b.living.pitch = pitch;
        }
        let id = s.id;
        self.remote_parts(|r, w, b| match kind {
            AirUse::Bucket => w.player_use_bucket(b),
            AirUse::LilyPad => w.player_use_lily_pad(b),
            AirUse::Bottle => w.player_use_glass_bottle(b),
            AirUse::Armor => w.player_equip_armor(b),
            // (`EmptyMapItem.startUsing` on the client's world: the filled map (`getSavedDataCount("map")` of the client's own storage) is in the
            // hand at once, or added to the inventory beside the smaller stack; the server's slots then say the same or its own id)
            AirUse::Map => w.client_use_empty_map(b),
            AirUse::Boat => {
                let shapes = entity_shapes(&r.net);
                w.player_use_boat_among(b, &shapes)
            }
            _ => throw_item(w, b, id),
        })
    }

    /// `FishingRodItem.startUsing` on the client (`isMultiplayer`): with no bobber out the cast plays its sound
    /// (`random.bow`, 0.5, `0.4F / (random.nextFloat() * 0.4F + 0.8F)`) and no bobber is made; with one out `retrieve()` does nothing
    /// (the server's remove packet takes the bobber away); the arm swings either way.
    fn client_use_rod(&mut self) {
        if self.body.as_ref().is_some_and(|b| b.fish_hook.is_none()) {
            // S2: `world.playSound((Entity)player, "random.bow", 0.5F, pitch)` is `World.playSound(entity, ...)`, which only calls the
            // client's empty listener: silent here (the server's packet 62 is what is heard). The pitch draw is still made.
            let _pitch = 0.4f32 / (self.drop_random.next_float() * 0.4f32 + 0.8f32);
        }
        self.swing_arm();
    }

    /// `Item.startUsing` of the held stack on the client's player: the timer of `setItemInUse` when it uses the item for a while
    /// (food it can eat, a drink, a drawn bow, a raised sword), else none.
    fn start_using_timer(&self, s: &ItemStack) -> Option<i32> {
        let b = self.body.as_ref()?;
        match s.id {
            id if mc_core::world::mining::food(id).is_some() => {
                let always = mc_core::world::mining::food(id).is_some_and(|f| f.4);
                food_use_timer(b.food_level, b.abilities.invulnerable, always)
            }
            335 => Some(32),
            373 if !mc_core::potion::is_splash(s.metadata) => Some(32),
            // BowItem.startUsing: `creativeMode || inventory.contains(arrow)`
            261 => {
                let p = self.player.borrow();
                (p.creative || p.inv.items.iter().any(|s| s.as_ref().is_some_and(|s| s.id == 262))).then_some(72000)
            }
            267 | 268 | 272 | 276 | 283 => Some(72000),
            _ => None,
        }
    }

    /// `itemInUse` / `itemUseTimer` of the body from the client's use state: the hand and the third-person model draw the raised sword,
    /// the drawn bow and the eaten food from the body (`PlayerEntity.getItemInUse`, `getItemInUseCount`), as the sandbox's do.
    pub(super) fn sync_use_to_body(&mut self) {
        let state = self.remote.as_ref().and_then(|r| r.use_state);
        if let Some(b) = self.body.as_mut() {
            match state {
                Some((slot, timer)) => {
                    b.item_in_use = Some(slot);
                    b.item_use_timer = timer;
                }
                None => {
                    b.item_in_use = None;
                    b.item_use_timer = 0;
                }
            }
        }
    }

    /// `Respawn` of the death screen: `ClientStatusPacket(1)`.
    pub(super) fn remote_respawn(&mut self) {
        if let Some(r) = self.remote.as_mut() {
            r.net.send_respawn();
        }
    }
}

impl Game {
    /// `world.getScoreboard()`: the server's (packets 206 to 209), or a scene's.
    pub(super) fn scoreboard(&self) -> Option<&std::rc::Rc<std::cell::RefCell<mc_core::scoreboard::Scoreboard>>> {
        self.remote.as_ref().map(|r| &r.net.scoreboard).or(self.scene_scoreboard.as_ref())
    }

    /// `scoreboard=` of a viewed scene (GUI-AUDIT, SceneShot's `SceneScoreboard`): see [`crate::hud_scene::build_scoreboard`].
    pub fn set_scene_scoreboard(&mut self, spec: &str) {
        let sb = crate::hud_scene::build_scoreboard(spec).unwrap_or_else(|e| crate::fatal(&format!("scoreboard: {e}")));
        self.scene_scoreboard = Some(std::rc::Rc::new(std::cell::RefCell::new(sb)));
    }

    /// `plist=<max>;<name>:<ping>;...` of a viewed scene: the player list is drawn (as with the key held) for these players.
    pub fn set_scene_player_list(&mut self, spec: &str) {
        let mut it = spec.split(';');
        let max = it.next().and_then(|m| m.trim().parse::<i32>().ok()).unwrap_or_else(|| crate::fatal("plist=<max>;<name>:<ping>;..."));
        let players = it
            .filter(|p| !p.trim().is_empty())
            .map(|p| {
                let (n, ping) = p.trim().split_once(':').unwrap_or_else(|| crate::fatal("plist=<max>;<name>:<ping>;..."));
                (n.to_string(), ping.parse::<i32>().unwrap_or(0))
            })
            .collect();
        self.scene_list = Some((max, players));
    }

    /// `GameGui.renderSidebarObjective` for the objective in display slot 1: the title bar, and the scores (up to 15) as rows from the bottom
    /// of the right edge up, each owner's team display name and the score in red. (In the original the method's parameters are called
    /// `width, height` but receive the screen's height and width: its centre line is the screen's vertical middle.)
    pub(super) fn render_sidebar(&self, ctx: &mut Ctx, width: i32, height: i32) {
        let Some(sb) = self.scoreboard() else { return };
        let sb = sb.borrow();
        let Some(obj) = sb.get_display_objective(1) else { return };
        let scores = sb.scores_of_objective(obj);
        if scores.len() > 15 {
            return;
        }
        let fh = ctx.font.font_height;
        let title = sb.objective(obj).display_name.to_string_lossy();
        let team_name = |sb: &mc_core::scoreboard::Scoreboard, owner: &mc_jvm::JString| match sb.team_of_member(owner) {
            Some(t) => sb.team(t).member_display_name(&owner.to_string_lossy()),
            None => owner.to_string_lossy(),
        };
        let mut widest = ctx.font.width(&title);
        for (owner, value) in &scores {
            let line = format!("{}: \u{a7}c{value}", team_name(&sb, owner));
            widest = widest.max(ctx.font.width(&line));
        }
        let total = scores.len() as i32 * fh;
        let y_mid = height / 2 + total / 3;
        let margin = 3;
        let left = width - widest - margin;
        let n = scores.len() as i32;
        for (i, (owner, value)) in scores.iter().enumerate() {
            let row = i as i32 + 1;
            let name = team_name(&sb, owner);
            let points = format!("\u{a7}c{value}");
            let y = y_mid - row * fh;
            let right = width - margin + 2;
            crate::gui::fill(&mut ctx.tess, left - 2, y, right, y + fh, 1342177280);
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, &name, left, y, 553648127, false);
            let w = ctx.font.width(&points);
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, &points, right - w, y, 553648127, false);
            if row == n {
                crate::gui::fill(&mut ctx.tess, left - 2, y - fh - 1, right, y - 1, 1610612736);
                crate::gui::fill(&mut ctx.tess, left - 2, y - 1, right, y, 1342177280);
                let w = ctx.font.width(&title);
                ctx.font.draw(&mut ctx.res, &mut ctx.tess, &title, left + widest / 2 - w / 2, y - fh, 553648127, false);
            }
        }
    }

    /// `GameGui.render`'s player list (the key held, a server game): the names in columns of at most 20 slots, each with its team's display
    /// name, its score of the list objective (display slot 0) and its ping bars. The integrated server's game shows it only with other
    /// players online or a list objective.
    pub(super) fn render_player_list(&self, ctx: &mut Ctx, width: i32) {
        // (a server game's table, or a scene's `plist=`, whose key is held)
        let mut spectators: Vec<String> = Vec::new();
        let (players, max, integrated): (Vec<(String, i32)>, i32, bool) = match (self.remote.as_ref(), self.scene_list.as_ref()) {
            (Some(r), _) => {
                if !self.list_playing || !ctx.keys_down.contains(&ctx.options.keys[11].code) {
                    return;
                }
                let mut v: Vec<(String, i32)> = r.net.online.iter().map(|o| (o.name.clone(), o.ping)).collect();
                // (SPECTATOR, `MCRS|Spec`: the spectators last, in grey; the order is otherwise the order they came in)
                if !r.net.spectators.is_empty() {
                    spectators = r.net.spectators.clone();
                    v.sort_by_key(|(n, _)| spectators.contains(n));
                }
                (v, r.info.max_players, ctx.integrated)
            }
            (None, Some((max, players))) => (players.clone(), *max, true),
            _ => return,
        };
        let scoreboard = self.scoreboard();
        let list_objective = scoreboard.and_then(|s| s.borrow().get_display_objective(0));
        if integrated && players.len() <= 1 && list_objective.is_none() {
            return;
        }
        let mut rows = max;
        let mut columns = 1;
        while rows > 20 {
            columns += 1;
            rows = (max + columns - 1) / columns;
        }
        let mut cell = 300 / columns;
        if cell > 150 {
            cell = 150;
        }
        // TAB-PING: the numbers need their room, so a column is 150 wide as far as the screen allows (vanilla's 300 in all: see `tab_ping`)
        let ping_on = crate::settings_store::tab_ping_number();
        if ping_on {
            cell = cell.max(150.min((width - 20) / columns));
        }
        let left = (width - columns * cell) / 2;
        let top = 10;
        // (the state `GameGui.render` is in after the chat: blending on, the alpha test off)
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Disable(gl::ALPHA_TEST);
        }
        crate::gui::fill(&mut ctx.tess, left - 1, top - 1, left + cell * columns, top + 9 * rows, i32::MIN);
        for i in 0..max {
            let x = left + i % columns * cell;
            let y = top + i / columns * 9;
            crate::gui::fill(&mut ctx.tess, x, y, x + cell - 1, y + 8, 553648127);
            unsafe {
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
                gl::Enable(gl::ALPHA_TEST);
            }
            if let Some((name, ping)) = players.get(i as usize) {
                let owner = mc_jvm::JString::from(name.as_str());
                let display = scoreboard
                    .and_then(|s| {
                        let sb = s.borrow();
                        sb.team_of_member(&owner).map(|t| sb.team(t).member_display_name(name))
                    })
                    .unwrap_or_else(|| name.clone());
                let display = if spectators.contains(name) { format!("{}7{display}", char::from(0xa7u8)) } else { display };
                ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &display, x, y, 16777215);
                // (VOICE: a speaker after the name of a player who talks, a red one for a player the listener muted; the scores and the ping make room)
                let voice_icon = crate::voice::head_icon(name);
                let name_end = x + ctx.font.width(&display) + if voice_icon.is_some() { crate::voice::icons::SIZE + 3 } else { 0 };
                if let Some(icon) = voice_icon {
                    crate::voice::icons::draw_head(&mut ctx.tess, icon, x + ctx.font.width(&display) + 2, y);
                }
                // TAB-PING: the ping in ms, right-aligned just left of the bars (2 px from them); dropped when the name leaves no room
                let ping_draw = ping_on.then(|| crate::tab_ping::label(*ping)).flatten().and_then(|text| {
                    let left = x + cell - 14 - ctx.font.width(&text);
                    (left - 4 > name_end).then_some((text, left))
                });
                let score_right = ping_draw.as_ref().map_or(x + cell - 12 - 5, |(_, left)| left - 4);
                if let Some(obj) = list_objective {
                    let from = name_end + 5;
                    let to = score_right;
                    if to - from > 5 {
                        // (`getScore(name, objective)` makes a zero score for a player that has none)
                        let value = scoreboard.map_or(0, |s| s.borrow_mut().get_score(&owner, obj));
                        let text = format!("\u{a7}e{value}");
                        let w = ctx.font.width(&text);
                        ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &text, to - w, y, 16777215);
                    }
                }
                if let Some((text, left)) = &ping_draw {
                    ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, text, *left, y, 16777215);
                }
                unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
                ctx.bind("textures/gui/icons.png");
                let bars = if *ping < 0 {
                    5
                } else if *ping < 150 {
                    0
                } else if *ping < 300 {
                    1
                } else if *ping < 600 {
                    2
                } else if *ping < 1000 {
                    3
                } else {
                    4
                };
                crate::gui::draw_texture(&mut ctx.tess, 100.0, x + cell - 12, y, 0, 176 + bars * 8, 10, 8);
            }
        }
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::LIGHTING);
            gl::Enable(gl::ALPHA_TEST);
            gl::Disable(gl::BLEND);
        }
    }

    /// `GameGui.render`: the chat above the hotbar, with the origin moved to `(0, height - 48)`.
    pub(super) fn render_chat(&self, ctx: &mut Ctx, height: i32) {
        let chat = ctx.chat.clone();
        if chat.borrow().is_empty() {
            return;
        }
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Disable(gl::ALPHA_TEST);
            gl::PushMatrix();
            gl::Translatef(0.0, (height - 48) as f32, 0.0);
        }
        chat.borrow().render(ctx);
        unsafe {
            gl::PopMatrix();
            gl::Enable(gl::ALPHA_TEST);
            gl::Disable(gl::BLEND);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    /// The rider's input fields as the server gets them (`KeyboardInput.tick`, then `mobTick`'s `*= 0.98F`).
    #[test]
    fn a_riders_input_is_scaled_by_0_98_after_the_sneak_factor() {
        use super::ride_input;
        let none = WalkKeys::default();
        assert_eq!(ride_input(&none), (0.0, 0.0));
        assert_eq!(ride_input(&WalkKeys { forward: true, ..none }), (0.0, 0.98f32));
        assert_eq!(ride_input(&WalkKeys { back: true, ..none }), (0.0, -0.98f32));
        assert_eq!(ride_input(&WalkKeys { forward: true, back: true, ..none }), (0.0, 0.0));
        assert_eq!(ride_input(&WalkKeys { left: true, ..none }), (0.98f32, 0.0));
        assert_eq!(ride_input(&WalkKeys { right: true, ..none }), (-0.98f32, 0.0));
        // (the sneak key makes it 0.3 first: `(float)(1.0F * 0.3)`)
        assert_eq!(ride_input(&WalkKeys { forward: true, left: true, sneak: true, ..none }), (0.3f32 * 0.98f32, 0.3f32 * 0.98f32));
    }

    use super::*;

    /// 1.6.4 `Minecraft.setWorld` (a respawn into another dimension): a music disc stops and the old dimension's particles go.
    #[test]
    fn a_dimension_change_stops_the_record_and_empties_the_particles() {
        use crate::particles::{fx::Rnd, kinds, ParticleManager};
        crate::sound::install_test_engine_with_record();
        crate::sound::with(|e| e.play_record(Some("cat"), 1.0, 2.0, 3.0));
        assert!(crate::sound::test_record_playing(), "the disc plays");
        let mut pm = ParticleManager::new(1);
        let (own, math) = (mc_jvm::JavaRandom::new(1), mc_jvm::JavaRandom::new(2));
        pm.add(kinds::smoke(Rnd { own: &own, math: &math }, 1.0, 64.0, 1.0, 0.0, 0.0, 0.0, 1.0));
        assert_eq!(pm.counts().iter().sum::<usize>(), 1);
        old_world_leaves(&mut pm);
        assert!(!crate::sound::test_record_playing(), "the disc ends with the old world");
        assert_eq!(pm.counts(), [0; 4]);
        // (nothing playing, nothing in the layers: it is a no-op and does not crash)
        old_world_leaves(&mut pm);
    }

    /// D232 (play-test 2: "in the End, block breaks and places are not shown until a server restart"): the world made for a dimension of a
    /// respawn packet follows the changes its block packets make, as the first world does - without it they were stored and never meshed.
    #[test]
    fn a_client_world_of_every_dimension_tracks_its_changes_for_the_renderer() {
        for dimension in [-1, 0, 1] {
            let info = LoginInfo { entity_id: 1, game_mode: 0, hardcore: false, dimension, difficulty: 1, max_players: 20, generator: String::new() };
            let mut w = client_world(&info);
            assert!(w.track_dirty, "dimension {dimension}");
            w.insert_chunk(Chunk::empty(0, 0));
            assert!(crate::net_client::chunks::set_block(&mut w, 3, 60, 4, 20, 0));
            assert_eq!(w.dirty, vec![(3, 60, 4)], "dimension {dimension}");
        }
    }

    /// D232: a piston of a server game (block event 54) makes its moving blocks on the client - the block entities the server never
    /// sends - which advance with the client's ticks and end as the head and the pushed block.
    #[test]
    fn a_piston_block_event_makes_the_moving_blocks_on_the_client() {
        let info = LoginInfo { entity_id: 1, game_mode: 0, hardcore: false, dimension: 0, difficulty: 1, max_players: 20, generator: String::new() };
        let mut w = client_world(&info);
        w.insert_chunk(Chunk::empty(0, 0));
        use crate::net_client::chunks::set_block;
        set_block(&mut w, 5, 4, 5, 33, 1);
        set_block(&mut w, 5, 5, 5, 1, 0);
        assert!(w.client_block_event(5, 4, 5, 33, 0, 1));
        // (the piston became the head's moving block and the stone its own, one block up)
        assert_eq!(w.moving_list.len(), 2);
        assert_eq!(w.get_block(5, 5, 5), 36);
        assert_eq!(w.get_block(5, 6, 5), 36);
        w.client_tick_block_entities();
        w.client_tick_block_entities();
        w.client_tick_block_entities();
        assert_eq!(w.moving_list.len(), 0);
        assert_eq!((w.get_block(5, 5, 5), w.get_block(5, 6, 5)), (34, 1));
        assert_eq!(w.get_block(5, 4, 5), 33);
        // (no dust and no item entity from a client's copy of the event)
        assert!(w.entity_map.is_empty());
    }

    /// The server's packet 43 sets the level the enchanting table's and the anvil's screens test (the shared player's).
    #[test]
    fn the_servers_experience_packet_sets_the_shared_players_level() {
        let player = std::rc::Rc::new(std::cell::RefCell::new(crate::player::SandboxPlayer::new()));
        let mut b = make_remote_body("Leveller", false);
        assert_eq!(player.borrow().xp_level, 0);
        apply_xp(Some(&mut b), &player, 0.5, 100, 7);
        assert_eq!((b.xp_progress, b.xp, b.xp_level), (0.5, 100, 7));
        assert_eq!(player.borrow().xp_level, 7);
        apply_xp(None, &player, 0.0, 0, 3);
        assert_eq!(player.borrow().xp_level, 3);
    }

    /// A flat client world (stone under y = 64) with the body standing on it, the world marked `isMultiplayer`.
    fn flat_client_world() -> (World, Box<PlayerEntity>) {
        let mut w = World::new(true);
        w.is_multiplayer = true;
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in 0..2 {
            for cz in 0..2 {
                w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        let mut b = survival::make_body(&mut w, "Tester", (8, 64, 8), false);
        for _ in 0..10 {
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
        }
        assert!(b.base.on_ground);
        (w, b)
    }


    fn totals(b: &PlayerEntity) -> std::collections::HashMap<i32, i32> {
        let mut m = std::collections::HashMap::new();
        for (stat, n) in b.local_stats.as_ref().expect("a counting body") {
            *m.entry(*stat).or_insert(0) += n;
        }
        m
    }

    #[test]
    fn the_client_body_counts_its_local_statistics() {
        use mc_core::stats::*;
        let (mut w, mut b) = flat_client_world();
        b.local_stats = Some(Vec::new());
        // twenty ticks of walking: 20 "minutes played" (ticks) and centimetres walked; nothing else
        for _ in 0..20 {
            w.player_travel_input(&mut b, 1.0, 0.0, false, false, false);
        }
        let t = totals(&b);
        assert_eq!(t.get(&MINUTES_PLAYED), Some(&20));
        let walked = t.get(&CM_WALKED).copied().unwrap_or(0);
        // 0.2158 m per tick at the start, up to ~0.21 m: about 4 m in 20 ticks
        assert!((300..500).contains(&walked), "walked {walked} cm: {t:?}");
        assert!(!t.contains_key(&JUMPS) && !t.contains_key(&CM_FLOWN) && !t.contains_key(&CM_FALLEN), "{t:?}");
        // a jump: one JUMPS for the leap (the cooldown keeps the next one 10 ticks away)
        b.local_stats = Some(Vec::new());
        for _ in 0..6 {
            w.player_travel_input(&mut b, 0.0, 0.0, true, false, false);
        }
        let t = totals(&b);
        assert_eq!(t.get(&JUMPS), Some(&1), "{t:?}");
        assert_eq!(t.get(&MINUTES_PLAYED), Some(&6));
    }

    /// `FoodItem.startUsing` -> `canEat(alwaysEdible)`: in creative (`invulnerable`, `GameMode.apply`) nothing starts, hungry or
    /// not; in survival the food starts for 32 ticks when it is hungry, or when it is always edible.
    #[test]
    fn a_creative_player_starts_no_use_of_food() {
        assert_eq!(food_use_timer(0, true, false), None, "creative, hungry");
        assert_eq!(food_use_timer(0, true, true), None, "creative, always edible");
        assert_eq!(food_use_timer(19, false, false), Some(32));
        assert_eq!(food_use_timer(20, false, false), None, "full, not always edible");
        assert_eq!(food_use_timer(20, false, true), Some(32), "a golden apple is eaten at any hunger");
    }

    /// `GameGui.setOverlayMessage(text, false)` for the mount hint: `Press LSHIFT to dismount` (`mount.onboard`, the sneak key's
    /// name), white, 60 ticks, faded over the last 20 (the overlay's counter goes down a tick at a time).
    #[test]
    fn the_mount_hint_is_the_overlay_message_for_60_ticks() {
        let lang = crate::lang::Lang::load(b"mount.onboard=Press %1$s to dismount\n");
        let text = lang.translate_format("mount.onboard", &["LSHIFT"]);
        assert_eq!(text, "Press LSHIFT to dismount");
        let mut p = crate::player::SandboxPlayer::new();
        p.set_overlay_message(&text, MOUNT_HINT_TINTED);
        assert_eq!((p.overlay_message.as_str(), p.overlay_cooldown, p.overlay_tinted), (text.as_str(), 60, false));
        for _ in 0..59 {
            p.gui_tick();
        }
        assert_eq!(p.overlay_cooldown, 1, "still shown on the 59th tick");
        p.gui_tick();
        assert_eq!(p.overlay_cooldown, 0, "gone after 60 ticks");
    }

    /// The hint is due only for a first mount on a vehicle the client has.
    #[test]
    fn the_mount_hint_is_due_once_for_a_known_vehicle() {
        assert!(mount_hint_due(true, true));
        assert!(!mount_hint_due(false, true), "already riding");
        assert!(!mount_hint_due(true, false), "a vehicle the client does not have");
    }

    /// The hand drops after an in-air use only when the use changed the stack, and never for food.
    #[test]
    fn eating_does_not_drop_the_hand() {
        assert!(in_air_use_drops_hand(true, false), "a use that changed the stack");
        assert!(!in_air_use_drops_hand(true, true), "food: `startUsing` gives the same stack");
        assert!(!in_air_use_drops_hand(false, false), "no use");
    }

    /// P8-8: aiming at air, `Minecraft.handleMouseClick(1)` only runs `useItem`, and the hand drops (`onItemUsed`) only when `startUsing`
    /// handed back another stack or one of another size; it never swings. A block, a tool, a sword, food, a bow, a rod, a book ... hand back
    /// the same stack: nothing happens to the hand.
    #[test]
    fn only_the_items_that_hand_back_another_stack_drop_the_hand_in_the_air() {
        for id in [1, 4, 17, 45, 50, 256, 259, 260, 328, 329, 396, 261, 267, 282, 297, 322, 323, 324, 346, 355, 359, 364, 381, 383, 386, 387, 397, 2256, 335] {
            assert_eq!(air_use(id, 0), None, "{id}");
        }
        for (id, kind) in [(325, AirUse::Bucket), (326, AirUse::Bucket), (327, AirUse::Bucket), (111, AirUse::LilyPad), (333, AirUse::Boat), (374, AirUse::Bottle)] {
            assert_eq!(air_use(id, 0), Some(kind), "{id}");
        }
        for id in [298, 299, 300, 301, 306, 310, 314, 317] {
            assert_eq!(air_use(id, 0), Some(AirUse::Armor), "{id}");
        }
        for id in [332, 344, 368, 384] {
            assert_eq!(air_use(id, 0), Some(AirUse::Throw), "{id}");
        }
        assert_eq!(air_use(395, 0), Some(AirUse::Map));
        // a drinkable potion is used for a while (the same stack), a splash one is thrown
        assert_eq!(air_use(373, 8261), None);
        assert_eq!(air_use(373, 16421), Some(AirUse::Throw));
    }

    #[test]
    fn a_thrown_item_is_one_less_outside_creative_and_nothing_is_thrown_here() {
        let info = LoginInfo { entity_id: 1, game_mode: 0, hardcore: false, dimension: 0, difficulty: 1, max_players: 20, generator: String::new() };
        let mut w = client_world(&info);
        let mut b = w.new_server_player("t", (8, 64, 8), 0, 0);
        b.selected_slot = 0;
        b.inventory.items[0] = Some(ItemStack::new(332, 2, 0));
        assert!(throw_item(&mut w, &mut b, 332));
        assert_eq!(b.inventory.items[0].as_ref().map(|s| s.size), Some(1));
        assert!(throw_item(&mut w, &mut b, 332));
        assert!(b.inventory.items[0].is_none(), "the last one leaves the slot");
        assert_eq!(w.entity_map.len(), 0, "`if (!world.isMultiplayer) world.addEntity(..)`");
        // creative: the snowball is not used up (useItem false), the ender pearl does nothing at all
        b.abilities.creative_mode = true;
        b.inventory.items[0] = Some(ItemStack::new(332, 2, 0));
        assert!(!throw_item(&mut w, &mut b, 332));
        assert_eq!(b.inventory.items[0].as_ref().map(|s| s.size), Some(2));
        assert!(!throw_item(&mut w, &mut b, 368));
        assert_eq!(b.inventory.items[0].as_ref().map(|s| s.size), Some(2));
    }

    #[test]
    fn a_fall_of_two_blocks_or_more_counts_the_centimetres_fallen() {
        use mc_core::stats::*;
        let (mut w, mut b) = flat_client_world();
        b.local_stats = Some(Vec::new());
        b.base.set_position(8.5, 74.0, 8.5);
        for _ in 0..40 {
            let y0 = b.base.y;
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
            let (dy, ground) = (b.base.y - y0, b.base.on_ground);
            w.player_client_check_fall(&mut b, dy, ground);
        }
        let t = totals(&b);
        let fallen = t.get(&CM_FALLEN).copied().unwrap_or(0);
        // (from y 74 to the standing height of 65.62: about 8 blocks, the landing step itself not counted)
        assert!((700..900).contains(&fallen), "fell about 8 blocks: {t:?}");
        // a short drop (about a block and a half) counts nothing: the statistic starts at 2 blocks
        b.local_stats = Some(Vec::new());
        b.base.set_position(8.5, 67.3, 8.5);
        for _ in 0..20 {
            let y0 = b.base.y;
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
            let (dy, ground) = (b.base.y - y0, b.base.on_ground);
            w.player_client_check_fall(&mut b, dy, ground);
        }
        assert!(!totals(&b).contains_key(&CM_FALLEN));
        // a body that may fly (creative) counts nothing, however far it falls
        b.abilities.allow_flying = true;
        b.local_stats = Some(Vec::new());
        b.base.set_position(8.5, 90.0, 8.5);
        for _ in 0..60 {
            let y0 = b.base.y;
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
            let (dy, ground) = (b.base.y - y0, b.base.on_ground);
            w.player_client_check_fall(&mut b, dy, ground);
        }
        assert!(!totals(&b).contains_key(&CM_FALLEN));
    }

    /// A body made as the game makes it (`client_fall`): `Entity.checkFallDamage`'s accounting runs inside its move, on the move's own `dy` and before the
    /// block collisions (MVAUDIT: the original client's fall distance was off by the sneak eye offset, and a cobweb's reset came before the accrual).
    fn game_body() -> (World, Box<PlayerEntity>) {
        let (w, mut b) = flat_client_world();
        b.living.client_fall = true;
        (w, b)
    }

    /// SPECTATOR: the body of game mode 3 goes through the ground (sneaking while flying lowers it), a creative one stops on it.
    #[test]
    fn a_spectator_body_flies_through_the_ground_and_a_creative_one_does_not() {
        let (mut w, mut b) = game_body();
        apply_mode(&mut b, 3);
        assert!(b.is_spectator() && b.base.no_clip && b.abilities.flying && b.abilities.allow_flying && b.abilities.invulnerable);
        let y0 = b.base.y;
        for _ in 0..40 {
            w.player_travel_input_as(&mut b, 0.0, 0.0, false, true, false, true);
        }
        assert!(b.base.y < y0 - 3.0, "went down through the stone: {} -> {}", y0, b.base.y);
        // (the same sneak in creative flight stops on the floor)
        let (mut w, mut c) = game_body();
        apply_mode(&mut c, 1);
        c.abilities.flying = true;
        for _ in 0..40 {
            w.player_travel_input_as(&mut c, 0.0, 0.0, false, true, false, true);
        }
        assert!(c.base.y > y0 - 1.0, "creative stops at the floor: {} -> {}", y0, c.base.y);
    }

    /// SPECTATOR: a body on the ground keeps flying, and a double jump does not toggle it; leaving the mode ends the flight and the noclip.
    #[test]
    fn a_spectator_keeps_flying_on_the_ground_and_leaving_the_mode_restores_the_body() {
        let (mut w, mut b) = game_body();
        apply_mode(&mut b, 3);
        let mut walk = WalkClient::default();
        for jump in [true, false, true, false, false] {
            b.base.on_ground = true;
            walk.tick(&mut w, &mut b, &WalkKeys { jump, ..Default::default() });
        }
        assert!(b.abilities.flying && walk.ability_syncs.is_empty(), "no toggle, no landing");
        apply_mode(&mut b, 0);
        assert!(!b.is_spectator() && !b.base.no_clip && !b.abilities.flying && !b.abilities.allow_flying && !b.abilities.invulnerable && b.abilities.may_build);
    }

    /// SPECTATOR: a held button mines only for the other modes (no block outline, no crack, no break).
    #[test]
    fn a_spectator_never_mines_with_the_held_button() {
        assert!(button_holds_mining(true, false, true, false, false));
        assert!(!button_holds_mining(true, false, true, false, true), "spectator");
        assert!(!button_holds_mining(true, false, false, false, false));
        assert!(!button_holds_mining(true, true, true, false, false));
        assert!(!button_holds_mining(false, false, true, false, false));
        assert!(!button_holds_mining(true, false, true, true, false));
    }

    /// SPECTATOR: the wheel changes the fly speed in fifths, between 0.01 and 0.5.
    #[test]
    fn the_wheel_scales_the_fly_speed_of_a_spectator() {
        assert!((spectator_fly_speed(0.05, &[1, 1, -1]) - 0.06).abs() < 1e-6);
        assert_eq!(spectator_fly_speed(0.05, &[1; 40]), 0.5, "the top");
        assert_eq!(spectator_fly_speed(0.05, &[-1; 40]), 0.01, "the bottom");
        assert_eq!(spectator_fly_speed(0.05, &[]), 0.05);
    }

    #[test]
    fn the_fall_distance_grows_by_the_moves_own_dy_not_by_the_eye_offset() {
        let (mut w, mut b) = game_body();
        // sneaking on the ground: the eye offset eases back (y grows by the offset's decay) but the feet do not move
        b.base.eye_height_sneak_offset = 0.2;
        for _ in 0..4 {
            w.player_travel_input(&mut b, 0.0, 0.0, false, true, false);
            assert!(b.base.on_ground);
            assert_eq!(b.base.fall_distance, 0.0, "a body standing on the ground has fallen nothing");
        }
        // a fall: every tick adds the move's -dy, the landing resets it and hands the sounds the distance
        b.base.set_position(8.5, 70.0, 8.5);
        let mut last = 0.0f32;
        loop {
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
            if b.base.on_ground {
                break;
            }
            assert!(b.base.fall_distance >= last, "{} after {}", b.base.fall_distance, last);
            last = b.base.fall_distance;
        }
        assert_eq!(b.base.fall_distance, 0.0);
        assert!(b.base.landed_fall > 3.0, "the landing's distance: {}", b.base.landed_fall);
    }

    #[test]
    fn a_cobweb_resets_the_fall_distance_after_the_accrual_of_the_same_move() {
        let (mut w, mut b) = game_body();
        crate::net_client::chunks::set_block(&mut w, 8, 66, 8, 30, 0);
        crate::net_client::chunks::set_block(&mut w, 8, 67, 8, 30, 0);
        b.base.set_position(8.5, 69.0, 8.5);
        let mut in_web = 0;
        for _ in 0..30 {
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
            if b.base.in_cobweb {
                in_web += 1;
                assert_eq!(b.base.fall_distance, 0.0, "the web's collision comes after the move's check");
            }
        }
        assert!(in_web > 10, "the body sank into the web ({in_web} ticks)");
        // a flying player is not held by it (`PlayerEntity.onCobwebCollision`)
        let (mut w, mut b) = game_body();
        crate::net_client::chunks::set_block(&mut w, 8, 66, 8, 30, 0);
        b.abilities.allow_flying = true;
        b.abilities.flying = true;
        b.base.set_position(8.5, 67.0, 8.5);
        for _ in 0..10 {
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
            assert!(!b.base.in_cobweb, "a flying body ignores the cobweb");
        }
    }

    #[test]
    fn a_fast_body_in_the_air_counts_the_centimetres_flown() {
        use mc_core::stats::*;
        let (mut w, mut b) = flat_client_world();
        // 0.5 blocks a tick sideways while it falls (over 25 cm a tick is counted)
        b.local_stats = Some(Vec::new());
        b.base.set_position(8.5, 100.0, 8.5);
        b.base.velocity_x = 0.5;
        w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
        let t = totals(&b);
        let flown = t.get(&CM_FLOWN).copied().unwrap_or(0);
        assert!((40..60).contains(&flown), "{t:?}");
        // 0.2 blocks a tick is not
        b.local_stats = Some(Vec::new());
        b.base.set_position(8.5, 100.0, 8.5);
        b.base.velocity_x = 0.2;
        b.base.velocity_z = 0.0;
        w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
        assert!(!totals(&b).contains_key(&CM_FLOWN), "{:?}", totals(&b));
    }

    #[test]
    fn a_body_without_a_list_counts_nothing() {
        let (mut w, mut b) = flat_client_world();
        assert!(b.local_stats.is_none(), "make_body leaves the server's players alone");
        w.player_travel_input(&mut b, 1.0, 0.0, true, false, false);
        assert!(b.local_stats.is_none());
    }

    /// The client's mini-simulation of a body let go on flat stone (`LivingEntity.tickMovement`'s 0.005 cut-off, then `moveRelative` with no
    /// input: the friction `0.54600006F` on the ground, `0.91F` in the air, gravity `0.08` and `0.98F` on the vertical, `Entity.move`
    /// stopping at the floor): written from the Java, apart from the port's walking code.
    struct Flight {
        /// The box (`Entity.move` offsets it and the position is where its middle is): min x, max x, min y, min z, max z.
        bx: (f64, f64),
        y: f64,
        bz: (f64, f64),
        v: [f64; 3],
        on_ground: bool,
    }

    impl Flight {
        fn tick(&mut self, floor: f64) {
            for v in self.v.iter_mut() {
                if v.abs() < 0.005 {
                    *v = 0.0;
                }
            }
            let friction = if self.on_ground { 0.54600006f32 } else { 0.91f32 } as f64;
            self.bx = (self.bx.0 + self.v[0], self.bx.1 + self.v[0]);
            self.bz = (self.bz.0 + self.v[2], self.bz.1 + self.v[2]);
            let wanted = self.y + self.v[1];
            if wanted < floor {
                self.y = floor;
                self.on_ground = self.v[1] < 0.0;
                self.v[1] = 0.0;
            } else {
                self.y = wanted;
                self.on_ground = false;
            }
            self.v[1] -= 0.08;
            self.v[1] *= 0.98f32 as f64;
            self.v[0] *= friction;
            self.v[2] *= friction;
        }
    }

    /// B3 (play-test: "how far a blast pushes the player"): the velocity packets the original server sent the first player in the
    /// blast-knockback run (`worldblastknock.golden`: 48 TNT and TNT minecart blasts at 1 to 9 blocks, with and without cover and Blast
    /// Protection) go through the client's own packet code (`explosion_event`, `own_velocity_event`, `apply_velocity_event`) one client tick at
    /// a time. A blast (60) adds its floats to the body's velocity, the entity velocity of the player's own entity (28) replaces it
    /// (the packets keep the server's order), and the body then flies as the vanilla formulas say: the velocity after every packet and the
    /// position and velocity after every tick are the mini-simulation's, bit by bit.
    #[test]
    fn the_blast_packets_of_the_original_move_the_body_as_the_vanilla_client_does() {
        use mc_net::Packet;
        const GOLDEN: &str = "worldblastknock.golden";
        if !mc_golden::path(GOLDEN).exists() {
            eprintln!("{GOLDEN} is not here (the goldens live on the VMs): the blast replay is skipped");
            return;
        }
        let records = mc_golden::load(GOLDEN);
        let own = records.iter().find(|r| r.op == "playerinfo").expect("playerinfo").v(0).i();
        let ticks = records.iter().filter(|r| r.op == "tickstate").count() as i32;
        let (mut w, mut b) = flat_client_world();
        // the middle of the 32 x 32 floor, at rest on its stone (top at 64)
        World::set_position_and_angles(&mut b.base, &mut b.living, 16.5, 64.0, 16.5, 0.0, 0.0);
        let floor = 64.0;
        for _ in 0..5 {
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
        }
        assert!(b.base.on_ground && b.base.shape.min_y == floor, "at rest on the floor: {}", b.base.shape.min_y);
        let sh = b.base.shape;
        let mut sim = Flight { bx: (sh.min_x, sh.max_x), y: sh.min_y, bz: (sh.min_z, sh.max_z), v: [b.base.velocity_x, b.base.velocity_y, b.base.velocity_z], on_ground: true };
        let (mut blasts, mut own_velocities, mut peak) = (0, 0, 0.0f64);
        for t in 1..=ticks {
            for r in records.iter().filter(|r| r.op == "sentx" && r.v(0).i() == t) {
                let payload = r.bytes(2);
                match r.v(1).i() {
                    60 => {
                        let mut p = mc_net::packets::Explosion::default();
                        p.read(&mut mc_net::In::new(payload)).expect("a blast packet");
                        let floats = (p.playerVelocityX, p.playerVelocityY, p.playerVelocityZ);
                        // (the blast's cells belong to the original's world: the client world here is another)
                        p.damagedBlocks = Some(Vec::new());
                        let ev = crate::net_client::explosion_event(&p, &mut w);
                        apply_velocity_event(&mut b, &ev);
                        sim.v = [sim.v[0] + floats.0 as f64, sim.v[1] + floats.1 as f64, sim.v[2] + floats.2 as f64];
                        blasts += 1;
                    }
                    28 => {
                        let mut p = mc_net::packets_gen::EntityVelocity::default();
                        p.read(&mut mc_net::In::new(payload)).expect("a velocity packet");
                        if p.id != own {
                            continue;
                        }
                        let ev = crate::net_client::own_velocity_event(&p);
                        apply_velocity_event(&mut b, &ev);
                        sim.v = [p.velocityX as f64 / 8000.0, p.velocityY as f64 / 8000.0, p.velocityZ as f64 / 8000.0];
                        own_velocities += 1;
                    }
                    _ => continue,
                }
                let have = [b.base.velocity_x, b.base.velocity_y, b.base.velocity_z];
                for (k, (h, w)) in have.iter().zip(&sim.v).enumerate() {
                    assert_eq!(h.to_bits(), w.to_bits(), "tick {t}: velocity axis {k} after the packet ({h} vs {w})");
                }
            }
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
            sim.tick(floor);
            let have = [b.base.x, b.base.shape.min_y, b.base.z, b.base.velocity_x, b.base.velocity_y, b.base.velocity_z];
            let want = [(sim.bx.0 + sim.bx.1) / 2.0, sim.y, (sim.bz.0 + sim.bz.1) / 2.0, sim.v[0], sim.v[1], sim.v[2]];
            for (k, (h, w)) in have.iter().zip(&want).enumerate() {
                assert_eq!(h.to_bits(), w.to_bits(), "tick {t}: field {k} after the client tick ({h} vs {w})");
            }
            peak = peak.max((b.base.x - 16.5).hypot(b.base.z - 16.5));
        }
        eprintln!("blast replay: {blasts} blasts and {own_velocities} own-velocity packets in {ticks} ticks, the body got {peak:.2} blocks from its start");
        assert!(blasts >= 40 && own_velocities >= 10, "the run has blasts to replay: {blasts} / {own_velocities}");
    }

    /// Q2 (play-test 3: "dying in the End crashes the client: chunk 2,2 not loaded"): a client world that has no chunk at all (the new
    /// world of a respawn packet before the first chunk arrives) with the body standing where the server put it. Every tick of the
    /// client's world and body runs: `ClientChunkCache.hasChunk` is always true and `getChunk` answers the `EmptyChunk`, so nothing may
    /// read an unloaded chunk as a failure.
    #[test]
    fn a_client_world_without_chunks_ticks_with_the_body_in_it() {
        for dimension in [0, -1, 1] {
            let info = LoginInfo { entity_id: 1, game_mode: 0, hardcore: false, dimension, difficulty: 1, max_players: 20, generator: String::new() };
            let mut w = client_world(&info);
            let mut b = make_remote_body("Respawned", false);
            World::set_position_and_angles(&mut b.base, &mut b.living, 40.5, 70.0, 40.5, 0.0, 0.0);
            let mut walk = mc_core::world::WalkClient::default();
            let keys = WalkKeys { forward: true, ..WalkKeys::default() };
            let colors = crate::render_world::Colormaps { grass: vec![0xFF48B518; 256 * 256], foliage: vec![0xFF48B518; 256 * 256] };
            let mut particles = crate::particles::ParticleManager::default();
            for _ in 0..200 {
                w.time += 1;
                w.ambient_darkness = w.calculate_ambient_darkness(1.0);
                let pos = (b.base.x, b.base.y, b.base.z);
                w.client_tick_chunks(&[pos]);
                w.client_tick_block_entities();
                let y0 = b.base.y;
                walk.tick(&mut w, &mut b, &keys);
                let (dy, ground) = (b.base.y - y0, b.base.on_ground);
                w.player_client_check_fall(&mut b, dy, ground);
                let view = crate::particles::kinds::PlayerView { x: b.base.x, y: b.base.y, z: b.base.z, min_y: b.base.shape.min_y, velocity_y: b.base.velocity_y };
                crate::particles::client_tick(&mut particles, &mut w, &colors, pos, Some(view));
            }
            assert!(b.base.y.is_finite(), "dimension {dimension}");
        }
    }

    /// Packets 41 / 42 on the client's player: the effect is stored (an upgrade combined), no modifier appears with it, the removal
    /// is the bare map removal.
    #[test]
    fn the_effect_packets_store_and_remove_without_modifiers() {
        let mut b = make_remote_body("Effected", false);
        b.living.client_add_effect(false, mc_core::entity::EffectInstance::new(1, 600, 0));
        assert_eq!(b.living.effect_amplifier(1), Some(0));
        assert!(b.living.speed_mods.is_empty(), "the attribute packet brings the modifier, not the effect");
        // (packet 41 with the duration 32767 is permanent: the inventory shows `**:**`; a later packet does not take the flag away)
        b.living.client_add_effect(false, effect_of_packet(5, 32767, 0));
        b.living.client_add_effect(false, effect_of_packet(5, 200, 0));
        assert!(b.living.effects.get(&5).expect("present").permanent);
        b.living.client_add_effect(false, effect_of_packet(11, 32766, 0));
        assert!(!b.living.effects.get(&11).expect("present").permanent);
        // a stronger one replaces it, a weaker one with a longer time does not
        b.living.client_add_effect(false, mc_core::entity::EffectInstance::new(1, 100, 2));
        b.living.client_add_effect(false, mc_core::entity::EffectInstance::new(1, 900, 1));
        let e = b.living.effects.get(&1).expect("present").clone();
        assert_eq!((e.amplifier, e.duration), (2, 100));
        b.living.client_remove_effect(1);
        assert!(!b.living.has_effect(1));
        // the undead's immunities are the entity's, not the local player's
        b.living.client_add_effect(true, mc_core::entity::EffectInstance::new(10, 100, 0));
        assert!(!b.living.has_effect(10));
    }

    /// Packet 44 for the local player: the speed modifier it names is the movement speed (and the field of view) of the body; a later
    /// packet without it takes it away; the maximum health follows the attribute.
    #[test]
    fn the_attribute_packet_sets_the_speed_and_the_health_of_the_body() {
        let mut b = make_remote_body("Fast", false);
        let plain = Game::adjusted_movement_speed(&b);
        let speed_id = (0x91AEAA56376B4498u64 as i64, 0x935B2F7F68070635u64 as i64);
        apply_attributes(&mut b, &[("generic.movementSpeed".to_string(), 0.1f32 as f64, vec![(0.2f32 as f64 * 2.0, 2, speed_id)])]);
        let attribute = World::walk_attribute(&b);
        assert!((attribute - b.abilities.walk_speed as f64 * (1.0 + 0.2f32 as f64 * 2.0)).abs() < 1e-12);
        assert!(Game::adjusted_movement_speed(&b) > plain, "the view widens with the speed");
        apply_attributes(&mut b, &[("generic.movementSpeed".to_string(), 0.1f32 as f64, vec![])]);
        assert_eq!(Game::adjusted_movement_speed(&b), plain);
        apply_attributes(&mut b, &[("generic.maxHealth".to_string(), 20.0, vec![(8.0, 0, (1, 2))])]);
        assert_eq!(b.living.max_health, 28.0);
    }

    /// P7-7 (reopened): packet 8 compares with `getHealth()` (the synced data 6), which a packet 40 of the own entity moves silently:
    /// a regeneration never shakes, a damage shakes only when packet 8 comes first (when the data came first, vanilla shows none).
    #[test]
    fn the_health_packets_shake_only_for_a_loss_packet_8_sees() {
        let mut b = make_remote_body("Hurt", false);
        let mut init = false;
        player_damage_to(&mut b, &mut init, 20.0);
        assert_eq!((b.living.health, b.living.damaged_timer), (20.0, 0));
        // damage: packet 8 first, then the data
        player_damage_to(&mut b, &mut init, 15.0);
        assert_eq!((b.living.health, b.living.damaged_timer, b.living.last_damage_taken), (15.0, 10, 5.0));
        b.living.damaged_timer = 0;
        // regeneration: the data first (a packet 40, `b.living.health = 16`), then packet 8; and packet 8 alone
        b.living.health = 16.0;
        player_damage_to(&mut b, &mut init, 16.0);
        player_damage_to(&mut b, &mut init, 17.0);
        assert_eq!((b.living.health, b.living.damaged_timer), (17.0, 0));
        // damage whose data came first: packet 8 alone shows no shake (vanilla: it is status 2 that shakes, `player_hurt_status`)
        b.living.health = 12.0;
        player_damage_to(&mut b, &mut init, 12.0);
        assert_eq!((b.living.health, b.living.damaged_timer), (12.0, 0));
    }

    /// Status 2 of the own entity (`LivingEntity.doEvent`): the hurt state of every damage - the camera shake, the heart flash.
    #[test]
    fn status_2_starts_the_hurt_shake_and_the_flash() {
        let mut b = make_remote_body("Hurt", false);
        let mut init = true;
        own_health_event(&mut b, &mut init, &Event::SelfStatus(2));
        assert_eq!((b.living.damaged_timer, b.living.damaged_time, b.living.invulnerable_timer), (10, 10, 20));
        assert_eq!((b.living.damaged_swing_dir, b.living.walk_animation_speed), (0.0, 1.5));
        assert!(super::hand::hurt_cam(&b.living, 0.0).tilt.is_some_and(|(_, t)| t.abs() < 1e-3), "the tilt starts at 0");
        // (the hearts blink from the third tick on: 17 / 3 % 2 == 1)
        assert!(!crate::survival::blinks(20) && crate::survival::blinks(17));
        // the other statuses of the own entity hurt nothing
        let mut c = make_remote_body("Calm", false);
        own_health_event(&mut c, &mut init, &Event::SelfStatus(9));
        own_health_event(&mut c, &mut init, &Event::SelfStatus(3));
        assert_eq!((c.living.damaged_timer, c.living.invulnerable_timer), (0, 0));
    }

    /// The synced data of the own entity: `getAir`, `hidesCape`, `getAbsorption` and `getScore` read the `DataWatcher` the server's packet
    /// 40 wrote, so the body shows what the server has (damage the absorption took, the score of the death screen, a count of air its
    /// own Respiration rolls would not have made).
    #[test]
    fn the_synced_data_of_the_own_entity_reaches_the_body() {
        let mut b = make_remote_body("Self", false);
        assert_eq!((b.living.breath, b.living.absorption, b.score, b.player_flags), (300, 0.0, 0, 0));
        own_synced_event(&mut b, &Event::SelfAir(217));
        own_synced_event(&mut b, &Event::SelfAbsorption(2.5));
        own_synced_event(&mut b, &Event::SelfScore(1234));
        own_synced_event(&mut b, &Event::SelfPlayerFlags(2));
        assert_eq!((b.living.breath, b.living.absorption, b.score, b.player_flags), (217, 2.5, 1234, 2));
        assert_eq!(crate::survival::Bars::of(&b).breath, 217);
        assert_eq!(crate::survival::Bars::of(&b).absorption, 2.5);
        // (and the health events are not this function's)
        own_synced_event(&mut b, &Event::SelfHealthData(1.0));
        assert_eq!(b.living.health, 20.0);
    }

    /// P7-7 (reopened): the client body neither heals nor starves. `PlayerEntity.tick` ticks the `HungerManager` only when
    /// `!world.isMultiplayer`, and `LocalClientPlayerEntity.heal` does nothing (the peaceful regeneration of `mobTick`), so the
    /// health stays what packet 8 said; a local heal ahead of the server made the next packet 8 look like damage (a phantom shake).
    #[test]
    fn a_client_body_does_not_heal_or_starve_by_itself() {
        for difficulty in [0, 1, 3] {
            for food in [20, 0] {
                let (mut w, mut b) = flat_client_world();
                w.difficulty = difficulty;
                b.living.health = 10.0;
                for _ in 0..400 {
                    b.food_level = food;
                    w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
                }
                assert_eq!(b.living.health, 10.0, "difficulty {difficulty} food {food}");
                assert_eq!(b.living.damaged_timer, 0);
            }
        }
    }

    /// `LivingEntity.tickStatusEffects` with `isMultiplayer`: the time runs down but the effect stays at 0 until packet 42, a poison
    /// does not hurt the client's copy, and the swirl of the synced colour is spawned (ambient as the second flag says).
    #[test]
    fn a_client_body_counts_effects_down_without_removing_or_hurting() {
        let (mut w, mut b) = flat_client_world();
        b.living.client_add_effect(false, mc_core::entity::EffectInstance::new(19, 3, 0));
        let health = b.living.health;
        for _ in 0..6 {
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
        }
        assert_eq!(b.living.effects.get(&19).map(|e| e.duration), Some(0), "the time stops at 0 and the effect stays");
        assert_eq!(b.living.health, health);
        assert!(!w.entity_events.iter().any(|e| matches!(e, EntityEvent::SelfEffectRemoved { .. })));
        w.client_particles.clear();
        b.living.potion_color = 0x7CAFC6;
        for _ in 0..40 {
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
        }
        let swirls: Vec<_> = w.client_particles.iter().filter(|p| p.name == "mobSpell").collect();
        assert!(swirls.len() > 5 && swirls.len() < 35, "about every other tick: {}", swirls.len());
        let p = swirls[0];
        assert_eq!(p.vel, (0x7C as f64 / 255.0, 0xAF as f64 / 255.0, 0xC6 as f64 / 255.0));
        assert!((p.pos.0 - b.base.x).abs() <= 0.3 + 1e-9);
        let feet = b.base.y - b.base.eye_height as f64;
        assert!(p.pos.1 >= feet - 1e-9 && p.pos.1 <= feet + b.base.height as f64 + 1e-9, "{} over the feet {feet}", p.pos.1);
        b.living.potion_ambient = true;
        w.client_particles.clear();
        for _ in 0..200 {
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
        }
        // (an ambient swirl is drawn one in five of the draws that pass: about 20 in 200 ticks, not about 100)
        assert!(w.client_particles.iter().all(|p| p.name == "mobSpellAmbient") && (3..50).contains(&w.client_particles.len()), "{}", w.client_particles.len());
    }

    /// `InputClientPlayerEntity.mobTick`: a sprint does not start while the player has Blindness.
    #[test]
    fn blindness_stops_a_sprint_from_starting() {
        let keys = WalkKeys { forward: true, sprint: true, ..WalkKeys::default() };
        let (mut w, mut b) = flat_client_world();
        let mut walk = mc_core::world::WalkClient::default();
        walk.tick(&mut w, &mut b, &keys);
        assert!(b.base.sprinting, "sprints with the key");
        let (mut w, mut b) = flat_client_world();
        b.living.client_add_effect(false, mc_core::entity::EffectInstance::new(15, 100, 0));
        let mut walk = mc_core::world::WalkClient::default();
        for _ in 0..3 {
            walk.tick(&mut w, &mut b, &keys);
        }
        assert!(!b.base.sprinting, "blind");
    }

    /// Q21 (not vanilla, `--ctrl-sprint`): the Ctrl sprint is the body's `setSprinting(true)`, under the conditions of the double tap
    /// (on the ground, moving forward, food over 6 or creative, not blind) and also not sneaking and not pushed into a wall. Each
    /// condition breaks the start alone; the start goes out as packet 19 action 4 with the movement.
    #[test]
    fn ctrl_sprint_starts_the_sprint_under_the_double_taps_conditions_and_sends_action_4() {
        use place_precheck::{received, remote};
        let fwd = WalkKeys { forward: true, sprint: true, ..WalkKeys::default() };
        let starts = |keys: WalkKeys, setup: &dyn Fn(&mut PlayerEntity)| -> bool {
            let (mut w, mut b) = flat_client_world();
            setup(&mut b);
            let mut walk = mc_core::world::WalkClient::default();
            walk.tick(&mut w, &mut b, &keys);
            b.base.sprinting
        };
        let plain = |_: &mut PlayerEntity| {};
        assert!(starts(fwd, &plain), "Ctrl and forward start the sprint");
        assert!(!starts(WalkKeys { forward: true, ..WalkKeys::default() }, &plain), "no Ctrl: no sprint");
        assert!(!starts(WalkKeys { sprint: true, ..WalkKeys::default() }, &plain), "not moving forward");
        assert!(!starts(WalkKeys { sneak: true, forward: true, sprint: true, ..WalkKeys::default() }, &plain), "sneaking");
        assert!(!starts(fwd, &|b| b.food_level = 6), "food 6 is not over 6");
        assert!(starts(fwd, &|b| {
            b.food_level = 6;
            b.abilities.allow_flying = true;
        }), "creative sprints at food 6");
        assert!(!starts(fwd, &|b| b.base.colliding_horizontally = true), "pushed into a wall");
        assert!(!starts(fwd, &|b| {
            b.living.client_add_effect(false, mc_core::entity::EffectInstance::new(15, 100, 0));
        }), "blind");

        // P6-8: a creative flier is never on the ground; Ctrl sprints there too (the original's double tap needs `onGround` and does not)
        let flying = |b: &mut PlayerEntity| {
            b.abilities.allow_flying = true;
            b.abilities.flying = true;
            b.base.on_ground = false;
        };
        assert!(starts(fwd, &flying), "Ctrl starts the sprint while flying");
        assert!(!starts(fwd, &|b| b.base.on_ground = false), "in the air without flying (a jump, a fall): not");
        assert!(
            !starts(fwd, &|b| {
                b.abilities.allow_flying = true;
                b.base.on_ground = false;
            }),
            "a creative player who is jumping, not flying: not"
        );
        assert!(!starts(WalkKeys { forward: true, ..WalkKeys::default() }, &flying), "no Ctrl: no sprint");
        assert!(!starts(WalkKeys { forward: true, sneak: true, sprint: true, ..WalkKeys::default() }, &flying), "sneaking");
        // and the double tap of forward in the air is the original's: nothing (it needs the ground)
        {
            let (mut w, mut b) = flat_client_world();
            flying(&mut b);
            let mut walk = mc_core::world::WalkClient::default();
            let tap = WalkKeys { forward: true, ..WalkKeys::default() };
            for keys in [tap, WalkKeys::default(), tap] {
                walk.tick(&mut w, &mut b, &keys);
                flying(&mut b);
            }
            assert!(!b.base.sprinting, "the double tap does not sprint in the air");
        }

        // the start goes out with the movement, as packet 19 action 4 (`sendMovement`'s sprint action)
        let (mut net, mut peer) = remote();
        let (mut w, mut b) = flat_client_world();
        let mut walk = mc_core::world::WalkClient::default();
        walk.tick(&mut w, &mut b, &fwd);
        assert!(b.base.sprinting);
        net.send_movement(b.base.x, b.base.shape.min_y, b.base.y, b.base.z, b.base.yaw, b.living.pitch, b.base.on_ground, fwd.sneak, b.base.sprinting);
        let sent: Vec<String> = received(&mut net, &mut peer).into_iter().filter(|p| p.starts_with("19: ")).collect();
        assert_eq!(sent.len(), 1, "one sprint action: {sent:?}");
        assert!(sent[0].contains("action=4;") && sent[0].contains("data=0;"), "{}", sent[0]);
    }

    /// A jump with Jump Boost II: `velocityY = 0.42F` plus `(amplifier + 1) * 0.1F`.
    #[test]
    fn jump_boost_lifts_the_jump() {
        let (mut w, mut b) = flat_client_world();
        let mut boosted = b.clone();
        boosted.living.client_add_effect(false, mc_core::entity::EffectInstance::new(8, 1000, 1));
        w.player_travel_input(&mut b, 0.0, 0.0, true, false, false);
        w.player_travel_input(&mut boosted, 0.0, 0.0, true, false, false);
        let lift = boosted.base.velocity_y - b.base.velocity_y;
        assert!((lift - (0.2f32 as f64) * 0.98f32 as f64).abs() < 1e-12, "{lift}");
    }

    /// The blast's push is added to the body's velocity as it is (D204).
    #[test]
    fn an_explosion_pushes_the_body() {
        let mut b = make_remote_body("Pushed", false);
        b.base.velocity_x = 0.5;
        b.base.velocity_y = -0.25;
        b.base.velocity_z = 0.0;
        add_explosion_velocity(&mut b, (0.25, 0.5, -1.0));
        assert_eq!((b.base.velocity_x, b.base.velocity_y, b.base.velocity_z), (0.75, 0.25, -1.0));
    }

    /// An item the server told about (a client world) flies with the velocity of its packet and comes to rest on the floor (D207).
    #[test]
    fn a_thrown_item_flies_on_the_client() {
        use mc_core::chunk::Chunk;
        use mc_core::entity::ItemEntity;
        let info = LoginInfo { entity_id: 1, game_mode: 0, hardcore: false, dimension: 0, difficulty: 1, max_players: 20, generator: String::new() };
        let mut w = client_world(&info);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                blocks[bx << 11 | bz << 7 | 3] = 1;
            }
        }
        for cx in 0..3 {
            for cz in 0..3 {
                w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        let mut it = ItemEntity::new(24.5, 5.3, 24.5, ItemStack::new(4, 1, 0));
        it.base.velocity_x = -0.007;
        it.base.velocity_y = 0.117;
        it.base.velocity_z = -0.296;
        for _ in 0..12 {
            w.client_item_tick(&mut it);
        }
        assert!(it.base.z < 24.5 - 1.5, "it flew along -z: {}", it.base.z);
        assert!(it.base.on_ground && (it.base.y - 4.125).abs() < 0.01, "it lies on the floor: {}", it.base.y);
        assert_eq!(it.age, 12);
    }

    /// `ClientChunkCache.getChunk` answers its `EmptyChunk` for a chunk that has not arrived: the random display ticks and the
    /// physics of the first ticks read air, never a panic (found against the original server, which sends the chunks after packet 13).
    #[test]
    fn a_missing_chunk_reads_as_empty_air() {
        let info = LoginInfo { entity_id: 1, game_mode: 0, hardcore: false, dimension: 0, difficulty: 1, max_players: 20, generator: String::new() };
        let mut w = client_world(&info);
        assert_eq!(w.get_block(263, 4, 246), 0);
        assert_eq!(w.get_block_metadata(263, 4, 246), 0);
        assert!(!w.has_sky_access(263, 4, 246));
        assert_eq!(w.get_height(263, 246), 0);
    }

    /// P6b: `ClientPlayerInteractionManager.useBlock` asks `BlockItem.onPlace` (`canPlace` with no entity ignored) before it sends the click, so
    /// the client refuses a block into the cell of any entity that blocks building - its own player too, which the server would accept
    /// (`isUnobstructed(box, ignore = player)`).
    pub(super) mod place_precheck {
        use super::*;
        use crate::net_client::{conn::Connection, Settings};
        use mc_core::entity::PlayerEntity;
        use mc_net::In;
        use std::io::Read;
        use std::net::{TcpListener, TcpStream};
        use std::time::Duration;

        pub(super) fn remote() -> (Remote, TcpStream) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let conn = Connection::open("127.0.0.1", port).unwrap();
            let (peer, _) = listener.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
            let settings = Settings { language: "en_US".into(), view_distance: 8, chat_visibility: 0, chat_colors: true, difficulty: 1, show_cape: true, skin: None };
            (Remote::new(conn, "127.0.0.1", port as i32, "tester", settings), peer)
        }

        /// The packets the server's end received (`id: fields`), the handshake first.
        pub(super) fn received(net: &mut Remote, peer: &mut TcpStream) -> Vec<String> {
            net.flush();
            let mut bytes = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = peer.read(&mut buf) {
                if n == 0 {
                    break;
                }
                bytes.extend_from_slice(&buf[..n]);
            }
            let mut out = Vec::new();
            let mut at = 0;
            while at < bytes.len() {
                let id = bytes[at];
                let mut p = mc_net::create(id).expect("a known packet");
                let mut r = In::new(&bytes[at + 1..]);
                p.read(&mut r).expect("a whole packet");
                let used = bytes.len() - at - 1 - r.remaining();
                out.push(format!("{id}: {}", p.dump()));
                at += 1 + used;
            }
            out
        }

        /// Stone up to y 63 in the chunks round the origin; the player (mind: its eyes) stands at (8.5, 64, 8.5) when it is given.
        fn setup(with_body: bool) -> (World, Option<PlayerEntity>) {
            let info = LoginInfo { entity_id: 1, game_mode: 0, hardcore: false, dimension: 0, difficulty: 1, max_players: 20, generator: String::new() };
            let mut w = client_world(&info);
            let mut blocks = vec![0u8; 16 * 16 * 128];
            for bx in 0..16 {
                for bz in 0..16 {
                    for y in 0..64 {
                        blocks[bx << 11 | bz << 7 | y] = 1;
                    }
                }
            }
            for cx in -1..=1 {
                for cz in -1..=1 {
                    w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
                }
            }
            let body = with_body.then(|| {
                let mut b = w.new_server_player("t", (8, 64, 8), 0, 0);
                b.base.eye_height = 1.62;
                b.base.set_position(8.5, 64.0 + 1.62, 8.5);
                b
            });
            (w, body)
        }

        /// What the server's end saw after one click on `at` with `held` (the handshake dropped).
        fn click(net: &mut Remote, peer: &mut TcpStream, w: &mut World, own: Option<&PlayerEntity>, held: i32, at: (i32, i32, i32, usize)) -> (bool, Vec<String>) {
            let mut inter = Interaction::default();
            let held = Some(ItemStack::new(held, 1, 0));
            let sent = click_block(&mut inter, net, w, own, 0, &held, false, at, (0.5, 1.0, 0.5));
            let got = received(net, peer);
            (sent, got.into_iter().filter(|g| !g.starts_with("2:")).collect())
        }

        const STONE: i32 = 1;

        #[test]
        fn a_block_into_the_own_players_feet_or_head_cell_sends_nothing() {
            let (mut net, mut peer) = remote();
            let (mut w, body) = setup(true);
            // feet: the stone under the player, face up
            let (sent, got) = click(&mut net, &mut peer, &mut w, body.as_ref(), STONE, (8, 63, 8, 1));
            assert!(!sent && got.is_empty(), "{got:?}");
            // head: a wall block beside the head, its west face -> the head's cell (8, 65, 8)
            crate::net_client::chunks::set_block(&mut w, 9, 65, 8, 1, 0);
            let (sent, got) = click(&mut net, &mut peer, &mut w, body.as_ref(), STONE, (9, 65, 8, 4));
            assert!(!sent && got.is_empty(), "{got:?}");
            // the same click with the player out of the cell is sent, with the slot first
            let (sent, got) = click(&mut net, &mut peer, &mut w, None, STONE, (9, 65, 8, 4));
            assert!(sent, "{got:?}");
            assert_eq!(got, ["15: x=9;y=65;z=8;face=4;itemInHand=item(1,1,0,-);faceX=f3f000000;faceY=f3f800000;faceZ=f3f000000;"]);
        }

        /// One right click as the game makes it: `block_uses` is what the client's `Block.use` of the clicked block answers (with the held
        /// stack and the block's metadata), then `right_click_block`. Returns whether the click went out.
        fn real_click(net: &mut Remote, peer: &mut TcpStream, w: &mut World, own: &mut PlayerEntity, held: ItemStack, at: (i32, i32, i32, usize)) -> bool {
            let clicked = w.get_block(at.0, at.1, at.2);
            let meta = w.get_block_metadata(at.0, at.1, at.2);
            let held = Some(held);
            let block_uses = Game::block_has_use(clicked, meta, held.as_ref());
            let mut inter = Interaction::default();
            let rc = right_click_block(&mut inter, net, w, Some(own), 0, &held, block_uses, at, (0.5, 1.0, 0.5));
            let _ = peer;
            rc.sent
        }

        #[test]
        fn only_flint_and_steel_makes_the_tnt_block_take_the_click() {
            // `TntBlock.use`: flint and steel lights it, anything else is `Block.use` (false): a TNT block is a place to put a block against
            let tnt = 46;
            assert!(!Game::block_has_use(tnt, 0, None));
            for held in [1, tnt, 267, 259 + 1] {
                assert!(!Game::block_has_use(tnt, 0, Some(&ItemStack::new(held, 1, 0))), "{held}");
            }
            assert!(Game::block_has_use(tnt, 0, Some(&ItemStack::new(259, 1, 0))));
            // a flower pot takes a plant into an empty pot only, a jukebox answers only with a record in it
            assert!(!Game::block_has_use(140, 0, None));
            assert!(!Game::block_has_use(140, 0, Some(&ItemStack::new(1, 1, 0))));
            assert!(Game::block_has_use(140, 0, Some(&ItemStack::new(38, 1, 0))));
            assert!(!Game::block_has_use(140, 1, Some(&ItemStack::new(38, 1, 0))));
            assert!(!Game::block_has_use(84, 0, Some(&ItemStack::new(1, 1, 0))));
            assert!(Game::block_has_use(84, 1, Some(&ItemStack::new(1, 1, 0))));
        }

        /// The VOX barrel (207) opens like a chest: with a block in hand the client's own `Block.use` takes the click, so the stone is not
        /// placed here (no ghost block) and the one packet that goes out is the click the server opens the barrel with; sneaking (no `Block.use`)
        /// places as for a chest.
        #[test]
        fn a_block_in_hand_does_not_place_against_a_barrel_unless_sneaking() {
            let (mut net, mut peer) = remote();
            let (mut w, body) = setup(true);
            let mut body = body.unwrap();
            crate::net_client::chunks::set_block(&mut w, 12, 63, 12, 207, 2);
            assert!(Game::block_has_use(207, 2, Some(&ItemStack::new(STONE, 1, 0))), "the barrel takes the click like a chest");
            assert!(Game::block_has_use(207, 2, None));
            assert!(Game::block_has_use(54, 0, Some(&ItemStack::new(STONE, 1, 0))));
            let held = Some(ItemStack::new(STONE, 1, 0));
            let mut inter = Interaction::default();
            let rc = right_click_block(&mut inter, &mut net, &mut w, Some(&mut body), 0, &held, true, (12, 63, 12, 1), (0.5, 1.0, 0.5));
            assert!(rc.sent && rc.used.is_none(), "{rc:?}");
            assert_eq!(w.get_block(12, 64, 12), 0, "no block predicted above the barrel");
            let got = received(&mut net, &mut peer);
            assert_eq!(got.iter().filter(|g| g.starts_with("15: ")).count(), 1, "{got:?}");
            // sneaking with the stack: `block_uses` is false, the stone is placed (predicted) like against a chest
            let rc = right_click_block(&mut inter, &mut net, &mut w, Some(&mut body), 0, &held, false, (12, 63, 12, 1), (0.5, 1.0, 0.5));
            assert!(rc.sent, "{rc:?}");
            assert_eq!(w.get_block(12, 64, 12), STONE, "the sneaking click places");
        }

        /// S3 (sound audit): flint and steel on a TNT block is the client's own `TntBlock.use`: the block goes at once and the stack wears by
        /// one; the last point of wear breaks it and the local player hears `random.break` (the server's own goes to the others only).
        #[test]
        fn flint_and_steel_on_tnt_wears_and_a_broken_one_is_heard_locally() {
            let (mut w, body) = setup(true);
            let mut body = body.unwrap();
            w.log_sounds = true;
            crate::net_client::chunks::set_block(&mut w, 12, 63, 12, 46, 0);
            // (the client's own `Block.use`, run before the packet goes out: `World::client_block_use`)
            let sel = body.selected_slot as usize;
            body.inventory.items[sel] = Some(ItemStack::new(259, 1, 3));
            w.client_block_use(12, 63, 12, 0.0, &mut body);
            assert_eq!(w.get_block(12, 63, 12), 0, "`world.removeBlock`");
            let worn = body.inventory.items[sel].clone().expect("the worn stack");
            assert_eq!((worn.size, worn.metadata), (1, 4));
            assert!(w.heard.is_empty(), "{:?}", w.heard);
            // the last point of wear
            crate::net_client::chunks::set_block(&mut w, 12, 63, 12, 46, 0);
            body.inventory.items[sel] = Some(ItemStack::new(259, 1, 64));
            w.client_block_use(12, 63, 12, 0.0, &mut body);
            assert!(body.inventory.items[sel].is_none());
            let names: Vec<&str> = w.heard.iter().filter_map(|e| if let EntityEvent::Sound { name, .. } = e { Some(*name) } else { None }).collect();
            assert_eq!(names, ["random.break"], "{:?}", w.heard);
        }

        #[test]
        fn tnt_is_not_placed_into_the_own_feet_cell_from_a_tnt_block_or_anywhere_else() {
            // the playtest: pillaring up on TNT blocks (the click is on the TNT block under the feet)
            let (mut net, mut peer) = remote();
            let (mut w, body) = setup(true);
            let mut body = body.unwrap();
            crate::net_client::chunks::set_block(&mut w, 8, 63, 8, 46, 0);
            assert!(!real_click(&mut net, &mut peer, &mut w, &mut body, ItemStack::new(46, 1, 0), (8, 63, 8, 1)), "TNT on a TNT block under the feet");
            // beside the player, the same click is sent
            crate::net_client::chunks::set_block(&mut w, 12, 63, 12, 46, 0);
            assert!(real_click(&mut net, &mut peer, &mut w, &mut body, ItemStack::new(46, 1, 0), (12, 63, 12, 1)));
            // flint and steel on the TNT block is the block's own use
            assert!(real_click(&mut net, &mut peer, &mut w, &mut body, ItemStack::new(259, 1, 0), (8, 63, 8, 1)));
        }

        /// Every placeable block into the cells the own box touches, from a neighbouring stone block, in several poses and at the edges of the
        /// box: the click is never sent when the block's collision box meets the own box (`canPlace(.., null, ..)`), and the same
        /// click is sent when it does not.
        #[test]
        fn no_block_with_a_collision_box_is_sent_into_the_own_box_in_any_pose() {
            // (feet y, x, z): standing, jumping, on a half step, and the box's edges (0.3 either side of the cell border at x = 9)
            let poses = [(64.0, 8.5, 8.5), (64.9, 8.5, 8.5), (64.5, 8.699, 8.5), (64.0, 8.701, 8.5), (64.0, 8.5, 8.701), (64.0, 8.3, 8.3)];
            let mut checked = 0;
            let mut sent_total = 0;
            for &(fy, bx, bz) in &poses {
                for id in 1..256 {
                    if !mc_core::world::mining::is_placeable_item(id) {
                        continue;
                    }
                    // the cells round the box: the three of the column and the four beside it; a stone block next to each to click on
                    let (mut net, mut peer) = remote();
                    for cell in [(8, 64, 8), (8, 65, 8), (8, 66, 8), (9, 64, 8), (8, 64, 9), (9, 65, 8), (8, 65, 9), (8, 66, 9)] {
                        let (mut w, body) = setup(true);
                        let mut body = body.unwrap();
                        body.base.set_position(bx, fy + 1.62, bz);
                        // (the stone east of the cell, clicked on its west face: the cell is the one asked)
                        let click_at = (cell.0 + 1, cell.1, cell.2);
                        crate::net_client::chunks::set_block(&mut w, click_at.0, click_at.1, click_at.2, 1, 0);
                        let shape = w.collision_shape(id, cell.0, cell.1, cell.2);
                        let meets = shape.is_some_and(|b| b.intersects(&body.base.shape));
                        let sent = real_click(&mut net, &mut peer, &mut w, &mut body, ItemStack::new(id, 1, 0), (click_at.0, click_at.1, click_at.2, 4));
                        checked += 1;
                        if meets {
                            assert!(!sent, "block {id} into {cell:?} with the feet at ({bx}, {fy}, {bz}): box {:?} meets {:?}", shape, body.base.shape);
                        }
                        sent_total += sent as i32;
                    }
                }
            }
            assert!(checked > 2000 && sent_total > 100, "{checked} {sent_total}");
        }

        #[test]
        fn a_refused_click_still_tells_the_server_the_slot() {
            let (mut net, mut peer) = remote();
            let (mut w, body) = setup(true);
            let mut inter = Interaction::default();
            let held = Some(ItemStack::new(STONE, 1, 0));
            assert!(!click_block(&mut inter, &mut net, &mut w, body.as_ref(), 3, &held, false, (8, 63, 8, 1), (0.5, 1.0, 0.5)));
            let got = received(&mut net, &mut peer);
            assert_eq!(got.iter().filter(|g| !g.starts_with("2:")).collect::<Vec<_>>(), ["16: slot=3;"]);
        }

        #[test]
        fn a_block_into_another_players_or_a_pigs_cell_sends_nothing() {
            for (name, what) in [("player", 0), ("pig", 1)] {
                let (mut net, mut peer) = remote();
                let (mut w, _) = setup(false);
                let pos = (272, 2048, 272);
                if what == 0 {
                    net.entities.add_player(7, "bob", pos, 0, 0, 0, &None);
                } else {
                    assert!(net.entities.add_mob(7, 90, pos, 0, 0, 0, &None));
                }
                let (sent, got) = click(&mut net, &mut peer, &mut w, None, STONE, (8, 63, 8, 1));
                assert!(!sent && got.is_empty(), "{name}: {got:?}");
                // the cell next to it is free
                let (sent, got) = click(&mut net, &mut peer, &mut w, None, STONE, (10, 63, 8, 1));
                assert!(sent && got.len() == 1 && got[0].starts_with("15: x=10;y=63;"), "{name}: {got:?}");
            }
        }

        #[test]
        fn an_item_an_arrow_and_empty_air_do_not_refuse() {
            let (mut net, mut peer) = remote();
            let (mut w, _) = setup(false);
            assert!(net.entities.add_object(8, 2, (272, 2048, 272), 0, 0, (0, 0, 0), 0));
            assert!(net.entities.add_object(9, 60, (272, 2048, 272), 0, 0, (0, 0, 0), 0));
            assert_eq!(net.entities.map.len(), 2);
            let (sent, got) = click(&mut net, &mut peer, &mut w, None, STONE, (8, 63, 8, 1));
            assert!(sent && got.len() == 1 && got[0].starts_with("15: x=8;y=63;z=8;face=1;"), "{got:?}");
            let (sent, got) = click(&mut net, &mut peer, &mut w, None, STONE, (12, 63, 12, 1));
            assert!(sent && got.len() == 1, "{got:?}");
        }

        #[test]
        fn a_removed_entity_does_not_refuse_and_a_cart_and_a_boat_do() {
            let (mut net, mut peer) = remote();
            let (mut w, _) = setup(false);
            net.entities.add_mob(7, 90, (272, 2048, 272), 0, 0, 0, &None);
            net.entities.map.get_mut(&7).unwrap().entity.base_mut().removed = true;
            let (sent, _) = click(&mut net, &mut peer, &mut w, None, STONE, (8, 63, 8, 1));
            assert!(sent);
            net.entities.map.clear();
            assert!(net.entities.add_object(8, 1, (272, 2048, 272), 0, 0, (0, 0, 0), 0));
            let (sent, got) = click(&mut net, &mut peer, &mut w, None, STONE, (8, 63, 8, 1));
            assert!(!sent && got.is_empty(), "boat: {got:?}");
        }

        #[test]
        fn every_kind_that_blocks_building_refuses() {
            let pos = (272, 2048, 272);
            // (a crystal, a minecart, a falling sand block, primed TNT, a bat)
            for (name, what) in [("crystal", 51), ("minecart", 10), ("falling block", 70), ("tnt", 50), ("bat", -65)] {
                let (mut net, mut peer) = remote();
                let (mut w, _) = setup(false);
                if what < 0 {
                    assert!(net.entities.add_mob(7, -what, pos, 0, 0, 0, &None), "{name}");
                } else {
                    assert!(net.entities.add_object(7, what, pos, 0, 0, (0, 0, 0), if what == 70 { 12 } else { 0 }), "{name}");
                }
                let (sent, got) = click(&mut net, &mut peer, &mut w, None, STONE, (8, 63, 8, 1));
                assert!(!sent && got.is_empty(), "{name}: {got:?}");
            }
        }

        #[test]
        fn the_cell_asked_is_the_one_the_face_points_to() {
            let (mut net, mut peer) = remote();
            let (mut w, body) = setup(true);
            // stone round the player's feet cell (8, 64, 8) except the one under it, which is in the floor: each face points into the cell
            for (face, (dx, dy, dz)) in [(0usize, (0, 1, 0)), (1, (0, -1, 0)), (2, (0, 0, 1)), (3, (0, 0, -1)), (4, (1, 0, 0)), (5, (-1, 0, 0))] {
                let (cx, cy, cz) = (8 + dx, 64 + dy, 8 + dz);
                crate::net_client::chunks::set_block(&mut w, cx, cy, cz, 1, 0);
                let (sent, got) = click(&mut net, &mut peer, &mut w, body.as_ref(), STONE, (cx, cy, cz, face));
                assert!(!sent && got.is_empty(), "face {face}: {got:?}");
                let (sent, _) = click(&mut net, &mut peer, &mut w, None, STONE, (cx, cy, cz, face));
                assert!(sent, "face {face} without the player");
            }
        }

        #[test]
        fn a_slab_that_would_merge_is_asked_before_the_cell_is() {
            let (mut net, mut peer) = remote();
            let (mut w, _) = setup(false);
            // a bottom stone slab (damage 0) at (12, 64, 12) and a pig in the cell above it
            crate::net_client::chunks::set_block(&mut w, 12, 64, 12, 44, 0);
            assert!(net.entities.add_mob(7, 90, (12 * 32 + 16, 65 * 32, 12 * 32 + 16), 0, 0, 0, &None));
            let (sent, got) = click(&mut net, &mut peer, &mut w, None, 44, (12, 64, 12, 1));
            assert!(sent && got.len() == 1, "the merge: {got:?}");
            // a slab of another damage cannot merge: the cell above is asked, and the pig is in it
            let mut inter = Interaction::default();
            let other = Some(ItemStack::new(44, 1, 3));
            assert!(!click_block(&mut inter, &mut net, &mut w, None, 0, &other, false, (12, 64, 12, 1), (0.5, 1.0, 0.5)));
            // the slab item on the stone under the slab: its neighbour cell (the slab) is a merge as well (`SlabItem.onPlace`'s second test)
            let (sent, _) = click(&mut net, &mut peer, &mut w, None, 44, (12, 63, 12, 1));
            assert!(sent);
            // ... but a slab of another damage there is a plain block in an occupied cell
            assert!(!click_block(&mut inter, &mut net, &mut w, None, 0, &other, false, (12, 63, 12, 1), (0.5, 1.0, 0.5)));
        }

        #[test]
        fn only_a_block_item_that_the_block_did_not_use_is_asked() {
            let (mut net, mut peer) = remote();
            let (mut w, body) = setup(true);
            // an iron sword is not a BlockItem: the click is sent
            let (sent, got) = click(&mut net, &mut peer, &mut w, body.as_ref(), 267, (8, 63, 8, 1));
            assert!(sent && got.len() == 1, "{got:?}");
            // a block whose `use` took the click (`block_uses`) is sent without the question
            let mut inter = Interaction::default();
            let sent = click_block(&mut inter, &mut net, &mut w, body.as_ref(), 0, &Some(ItemStack::new(STONE, 1, 0)), true, (8, 63, 8, 1), (0.5, 1.0, 0.5));
            assert!(sent);
            assert_eq!(received(&mut net, &mut peer).iter().filter(|g| !g.starts_with("2:")).count(), 1, "the use");
        }

        #[test]
        fn a_snow_layer_tall_grass_and_the_neighbour_cell_decide_which_cell_is_asked() {
            let (mut net, mut peer) = remote();
            let (mut w, body) = setup(true);
            // a snow layer at the player's feet: the stone replaces the layer itself (face 1 whatever the side clicked) -> the player is in it
            crate::net_client::chunks::set_block(&mut w, 8, 64, 8, 78, 0);
            let (sent, got) = click(&mut net, &mut peer, &mut w, body.as_ref(), STONE, (8, 64, 8, 4));
            assert!(!sent && got.is_empty(), "snow layer: {got:?}");
            // a plain block there would send the stone to the west neighbour (7, 64, 8), where nobody stands
            crate::net_client::chunks::set_block(&mut w, 8, 64, 8, 4, 0);
            let (sent, got) = click(&mut net, &mut peer, &mut w, body.as_ref(), STONE, (8, 64, 8, 4));
            assert!(sent, "cobblestone: {got:?}");
            // tall grass keeps its own cell: the player standing in it refuses, a pig in the west cell does not
            crate::net_client::chunks::set_block(&mut w, 8, 64, 8, 31, 1);
            let (sent, got) = click(&mut net, &mut peer, &mut w, body.as_ref(), STONE, (8, 64, 8, 4));
            assert!(!sent && got.is_empty(), "tall grass: {got:?}");
            // ... and without the player in it the stone goes in
            let (sent, _) = click(&mut net, &mut peer, &mut w, None, STONE, (8, 64, 8, 4));
            assert!(sent);
            // vine (106) and dead bush (32) keep the cell too
            for id in [106, 32] {
                crate::net_client::chunks::set_block(&mut w, 8, 64, 8, id, 0);
                let (sent, got) = click(&mut net, &mut peer, &mut w, body.as_ref(), STONE, (8, 64, 8, 4));
                assert!(!sent && got.is_empty(), "block {id}: {got:?}");
            }
        }

        #[test]
        fn a_block_that_cannot_stand_there_is_refused_whatever_the_entities() {
            // the rest of `canPlace`: a flower needs grass or dirt under it, a torch a support, and water is replaced
            let (mut net, mut peer) = remote();
            let (mut w, _) = setup(false);
            let (sent, _) = click(&mut net, &mut peer, &mut w, None, 37, (8, 63, 8, 1));
            assert!(!sent, "a dandelion on stone");
            crate::net_client::chunks::set_block(&mut w, 8, 63, 8, 2, 0);
            let (sent, _) = click(&mut net, &mut peer, &mut w, None, 37, (8, 63, 8, 1));
            assert!(sent, "a dandelion on grass");
            crate::net_client::chunks::set_block(&mut w, 8, 64, 10, 9, 0);
            let (sent, _) = click(&mut net, &mut peer, &mut w, None, STONE, (8, 63, 10, 1));
            assert!(sent, "stone into water");
            // solid ground above the clicked block: nothing to place into
            let (sent, _) = click(&mut net, &mut peer, &mut w, None, STONE, (8, 62, 8, 1));
            assert!(!sent, "stone into a stone cell");
        }

        /// What `right_click_block` sent for one click with `held` on `at` (the handshake dropped) and what it returned.
        fn right(net: &mut Remote, peer: &mut TcpStream, w: &mut World, own: Option<&mut PlayerEntity>, held: i32, at: (i32, i32, i32, usize)) -> (RightClick, Vec<String>) {
            let mut inter = Interaction::default();
            let held = Some(ItemStack::new(held, 1, 0));
            let rc = right_click_block(&mut inter, net, w, own, 0, &held, false, at, (0.5, 1.0, 0.5));
            let got = received(net, peer);
            (rc, got.into_iter().filter(|g| !g.starts_with("2:")).collect())
        }

        fn flags(rc: &RightClick) -> (bool, bool, bool) {
            (rc.took, rc.sent, rc.air)
        }

        const EYE: i32 = 381;
        // (the in-air packet's y is a byte: -1 reads back as 255)
        const IN_AIR: &str = "15: x=-1;y=255;z=-1;face=255;itemInHand=item(";

        #[test]
        fn an_eye_into_an_empty_end_portal_frame_is_taken_by_the_client_so_no_in_air_use_follows() {
            let (mut net, mut peer) = remote();
            let (mut w, mut body) = setup(true);
            crate::net_client::chunks::set_block(&mut w, 12, 63, 12, 120, 0);
            let (rc, got) = right(&mut net, &mut peer, &mut w, body.as_mut(), EYE, (12, 63, 12, 1));
            assert_eq!(flags(&rc), (true, true, false), "{got:?}");
            assert!(got.len() == 1 && got[0].starts_with("15: x=12;y=63;z=12;face=1;"), "{got:?}");
        }

        #[test]
        fn an_eye_into_a_filled_frame_or_onto_stone_or_an_unloaded_chunk_is_thrown_after_the_click() {
            let (mut net, mut peer) = remote();
            let (mut w, mut body) = setup(true);
            crate::net_client::chunks::set_block(&mut w, 12, 63, 12, 120, 4);
            for at in [(12, 63, 12, 1), (8, 63, 8, 1), (100, 63, 100, 1)] {
                let (rc, got) = right(&mut net, &mut peer, &mut w, body.as_mut(), EYE, at);
                assert_eq!(flags(&rc), (false, true, true), "{at:?}");
                assert!(got.len() == 2 && got[1].starts_with(IN_AIR), "{at:?} {got:?}");
                assert!(got[0].starts_with(&format!("15: x={};y=63;z={};face=1;", at.0, at.2)), "{at:?} {got:?}");
            }
        }

        #[test]
        fn a_bed_a_fire_charge_a_spawn_egg_and_a_disc_on_a_jukebox_are_taken_by_the_client() {
            let (mut net, mut peer) = remote();
            let (mut w, mut body) = setup(true);
            for id in [355, 385, 383] {
                let (rc, got) = right(&mut net, &mut peer, &mut w, body.as_mut(), id, (8, 63, 8, 1));
                assert_eq!(flags(&rc), (true, true, false), "{id}");
                assert!(got.len() == 1, "{id} {got:?}");
            }
            // (`MusicDiscItem.useOn`: the jukebox must be empty; a disc on the wrong block or a playing jukebox is not taken)
            crate::net_client::chunks::set_block(&mut w, 12, 63, 12, 84, 0);
            let (rc, _) = right(&mut net, &mut peer, &mut w, body.as_mut(), 2256, (12, 63, 12, 1));
            assert!(rc.took && !rc.air, "{rc:?}");
            crate::net_client::chunks::set_block(&mut w, 12, 63, 12, 84, 1);
            let (rc, _) = right(&mut net, &mut peer, &mut w, body.as_mut(), 2256, (12, 63, 12, 1));
            assert_eq!(flags(&rc), (false, true, true));
            let (rc, _) = right(&mut net, &mut peer, &mut w, body.as_mut(), 2256, (8, 63, 8, 1));
            assert_eq!(flags(&rc), (false, true, true));
        }

        #[test]
        fn a_block_item_is_taken_by_its_click_and_a_sword_is_not() {
            let (mut net, mut peer) = remote();
            let (mut w, mut body) = setup(true);
            let (rc, got) = right(&mut net, &mut peer, &mut w, body.as_mut(), STONE, (12, 63, 12, 1));
            assert_eq!(flags(&rc), (true, true, false), "{got:?}");
            assert!(got.len() == 1, "{got:?}");
            let (rc, got) = right(&mut net, &mut peer, &mut w, body.as_mut(), 267, (8, 63, 8, 1));
            assert_eq!(flags(&rc), (false, true, true), "{got:?}");
            assert!(got.len() == 2 && got[1].starts_with(IN_AIR), "{got:?}");
            // a block whose `use` took the click: the sword's click is taken without the item's `useOn` and no in-air use follows
            let mut inter = Interaction::default();
            let held = Some(ItemStack::new(267, 1, 0));
            let rc = right_click_block(&mut inter, &mut net, &mut w, body.as_mut(), 0, &held, true, (8, 63, 8, 1), (0.5, 1.0, 0.5));
            assert_eq!(flags(&rc), (true, true, false));
            assert_eq!(received(&mut net, &mut peer).iter().filter(|g| !g.starts_with("2:")).count(), 1);
        }

        // ---- P8-6b: the client's own `useOn` of the other items

        #[test]
        fn a_cake_or_a_repeater_is_not_placed_into_the_cell_the_player_stands_in_but_counts_as_used() {
            let (mut net, mut peer) = remote();
            let (mut w, mut body) = setup(true);
            for id in [354, 356, 404, 380, 379, 390] {
                let (rc, got) = right(&mut net, &mut peer, &mut w, body.as_mut(), id, (8, 63, 8, 1));
                assert_eq!(flags(&rc), (true, true, false), "{id} {got:?}");
                assert_eq!(w.get_block(8, 64, 8), 0, "{id}: `canPlace(.., null, ..)` counts the player");
                assert_eq!(rc.used.as_ref().map(|s| s.size), Some(1), "{id}: nothing used up");
            }
            // one cell over it is placed
            let (rc, _) = right(&mut net, &mut peer, &mut w, body.as_mut(), 354, (12, 63, 12, 1));
            assert_eq!((rc.took, w.get_block(12, 64, 12)), (true, 92));
        }

        #[test]
        fn a_block_the_port_cannot_place_is_taken_by_its_click_without_asking_the_world() {
            let (mut net, mut peer) = remote();
            let (mut w, mut body) = setup(true);
            // (an id with no block: not in the placeable set, never asked)
            let (rc, got) = right(&mut net, &mut peer, &mut w, body.as_mut(), 245, (12, 63, 12, 1));
            assert_eq!(flags(&rc), (true, true, false), "{got:?}");
            assert!(rc.used.is_none());
        }

        // ---- P8-6: the client's own `useOn` places the block at once

        #[test]
        fn a_placed_block_is_there_at_once_and_one_less_in_the_hand() {
            let (mut net, mut peer) = remote();
            let (mut w, mut body) = setup(true);
            let (rc, got) = right(&mut net, &mut peer, &mut w, body.as_mut(), STONE, (12, 63, 12, 1));
            assert_eq!(flags(&rc), (true, true, false), "{got:?}");
            assert_eq!(got.len(), 1, "the click goes out once: {got:?}");
            assert_eq!(w.get_block(12, 64, 12), STONE, "the client's world has the block before the server says so");
            assert_eq!(rc.used.as_ref().map(|s| s.size), Some(0), "the one stone is used up");
            // a cell the player stands in is refused before anything is sent or placed (onPlace asks with no entity ignored)
            let (rc, got) = right(&mut net, &mut peer, &mut w, body.as_mut(), STONE, (8, 63, 8, 1));
            // (`useBlock` answered false: only the in-air use follows, as `handleMouseClick` goes on to `useItem`)
            assert_eq!(flags(&rc), (false, false, true), "{got:?}");
            assert!(got.len() == 1 && got[0].starts_with(IN_AIR) && rc.used.is_none(), "{got:?}");
            assert_eq!(w.get_block(8, 64, 8), 0);
        }

        // ---- P7-2 (reopened): a randomised walk of the client's placement path

        /// A small deterministic generator (the fuzz must not depend on `rand`'s version).
        struct Xs(u64);
        impl Xs {
            fn next(&mut self) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0
            }
            fn below(&mut self, n: u64) -> u64 {
                self.next() % n
            }
            fn unit(&mut self) -> f64 {
                (self.next() >> 11) as f64 / (1u64 << 53) as f64
            }
            fn chance(&mut self, p: f64) -> bool {
                self.unit() < p
            }
        }

        /// A clicked cell: x, y, z, the face, the cursor on it.
        type RayCell = (i32, i32, i32, usize, (f32, f32, f32));

        /// The first solid cell along the view ray (the eye `o`, yaw / pitch in degrees) within `reach`, with the face it is entered through and the cursor
        /// on the face: a stepping ray, fine enough for a fuzz.
        fn ray(w: &mut World, o: (f64, f64, f64), yaw: f32, pitch: f32, reach: f64) -> Option<RayCell> {
            let (yr, pr) = ((yaw as f64).to_radians(), (pitch as f64).to_radians());
            let d = (-yr.sin() * pr.cos(), -pr.sin(), yr.cos() * pr.cos());
            let mut prev = (o.0.floor() as i32, o.1.floor() as i32, o.2.floor() as i32);
            let mut t = 0.0;
            while t < reach {
                let p = (o.0 + d.0 * t, o.1 + d.1 * t, o.2 + d.2 * t);
                let c = (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32);
                if c != prev {
                    let id = w.get_block(c.0, c.1, c.2);
                    if id != 0 && !(8..=11).contains(&id) && id != 51 {
                        let face = if c.1 > prev.1 {
                            0
                        } else if c.1 < prev.1 {
                            1
                        } else if c.2 > prev.2 {
                            2
                        } else if c.2 < prev.2 {
                            3
                        } else if c.0 > prev.0 {
                            4
                        } else {
                            5
                        };
                        let cur = ((p.0 - c.0 as f64) as f32, (p.1 - c.1 as f64) as f32, (p.2 - c.2 as f64) as f32);
                        return Some((c.0, c.1, c.2, face, (cur.0.clamp(0.0, 1.0), cur.1.clamp(0.0, 1.0), cur.2.clamp(0.0, 1.0))));
                    }
                    prev = c;
                }
                t += 0.005;
            }
            None
        }

        /// One seed: a player on a stone plain with a few blocks about walks, jumps, sneaks and looks at random while it right-clicks (the button held
        /// or tapped) blocks and items from `ITEMS`; the server's answers come back `lag` ticks late, refusing a block that the player's box (where
        /// the server last saw it) overlaps. Returns the number of blocks the client placed, or the panic's text.
        fn fuzz_seed(seed: u64, ticks: usize, items: &[i32]) -> Result<usize, String> {
            let mut rng = Xs(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            for _ in 0..4 {
                rng.next();
            }
            let last = std::cell::Cell::new((0, 0, 0, 0, 0usize, 0usize));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let (mut net, _peer) = remote();
                let (mut w, _) = setup(false);
                let mut b = make_remote_body("t", false);
                // a start at a random sub-block place
                let (sx, sz) = (8.0 + rng.unit(), 8.0 + rng.unit());
                b.base.set_position(sx, 64.0 + 1.62, sz);
                // some blocks about: a few pillars and a wall
                for _ in 0..rng.below(14) {
                    let (x, z) = (4 + rng.below(9) as i32, 4 + rng.below(9) as i32);
                    for y in 64..64 + 1 + rng.below(3) as i32 {
                        crate::net_client::chunks::set_block(&mut w, x, y, z, 1, 0);
                    }
                }
                let mut walk = mc_core::world::WalkClient::default();
                let mut inter = Interaction::default();
                let (mut yaw, mut pitch) = (rng.unit() as f32 * 360.0, 30.0 + rng.unit() as f32 * 60.0);
                let mut keys = mc_core::world::WalkKeys::default();
                let (mut hold, mut button, mut cooldown, mut placed) = (0usize, false, 0, 0usize);
                let mut item = items[0];
                // (tick, x, y, z, cell, block, server's verdict to apply)
                let mut answers: Vec<(usize, i32, i32, i32, i32, bool)> = Vec::new();
                let mut trail: Vec<mc_core::entity::Aabb> = Vec::new();
                let lag = rng.below(7) as usize;
                for tick in 0..ticks {
                    // the server's answers that are due
                    let due: Vec<_> = answers.iter().copied().filter(|a| a.0 <= tick).collect();
                    answers.retain(|a| a.0 > tick);
                    for (_, x, y, z, id, ok) in due {
                        if ok {
                            if w.get_block(x, y, z) == 0 {
                                w.set_block_with_metadata(x, y, z, id, 0, 3);
                            }
                        } else {
                            w.set_block_with_metadata(x, y, z, 0, 0, 3);
                        }
                    }
                    if hold == 0 {
                        hold = 3 + rng.below(25) as usize;
                        keys = mc_core::world::WalkKeys {
                            forward: rng.chance(0.4),
                            back: rng.chance(0.1),
                            left: rng.chance(0.2),
                            right: rng.chance(0.2),
                            jump: rng.chance(0.5),
                            sneak: rng.chance(0.2),
                            sprint: rng.chance(0.1),
                        };
                        button = rng.chance(0.7);
                        if rng.chance(0.3) {
                            item = items[rng.below(items.len() as u64) as usize];
                        }
                        // look: mostly down and around, sometimes anywhere
                        yaw = (yaw + (rng.unit() as f32 - 0.5) * 180.0).rem_euclid(360.0);
                        pitch = if rng.chance(0.6) { 60.0 + rng.unit() as f32 * 30.0 } else { -90.0 + rng.unit() as f32 * 180.0 };
                    } else {
                        hold -= 1;
                        // small drifts within a hold
                        yaw += (rng.unit() as f32 - 0.5) * 6.0;
                        pitch = (pitch + (rng.unit() as f32 - 0.5) * 6.0).clamp(-90.0, 90.0);
                    }
                    b.base.yaw = yaw;
                    b.living.pitch = pitch;
                    if cooldown > 0 {
                        cooldown -= 1;
                    }
                    if button && cooldown == 0 {
                        cooldown = 4;
                        let eye = (b.base.x, b.base.y, b.base.z);
                        // (a cell in a chunk that is not loaded cannot be clicked in a game: the loaded area reaches far past the player's)
                        let loaded = |w: &World, x: i32, z: i32| w.chunk(x >> 4, z >> 4).is_some();
                        if let Some((x, y, z, face, cursor)) = ray(&mut w, eye, yaw, pitch, 4.5).filter(|c| loaded(&w, c.0 + [0, 0, 0, 0, -1, 1][c.3], c.2 + [0, 0, -1, 1, 0, 0][c.3])) {
                            let held = Some(ItemStack::new(item, 64, 0));
                            last.set((item, x, y, z, face, tick));
                            let rc = right_click_block(&mut inter, &mut net, &mut w, Some(&mut b), 0, &held, false, (x, y, z, face), cursor);
                            if rc.sent {
                                let cell = (x + [0, 0, 0, 0, -1, 1][face], y + [-1, 1, 0, 0, 0, 0][face], z + [0, 0, -1, 1, 0, 0][face]);
                                if w.get_block(cell.0, cell.1, cell.2) == item && item < 256 {
                                    placed += 1;
                                    // the server's view of the player: the box of `lag` ticks ago
                                    let seen = trail.len().saturating_sub(lag + 1);
                                    let overlaps = trail.get(seen).is_some_and(|bx| {
                                        let (x0, y0, z0) = (cell.0 as f64, cell.1 as f64, cell.2 as f64);
                                        bx.max_x > x0 && bx.min_x < x0 + 1.0 && bx.max_y > y0 && bx.min_y < y0 + 1.0 && bx.max_z > z0 && bx.min_z < z0 + 1.0
                                    });
                                    answers.push((tick + lag, cell.0, cell.1, cell.2, item, !overlaps));
                                }
                            }
                        }
                    }
                    walk.tick(&mut w, &mut b, &keys);
                    trail.push(b.base.shape);
                    assert!(b.base.x.is_finite() && b.base.y.is_finite() && b.base.z.is_finite(), "the body left the number line at tick {tick}");
                }
                placed
            }));
            result.map_err(|e| format!("{} (item {} on {},{},{} face {} at tick {})", crate::player::panic_text(e), last.get().0, last.get().1, last.get().2, last.get().3, last.get().4, last.get().5))
        }

        /// The items the fuzz holds: the common blocks, then the shaped ones (slabs, stairs, logs, fences, torches, ladders, glass) and every item with a client `useOn`.
        const FUZZ_ITEMS: [i32; 61] = [
            1, 3, 4, 5, 12, 17, 20, 24, 35, 44, 45, 53, 54, 58, 61, 67, 85, 50, 65, 78, 82, 96, 107, 108, 295, 361, 362, 372, 391, 392, 338, 354, 287, 356, 404, 379, 380, 390, 331, 351, 259, 290, 291, 292, 293, 294, 328, 342, 343,
            407, 408, 324, 330, 397, 420, 355, 323, 321, 389, 2256, 326,
        ];

        /// `MC_FUZZ_SEEDS=N` (default 40) seeds of 600 ticks each; the first panic names the seed.
        #[test]
        fn a_random_walk_that_places_blocks_around_the_own_box_never_panics() {
            let n: u64 = std::env::var("MC_FUZZ_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
            let from: u64 = std::env::var("MC_FUZZ_FROM").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
            let mut bad = Vec::new();
            let mut total = 0;
            for seed in from..from + n {
                match fuzz_seed(seed, 600, &FUZZ_ITEMS) {
                    Ok(p) => total += p,
                    Err(e) => bad.push(format!("seed {seed}: {e}")),
                }
            }
            eprintln!("[fuzz] {n} seeds from {from}: {total} blocks placed, {} failures", bad.len());
            assert!(bad.is_empty(), "{bad:#?}");
            assert!(total > 0, "the fuzz placed nothing");
        }

        /// A jumping player holding the button down places a block under its feet every fourth tick (`useKeyCooldown`); the server's
        /// confirmation of each block arrives `lag` ticks later. Returns, per tick, the body's (y, speed x, speed z, on ground) and the
        /// number of blocks placed.
        fn pillar(lag: usize, predict: bool) -> (Vec<(f64, f64, f64, bool)>, usize) {
            let (mut net, _peer) = remote();
            let (mut w, _) = setup(false);
            let mut b = make_remote_body("t", false);
            b.base.set_position(8.5, 64.0 + 1.62, 8.5);
            let mut walk = mc_core::world::WalkClient::default();
            let mut inter = Interaction::default();
            let held = Some(ItemStack::new(STONE, 64, 0));
            let (mut cooldown, mut placed) = (0, 0);
            let mut confirm: Vec<(usize, i32)> = Vec::new();
            let mut out = Vec::new();
            for tick in 0..130 {
                // the server's answers that have arrived: the block is set (again)
                let due: Vec<(usize, i32)> = confirm.iter().copied().filter(|&(at, _)| at <= tick).collect();
                confirm.retain(|&(at, _)| at > tick);
                for (_, y) in due {
                    w.set_block_with_metadata(8, y, 8, STONE, 0, 3);
                }
                if cooldown > 0 {
                    cooldown -= 1;
                }
                // `Minecraft.tick`: the button held and the cooldown over -> `handleMouseClick(1)` on the block under the crosshair (straight down)
                if tick >= 3 && cooldown == 0 {
                    cooldown = 4;
                    let mut top = 63;
                    while w.get_block(8, top + 1, 8) != 0 {
                        top += 1;
                    }
                    right_click_block(&mut inter, &mut net, &mut w, Some(&mut b), 0, &held, false, (8, top, 8, 1), (0.5, 1.0, 0.5));
                    if w.get_block(8, top + 1, 8) != 0 {
                        placed += 1;
                        confirm.push((tick + lag, top + 1));
                        if !predict {
                            // (the client before P8-6: nothing placed here until the server says so)
                            w.set_block_with_metadata(8, top + 1, 8, 0, 0, 3);
                        }
                    }
                }
                let keys = mc_core::world::WalkKeys { jump: tick >= 3, ..Default::default() };
                walk.tick(&mut w, &mut b, &keys);
                out.push((b.base.y, b.base.velocity_x, b.base.velocity_z, b.base.on_ground));
            }
            (out, placed)
        }

        #[test]
        fn pillar_jumping_does_not_depend_on_how_late_the_server_answers() {
            let (instant, placed) = pillar(0, true);
            assert!(placed >= 10, "ten blocks in 130 ticks: {placed}");
            for lag in [1, 3, 6] {
                let (slow, _) = pillar(lag, true);
                assert_eq!(slow, instant, "lag {lag}");
            }
            // the body never leaves the column, and it climbs
            assert!(instant.iter().all(|t| t.1 == 0.0 && t.2 == 0.0));
            assert!(instant.last().unwrap().0 > 64.0 + 1.62 + 9.0);
        }

        #[test]
        fn without_the_local_block_a_late_server_drops_the_player_into_it_and_pushes_it_out() {
            // (what P8-6 fixed: the same pillar when only the server's answer places the block)
            let (instant, _) = pillar(0, true);
            let (late, _) = pillar(5, false);
            assert_ne!(late, instant);
            assert!(late.iter().any(|t| t.1 != 0.0 || t.2 != 0.0), "pushed sideways out of the block it fell into");
        }

        #[test]
        fn a_slab_does_not_merge_under_the_own_player_but_does_elsewhere() {
            let (mut net, mut peer) = remote();
            let (mut w, mut body) = setup(true);
            // a bottom slab at (8, 63, 8) with the player standing in the cell's upper half: the double slab's box meets the player's
            w.set_block_with_metadata(8, 63, 8, 44, 0, 0);
            body.as_mut().unwrap().base.set_position(8.5, 63.5 + 1.62, 8.5);
            let mut inter = Interaction::default();
            let held = Some(ItemStack::new(44, 2, 0));
            let rc = right_click_block(&mut inter, &mut net, &mut w, body.as_mut(), 0, &held, false, (8, 63, 8, 1), (0.5, 0.5, 0.5));
            assert_eq!((rc.took, rc.sent), (true, true), "SlabItem.useOn answers true whether or not it merged");
            assert_eq!(w.get_block(8, 63, 8), 44, "isUnobstructed(box) with no entity counts the player");
            assert_eq!(rc.used.as_ref().map(|s| s.size), Some(2));
            // the same slab with nobody in the way
            w.set_block_with_metadata(12, 63, 12, 44, 0, 0);
            let rc = right_click_block(&mut inter, &mut net, &mut w, body.as_mut(), 0, &held, false, (12, 63, 12, 1), (0.5, 0.5, 0.5));
            assert_eq!(w.get_block(12, 63, 12), 43);
            assert_eq!(rc.used.as_ref().map(|s| s.size), Some(1));
            let _ = received(&mut net, &mut peer);
        }

        /// P7-3 (placing under water): the cell of the water is replaceable (`Material.isReplaceable`): the click is sent as it is on land
        /// and the client's own `useOn` puts the block in the water cell at once, one less in the hand. A block placed in the player's own
        /// cell in the water is refused as on land.
        #[test]
        fn a_block_is_placed_into_a_water_cell_as_on_land() {
            let (mut net, mut peer) = remote();
            let (mut w, mut body) = setup(true);
            for y in 64..70 {
                for x in 0..16 {
                    for z in 0..16 {
                        crate::net_client::chunks::set_block(&mut w, x, y, z, 9, 0);
                    }
                }
            }
            let mut inter = Interaction::default();
            let held = Some(ItemStack::new(4, 3, 0));
            let rc = right_click_block(&mut inter, &mut net, &mut w, body.as_mut(), 0, &held, false, (10, 63, 8, 1), (0.5, 1.0, 0.5));
            assert_eq!((rc.took, rc.sent), (true, true));
            assert_eq!(w.get_block(10, 64, 8), 4, "the cobblestone is in the water cell");
            assert_eq!(rc.used.as_ref().map(|s| s.size), Some(2));
            let got = received(&mut net, &mut peer);
            assert!(got.iter().any(|g| g.starts_with("15: x=10;y=63;z=8;face=1;")), "{got:?}");
            // against the side of that block: the water beside it
            let rc = right_click_block(&mut inter, &mut net, &mut w, body.as_mut(), 0, &held, false, (10, 64, 8, 5), (0.0, 0.5, 0.5));
            assert_eq!((rc.took, rc.sent), (true, true));
            assert_eq!(w.get_block(11, 64, 8), 4);
            // into the own player's cell
            let rc = right_click_block(&mut inter, &mut net, &mut w, body.as_mut(), 0, &held, false, (8, 63, 8, 1), (0.5, 1.0, 0.5));
            assert!(!rc.sent, "the player stands there");
            assert_eq!(w.get_block(8, 64, 8), 9);
        }

        #[test]
        fn another_snow_layer_is_not_added_inside_the_own_player_but_is_elsewhere() {
            let (mut net, mut peer) = remote();
            let (mut w, mut body) = setup(true);
            // a one-layer snow cover at (8, 64, 8), the player standing in it (its box is 0.125 high: the stone below is the floor)
            w.set_block_with_metadata(8, 64, 8, 78, 1, 0);
            let mut inter = Interaction::default();
            let held = Some(ItemStack::new(78, 2, 0));
            right_click_block(&mut inter, &mut net, &mut w, body.as_mut(), 0, &held, false, (8, 64, 8, 1), (0.5, 0.5, 0.5));
            assert_eq!(w.get_block_metadata(8, 64, 8), 1, "SnowLayerItem: isUnobstructed(box) with no entity counts the player");
            w.set_block_with_metadata(12, 64, 12, 78, 1, 0);
            let rc = right_click_block(&mut inter, &mut net, &mut w, body.as_mut(), 0, &held, false, (12, 64, 12, 1), (0.5, 0.5, 0.5));
            assert_eq!(w.get_block_metadata(12, 64, 12), 2);
            assert_eq!(rc.used.as_ref().map(|s| s.size), Some(1));
            let _ = received(&mut net, &mut peer);
        }

        #[test]
        fn the_hand_drops_when_the_count_changed_or_in_creative_but_not_for_an_emptied_slot() {
            assert!(block_click_hand(5, 4, false));
            assert!(!block_click_hand(5, 5, false));
            assert!(block_click_hand(5, 5, true));
            assert!(!block_click_hand(1, 0, false));
            assert!(!block_click_hand(1, 0, true));
        }

        #[test]
        fn with_nothing_held_the_click_is_sent_and_no_in_air_use_follows() {
            let (mut net, mut peer) = remote();
            let (mut w, _) = setup(false);
            let mut inter = Interaction::default();
            let rc = right_click_block(&mut inter, &mut net, &mut w, None, 0, &None, false, (12, 63, 12, 1), (0.5, 1.0, 0.5));
            assert_eq!(flags(&rc), (false, true, false));
            assert_eq!(received(&mut net, &mut peer).iter().filter(|g| !g.starts_with("2:")).count(), 1);
        }
    }
    /// P8-6: `InputClientPlayerEntity.pushAwayFrom` against the original client's numbers (`tools/scripts/check_p8_6_inside.py`, the
    /// scenes `p86_stone_edge` ... : the body pinned at rest, one tick of the real `InputClientPlayerEntity`, x / z / speeds of live tick 1).
    mod push_inside {
        use super::*;
        use mc_core::world::{WalkClient, WalkKeys};

        /// Stone ground (top y 3) round (264, 248); `put` places the case's blocks; the body is pinned at (x, 4.000001, z) at rest, in the air.
        fn tick_once(put: &[(i32, i32, i32, i32, i32)], x: f64, z: f64, client: bool) -> (f64, f64, f64, f64) {
            let info = LoginInfo { entity_id: 1, game_mode: 1, hardcore: false, dimension: 0, difficulty: 0, max_players: 20, generator: String::new() };
            let mut w = client_world(&info);
            let mut blocks = vec![0u8; 16 * 16 * 128];
            for bx in 0..16 {
                for bz in 0..16 {
                    for y in 0..4 {
                        blocks[bx << 11 | bz << 7 | y] = 1;
                    }
                }
            }
            for cx in 15..=17 {
                for cz in 14..=16 {
                    w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
                }
            }
            for &(bx, by, bz, id, meta) in put {
                w.set_block_with_metadata(bx, by, bz, id, meta, 0);
            }
            let mut b = make_remote_body("t", true);
            b.base.set_position(x, 5.620001, z);
            b.base.on_ground = false;
            b.base.velocity_x = 0.0;
            b.base.velocity_y = 0.0;
            b.base.velocity_z = 0.0;
            if client {
                WalkClient::default().tick(&mut w, &mut b, &WalkKeys::default());
            } else {
                w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
            }
            (b.base.x, b.base.z, b.base.velocity_x, b.base.velocity_z)
        }

        const COLUMN: [(i32, i32, i32, i32, i32); 2] = [(264, 4, 248, 1, 0), (264, 5, 248, 1, 0)];

        #[test]
        fn a_body_in_a_stone_block_is_pushed_to_the_nearest_free_side_as_the_original_does() {
            // (live tick 1 of p86_stone_edge, p86_stone_center and p86_stone_corner)
            assert_eq!(tick_once(&COLUMN, 264.3, 248.5, true), (264.1999999985099, 248.60000000149012, -0.09100000397861008, 0.09100000397861008));
            assert_eq!(tick_once(&COLUMN, 264.5, 248.5, true), (264.6000000014901, 248.5, 0.09100000397861008, 0.0));
            assert_eq!(tick_once(&COLUMN, 264.1, 248.1, true), (264.1, 247.99999999850988, 0.0, -0.09100000397861008));
            // (p86_stone_width: the corner 0.21 from the middle is just inside the next cell; p86_stone_order: two corners in the stone
            // push the other way, the later call wins)
            assert_eq!(tick_once(&COLUMN, 264.795, 248.5, true), (264.795, 248.39999999850988, 0.0, -0.09100000397861008));
            assert_eq!(tick_once(&COLUMN, 264.9, 248.5, true), (264.9, 248.39999999850988, 0.0, -0.09100000397861008));
        }

        #[test]
        fn only_the_head_cell_pushes_too_and_glass_or_a_slab_does_not() {
            // (p86_head_only; p86_glass and p86_slab: the body stays in them)
            assert_eq!(tick_once(&[(264, 5, 248, 1, 0)], 264.3, 248.5, true), (264.1999999985099, 248.60000000149012, -0.09100000397861008, 0.09100000397861008));
            assert_eq!(tick_once(&[(264, 4, 248, 20, 0), (264, 5, 248, 20, 0)], 264.3, 248.5, true), (264.3, 248.5, 0.0, 0.0));
            assert_eq!(tick_once(&[(264, 4, 248, 44, 0)], 264.3, 248.5, true), (264.3, 248.5, 0.0, 0.0));
        }

        #[test]
        fn the_walking_oracles_body_does_not_push_itself() {
            // (the server-side body of the `worldwalk` oracle runs no InputClientPlayerEntity code)
            assert_eq!(tick_once(&COLUMN, 264.3, 248.5, false), (264.3, 248.5, 0.0, 0.0));
        }
    }
    /// Q9 (play-test 3): the player on a vehicle of a server game. The body has the vehicle (`Entity.vehicle`: the model sits, the body angle
    /// follows a living vehicle's, the HUD shows its health or the jump bar) and the horse jump of `tickMovement` goes out as packet 19.
    mod riding_own {
        use super::place_precheck::{received, remote};
        use super::*;
        use mc_net::packets::{SyncedEntry, SyncedValue};

        fn horse_flags(v: i32) -> Option<Vec<Option<SyncedEntry>>> {
            Some(vec![Some(SyncedEntry { type_: 2, id: 16, value: Some(SyncedValue::Int(v)), dirty: true })])
        }

        /// A game on a loopback connection with a body, a cart (id 8) and a saddled horse (id 5) next to it.
        fn game() -> (Box<RemoteGame>, std::net::TcpStream, World, Box<PlayerEntity>) {
            let (net, peer) = remote();
            let info = LoginInfo { entity_id: 1, game_mode: 0, hardcore: false, dimension: 0, difficulty: 1, max_players: 20, generator: String::new() };
            let mut r = Box::new(RemoteGame::new(Box::new(net), info.clone()));
            let w = client_world(&info);
            assert!(r.net.entities.add_object(8, 10, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
            assert!(r.net.entities.add_mob(5, 100, (12 * 32, 64 * 32, 8 * 32), 0, 0, 0, &horse_flags(2 | 4)));
            r.net.entities.own_id = Some(1);
            let b = make_remote_body("Rider", false);
            (r, peer, w, b)
        }

        fn packets(r: &mut RemoteGame, peer: &mut std::net::TcpStream, id: u8) -> Vec<String> {
            let prefix = format!("{id}: ");
            received(&mut r.net, peer).into_iter().filter(|p| p.starts_with(&prefix)).collect()
        }

        #[test]
        fn the_body_has_the_vehicle_it_rides_and_loses_it_when_it_gets_off() {
            let (mut r, _peer, mut w, mut b) = game();
            let keys = WalkKeys::default();
            assert!(!tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0), "no vehicle: walking");
            assert_eq!(b.base.vehicle, None);
            r.vehicle = Some(8);
            assert!(tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0));
            assert_eq!(b.base.vehicle, Some(8));
            let c = r.net.entities.map[&8].entity.base().clone();
            assert_eq!((b.base.x, b.base.z), (c.x, c.z));
            // `startRiding(null)`
            r.vehicle = None;
            assert!(!tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0));
            assert_eq!(b.base.vehicle, None);
            // a vehicle the server never told about (or has removed) is no vehicle
            r.vehicle = Some(99);
            assert!(!tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0));
            assert_eq!(b.base.vehicle, None);
        }

        /// Audit 1115 #1: a respawn clears the ride, so the vehicle that comes back into range does not seat the new body.
        #[test]
        fn a_respawn_forgets_the_vehicle_and_the_ride_state() {
            let (mut r, _peer, mut w, mut b) = game();
            let keys = WalkKeys::default();
            r.vehicle = Some(8);
            assert!(tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0));
            r.net.entities.local_ride = Some((0.98, 10.0));
            r.net.entities.ride_turn = Some((1.0, 2.0));
            r.net.entities.vehicle_out = Some(mc_net::vehicle_channel::VehicleMove { id: 8, x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, velocity: (0.0, 0.0, 0.0), flags: 0, seq: 1 });
            r.forget_ride();
            assert_eq!(r.vehicle, None);
            assert!(r.net.entities.local_ride.is_none() && r.net.entities.ride_turn.is_none() && r.net.entities.vehicle_out.is_none());
            // the cart is tracked again (it is still in the table): the new body walks
            assert!(!tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0));
            assert_eq!(b.base.vehicle, None);
        }

        #[test]
        fn riding_counts_the_distance_of_the_vehicle_it_is_on() {
            use mc_core::stats::*;
            let (mut r, _peer, mut w, mut b) = game();
            assert!(r.net.entities.add_object(9, 1, (20 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
            assert!(r.net.entities.add_mob(6, 90, (24 * 32, 64 * 32, 8 * 32), 0, 0, 0, &None));
            let keys = WalkKeys::default();
            for (id, stat) in [(8, CM_MINECART), (9, CM_SAILED), (6, CM_PIG)] {
                b.local_stats = Some(Vec::new());
                r.vehicle = Some(id);
                assert!(tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0));
                let seated = totals(&b);
                assert_eq!(seated.get(&MINUTES_PLAYED), Some(&1), "the riding tick is a tick");
                // the vehicle moves half a block: 50 cm of that vehicle's statistic
                b.local_stats = Some(Vec::new());
                r.net.entities.map.get_mut(&id).unwrap().entity.base_mut().x += 0.5;
                assert!(tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0));
                let t = totals(&b);
                let cm = t.get(&stat).copied().unwrap_or(0);
                assert!((49..=51).contains(&cm), "vehicle {id}: {t:?}");
                assert_eq!(t.len(), 2, "only minutes and {stat}: {t:?}");
            }
            // a horse has no distance statistic
            b.local_stats = Some(Vec::new());
            r.vehicle = Some(5);
            tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0);
            r.net.entities.map.get_mut(&5).unwrap().entity.base_mut().x += 0.5;
            b.local_stats = Some(Vec::new());
            tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0);
            assert_eq!(totals(&b).len(), 1, "{:?}", totals(&b));
            // `bp_more_stats`: the horse has a distance of its own
            w.backports = mc_backports::Backports::none().with(mc_backports::Feature::MoreStats, true);
            b.local_stats = Some(Vec::new());
            tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0);
            r.net.entities.map.get_mut(&5).unwrap().entity.base_mut().x += 0.5;
            b.local_stats = Some(Vec::new());
            tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0);
            let t = totals(&b);
            let cm = t.get(&mc_core::bp_ext::stats::CM_HORSE).copied().unwrap_or(0);
            assert!((49..=51).contains(&cm), "{t:?}");
        }

        #[test]
        fn the_jump_key_on_a_horse_sends_the_power_when_it_is_let_go() {
            let (mut r, mut peer, mut w, mut b) = game();
            r.vehicle = Some(5);
            let held = WalkKeys { jump: true, ..WalkKeys::default() };
            let mut sizes = Vec::new();
            for _ in 0..4 {
                assert!(tick_riding(&mut r, &mut w, &mut b, &held, 0.0, 0.0));
                sizes.push(r.horse_jump.size());
            }
            // (pressed: 0, then the timer 1, 2, 3 in tenths)
            assert_eq!(sizes, vec![0.0, 0.1f32, 2.0f32 * 0.1f32, 3.0f32 * 0.1f32]);
            assert!(packets(&mut r, &mut peer, 19).is_empty(), "nothing goes out while the key is held");
            assert!(tick_riding(&mut r, &mut w, &mut b, &WalkKeys::default(), 0.0, 0.0));
            let power = (3.0f32 * 0.1f32 * 100.0f32) as i32;
            let got = packets(&mut r, &mut peer, 19);
            assert_eq!(got.len(), 1, "{got:?}");
            assert!(got[0].contains("action=6") && got[0].contains(&format!("data={power}")), "{}", got[0]);
        }

        #[test]
        fn the_jump_packet_comes_before_the_input_packets_of_its_tick() {
            let (mut r, mut peer, mut w, mut b) = game();
            r.vehicle = Some(5);
            let held = WalkKeys { jump: true, ..WalkKeys::default() };
            tick_riding(&mut r, &mut w, &mut b, &held, 0.0, 0.0);
            tick_riding(&mut r, &mut w, &mut b, &WalkKeys::default(), 0.0, 0.0);
            let ids: Vec<String> = received(&mut r.net, &mut peer).into_iter().filter(|p| !p.starts_with("2:")).map(|p| p.split(':').next().unwrap().to_string()).collect();
            // tick 1: angles (12), input (27); tick 2: the jump (19), angles, input
            assert_eq!(ids, ["12", "27", "19", "12", "27"]);
        }

        #[test]
        fn a_cart_sends_no_jump_and_has_no_bar() {
            let (mut r, mut peer, mut w, mut b) = game();
            r.vehicle = Some(8);
            let held = WalkKeys { jump: true, ..WalkKeys::default() };
            for keys in [held, held, WalkKeys::default()] {
                tick_riding(&mut r, &mut w, &mut b, &keys, 0.0, 0.0);
            }
            assert!(packets(&mut r, &mut peer, 19).is_empty());
            assert_eq!(r.horse_jump.size(), 0.0);
        }

        /// `bp_boats`: the rider's seat is 1.6.4's (`BoatEntity.updateRiderPosition`: the boat's place plus 0.4 along `(cos yaw, sin yaw)`, the
        /// height `-0.3 + (eye height - 0.5)`) and it is drawn the way 1.6.4 draws it: seated in `tick_riding` before the boat moves, so at a
        /// speed `v` the rider stands `0.4 - v` ahead of the hull's centre (0 at the modern top speed), 0.4 at rest (play-test 2026-10-31: re-seating
        /// the body after the boat's move put it a full 0.4 forward at every speed, "far forward in the chair").
        #[test]
        fn a_driver_sits_where_1_6_4_seats_it_at_rest_and_at_speed() {
            let (mut r, _peer, mut w, mut b) = game();
            w.backports = mc_backports::Backports::none().with(mc_backports::Feature::Boats, true);
            assert!(r.net.entities.add_object(9, 1, (20 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
            r.vehicle = Some(9);
            r.net.entities.attach(1, 9, 1);
            let boat = |r: &RemoteGame| match &r.net.entities.map[&9].entity {
                Entity::Boat(bt) => (bt.last_x, bt.last_y, bt.last_z, bt.base.x, bt.base.y, bt.base.z, bt.base.yaw),
                _ => unreachable!(),
            };
            // at rest: exactly 0.4 along the heading, at the height of 1.6.4's seat
            for yaw in [0.0f32, 90.0, 37.0, -140.0] {
                if let Some(crate::net_client::entities::RemoteEntity { entity: Entity::Boat(bt), .. }) = r.net.entities.map.get_mut(&9) {
                    bt.base.yaw = yaw;
                }
                for _ in 0..3 {
                    tick_riding(&mut r, &mut w, &mut b, &WalkKeys::default(), 0.0, 0.0);
                }
                let (_, _, _, x, y, z, _) = boat(&r);
                let a = yaw as f64 * std::f64::consts::PI / 180.0;
                assert!((b.base.x - (x + a.cos() * 0.4)).abs() < 1e-9 && (b.base.z - (z + a.sin() * 0.4)).abs() < 1e-9, "yaw {yaw}: at rest");
                assert!((b.base.y - (y - 0.3 + (b.base.eye_height as f64 - 0.5))).abs() < 1e-6, "yaw {yaw}: the height");
                assert!((b.living.last_x - b.base.x).abs() < 1e-9 && (b.living.last_z - b.base.z).abs() < 1e-9, "no drift at rest");
            }
            // at the top speed (0.4 a tick along the heading, yaw 0): 1.6.4's one tick of lag, at every partial tick
            if let Some(crate::net_client::entities::RemoteEntity { entity: Entity::Boat(bt), .. }) = r.net.entities.map.get_mut(&9) {
                bt.base.yaw = 0.0;
            }
            for tick in 0..12 {
                tick_riding(&mut r, &mut w, &mut b, &WalkKeys { forward: true, ..WalkKeys::default() }, 0.0, 0.0);
                if let Some(crate::net_client::entities::RemoteEntity { entity: Entity::Boat(bt), .. }) = r.net.entities.map.get_mut(&9) {
                    (bt.base.velocity_x, bt.base.velocity_z) = (0.4, 0.0);
                }
                r.net.entities.tick(&mut w);
                if tick < 3 {
                    continue;
                }
                let (lx, _, _, x, _, _, _) = boat(&r);
                assert!((x - lx - 0.4).abs() < 0.01, "the boat moves 0.4 a tick");
                for part in 0..=4 {
                    let t = part as f64 / 4.0;
                    let boat_x = lx + (x - lx) * t;
                    let rider_x = b.living.last_x + (b.base.x - b.living.last_x) * t;
                    assert!((rider_x - boat_x).abs() < 0.01, "tick {tick} t {t}: 0.4 seat - 0.4 lag = the hull's centre, got {}", rider_x - boat_x);
                }
            }
        }

        /// A horse that turns with its rider (the rider's yaw is the horse's, body and head with it): the angle the rider's model is drawn
        /// at follows the horse's body between two ticks.
        #[test]
        fn the_riders_body_angle_follows_the_horse() {
            let (mut r, _peer, mut w, _b) = game();
            r.vehicle = Some(5);
            r.net.entities.attach(1, 5, 1);
            let mut yaw = 0.0f32;
            let mut last = (0.0, 0.0);
            for _ in 0..8 {
                yaw += 20.0;
                r.net.entities.own_look = Some((yaw, 0.0));
                r.net.entities.local_ride = Some((0.98, yaw));
                r.net.entities.tick(&mut w);
                let Entity::PathMob(m) = &r.net.entities.map[&5].entity else { unreachable!() };
                last = (m.living.last_body_yaw, m.living.body_yaw);
            }
            assert_eq!(last, (140.0, 160.0), "the horse's body is the rider's yaw");
            // the drawn body: the horse's between its two ticks (140 + 20 / 4 = 145), the head 5 degrees away: inside the 85, kept
            let drawn = crate::entity_render::rider_body_yaw(150.0, last.0, last.1, 0.25);
            assert_eq!(drawn, 145.0);
        }

        #[test]
        fn a_head_turned_far_from_the_mount_pulls_the_body_after_it() {
            // the head 120 degrees from a still mount: held at 85, a fifth of the excess pulls it further (85 * 85 > 2500)
            assert_eq!(crate::entity_render::rider_body_yaw(120.0, 0.0, 0.0, 0.5), 120.0 - 85.0 + 85.0 * 0.2);
            assert_eq!(crate::entity_render::rider_body_yaw(-120.0, 0.0, 0.0, 0.5), -120.0 + 85.0 - 85.0 * 0.2);
            // just inside the 85: not clamped, pulled by a fifth of it
            assert_eq!(crate::entity_render::rider_body_yaw(84.5, 0.0, 0.0, 0.5), 84.5f32 - 84.5f32 + 84.5f32 * 0.2);
            assert_eq!(crate::entity_render::rider_body_yaw(-84.5, 0.0, 0.0, 0.5), -84.5f32 + 84.5f32 + -84.5f32 * 0.2);
            // within 50 degrees (50 * 50 = 2500): the body is the mount's
            assert_eq!(crate::entity_render::rider_body_yaw(50.0, 0.0, 0.0, 0.5), 0.0);
            // the short way round: 350 -> 10 at half is 0 (360)
            assert_eq!(crate::entity_render::rider_body_yaw(0.0, 350.0, 10.0, 0.5), 0.0);
        }
    }
}
