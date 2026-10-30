# Backports BP-8/9 (modern boats, `bp_boats`): choices made

Spec: PLAN.md item 24, user answer 10 and the v0.6.22 playtest notes. No decompiled 1.21.7 at hand: numbers are from my reading of `AbstractBoat`
(`floatBoat`, `controlBoat`, `getStatus`), all in `mc-core/src/bp_ext/boats.rs`; world code `world/boats_modern.rs`; wire `mc-net/src/vehicle_channel.rs`.

- **Frame**: the heading stays 1.6.4's yaw (travel = `(cos yaw, sin yaw)`, the model's long axis; modern yaw + 90). The renderer and the rider offset are
  untouched, so the SEAT IS 1.6.4's exactly (0.4 along the heading; pinned by a test). The hull is symmetric, so "front" is only where the seat leans.
  I could not see the "sits at the back" complaint in a window (no local build): if it persists with the switch on, the seat constant is `boats::seat_offset`
  (and `vehicle_rider_position` in `world/vehicles.rs`, unchanged).
- **Controls**: A/D (the sideways input field) turn up to 10 deg/tick, W 0.04, S 0.005, A or D alone creeps 0.005; water friction 0.9 so top speed 0.4/tick (8 b/s,
  1.6.4 capped at 0.35). The driver's view turns with the boat, clamped 105 deg from the heading (client, `ride_turn`).
- **Floating**: modern status (in water / under / under flowing / on land / in air) with the modern buoyancy: rests 65 % submerged, bobs, drifts with flowing
  water (the 1.6.4 flow push is kept, friction 0.9 balances it). On land friction 0.6 (halved for a player aboard): it can be pushed slowly. No snap on leaving the air.
- **No ice**: `ground_friction` is 0.6 for every block (test). Boats nowhere break from a bump, a fall or speed (modern's "fall > 3 onto land breaks" NOT ported: the user
  said only player punches break a boat); punches/fire/lava/cactus still use the 1.6.4 damage path and drop the boat ITEM.
- **Client authority**: the driving client runs the physics and sends `MCRS|Vehicle` every tick (id, position, yaw, velocity). The server takes a move if the
  sender rides that boat, the move is <= 1.0 sideways / 4.0 vertically from the boat's last place, <= 3 per tick and the chunk is loaded; it then leaves the boat to
  the client for 3 ticks after the last move, and simulates it itself from the rider's input fields when packets stop. No collision re-check on the server. The
  driver's client ignores the server's position/velocity of its boat unless it is > 6 blocks off (teleport). Other viewers ease to the tracker's packets like an
  empty boat. Moves are not rewound when refused (the server's own simulation then pulls the boat, the client takes it past 6 blocks).
- **Animals**: an empty boat takes the first pig/cow/sheep/chicken/mooshroom/wolf/ocelot/villager that overlaps its box (inflated 0.2, -0.01) and is narrower than
  1.375; modern takes any living land mob, I limited it to animals (+ villager) per the user's words. One rider: a boat with anybody aboard refuses a player.
  Mobs stay until the boat is gone.
- **Leads**: kept; a modern boat skips the extra 0.9 drag of `bp_leads` (its own friction has it).
- **Not done**: no screenshot (no local build); paddles none by request; boats pushing mobs; two-seat; ice/slime friction.
