package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;

/**
 * The fishing rod (item 346) and its bobber. A flat stone stage (cleared to air above, 50 blocks west and 30 east of the
 * player, a pond of 11 x 11 x 3 water from 5 blocks east) is made at 2 ({@code wfill}); the player (a second one watches,
 * joined at 40) casts looking east ({@code look}, then {@code PlayerUse} in the air) and:
 * <ul>
 * <li>A: casts into the pond; the bobber's own Random is pinned so that {@code nextInt(500)} is 0 ({@code epin}: a bite
 *     the moment it is in the water, again whenever the fish timer has run down) and the line is reeled in on a bite (a raw
 *     fish, an experience orb, the statistic, wear 1);</li>
 * <li>B: casts into the pond and reels in before any bite (nothing, wear 0);</li>
 * <li>C: casts steeply onto the stone (the bobber is "in the ground", which it never learns the block of) and reels in (wear 2);</li>
 * <li>D: a cow 3 blocks east (hit by the bobber: hooked) and reeled in (the cow is pulled, wear 3);</li>
 * <li>E: casts and changes the hotbar slot (the bobber is removed by its next tick), changes back;</li>
 * <li>F: casts and walks 40 blocks west in steps of 5 and back (the bobber is removed beyond 32 blocks);</li>
 * <li>G: in the rain ({@code wweather}) a cast with {@code nextInt(300)} pinned (the rain bound), reeled in on a bite;</li>
 * <li>J: casts straight up: the bobber comes back down through the thrower (its box is hit, 0 damage: nothing is hooked, and the
 *     block ray trace is overruled), lands on the stone by its own move (the step sound) and is reeled in;</li>
 * <li>K: the thrower's exemption (a bobber passes its own thrower for its first 5 air ticks) against a wall: cast west at the height
 *     of the wall, the player steps into the path just before the bobber's 4th air tick (exempt: the wall is hit, the bobber is in
 *     the ground) and, the other time, before its 5th (hit: the entity hit overrules the wall's); then the distance rule on a bobber
 *     in the ground: the player walks to a squared distance of 1023.9 from it (kept), then 1024.5 (removed);</li>
 * <li>H: a rod with 63 wear points cast onto the stone (west of a spot 14 blocks from the second player: it hears the
 *     rod break) and reeled in: it breaks (wear 2);</li>
 * <li>I: in creative mode ({@code creative}) a cast onto the stone and reeled in: the rod takes no wear.</li>
 * </ul>
 * {@code Item.random} (the cast's sound pitch) is pinned to a seed. Records: {@code wfill i:tick x0 y0 z0 x1 y1 z1 id meta
 * flags}, {@code give i:tick slot id count meta}, {@code mobat} (as {@code D157.place}), {@code wweather i:tick raining
 * rainTime}, {@code epin i:tick networkId bound value}, {@code creative i:tick flag}, {@code itemrandom l:seed}.
 */
final class ScenarioFishing extends Scenario {
    int px, py, pz;
    double hx, hz;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:2");
    }

    void give(Ctx c, int slot, int id, int count, int meta) {
        c.p.inventory.items[slot] = new ItemStack(id, count, meta);
        c.lines.add("give i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + meta);
    }

    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles a = new PlayerMovePacket.Angles();
        a.yaw = yaw;
        a.pitch = pitch;
        a.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, a);
    }

    /** The client's right-click in the air with the held item (the rod, or nothing). */
    void use(Ctx c) throws Exception {
        ItemStack s = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, s == null ? -1 : s.id, 1, s == null ? 0 : s.getMetadata(), 0.0F, 0.0F, 0.0F));
    }

    /** Pins {@code nextInt(bound)} of the bobber the player has out to 0. */
    void pin(Ctx c, int bound) throws Exception {
        Entity b = c.p.fishingBobber;
        if (b == null) throw new IllegalStateException("no bobber out at " + c.i);
        PinRandom.entity(c, b, bound, 0);
    }

    /** The client walking: a position packet {@code dx} blocks along x of where the server has the player. */
    void walk(Ctx c, double dx) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(c.p.x + dx, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
    }

    /** The client walking to a place (at most 10 blocks away). */
    void walkTo(Ctx c, double x, double z) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(x, c.p.y, c.p.y + 1.62, z, c.p.yaw, c.p.pitch, true));
    }

    int kStage, kWait;

    /** Where the player (west of the bobber, same z) is at a squared distance {@code d2} from it. */
    static double kTarget(Ctx c, Entity b, double d2) {
        double dy = b.y - c.p.y, dz = b.z - c.p.z;
        return b.x - Math.sqrt(d2 - dy * dy - dz * dz);
    }

    /** The walk of case K: steps of 9 west, then to 1023.9, three ticks later to 1024.5. */
    void kWalk(Ctx c) throws Exception {
        Entity b = c.p.fishingBobber;
        if (b == null) return;
        if (kStage == 0) {
            double t1 = kTarget(c, b, 1023.9);
            if (t1 - c.p.x < -9.0) {
                walkTo(c, c.p.x - 9.0, c.p.z);
            } else {
                walkTo(c, t1, c.p.z);
                kStage = 1;
                kWait = c.i;
            }
            c.lines.add("kwalk i:" + c.i + " i:" + kStage);
        } else if (kStage == 1 && c.i >= kWait + 3) {
            walkTo(c, kTarget(c, b, 1024.5), c.p.z);
            kStage = 2;
            c.lines.add("kwalk i:" + c.i + " i:" + kStage);
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            try {
                java.lang.reflect.Field f = Names.field(net.minecraft.item.Item.class, "random");
                f.setAccessible(true);
                f.set(null, new java.util.Random(95)); // protected static in the original
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            c.lines.add("itemrandom l:95");
        }
        if (i == 2) {
            px = net.minecraft.util.math.MathHelper.floor(c.p.x);
            py = net.minecraft.util.math.MathHelper.floor(c.p.y);
            pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            hx = c.p.x;
            hz = c.p.z;
            fill(c, px - 50, py, pz - 14, px + 30, py + 10, pz + 14, 0, 0);
            fill(c, px - 50, py - 5, pz - 14, px + 30, py - 1, pz + 14, 1, 0);
            fill(c, px + 5, py - 3, pz - 5, px + 15, py - 1, pz + 5, 9, 0);
            give(c, 0, 346, 1, 0);
        }
        // A: a cast into the pond, a bite, reeled in
        if (i == 8) look(c, -90.0F, 3.0F);
        if (i == 10) use(c);
        if (i == 11) pin(c, 500);
        if (i == 24) use(c);
        // B: reeled in before any bite
        if (i == 32) use(c);
        if (i == 44) use(c);
        // C: onto the stone, in the ground
        if (i == 50) look(c, -90.0F, 25.0F);
        if (i == 52) use(c);
        if (i == 62) use(c);
        // D: a cow in the way
        if (i == 70) D157.place(c, 92, c.p.x + 3.0, py, c.p.z, 0.0F);
        if (i == 71) look(c, -90.0F, 0.0F);
        if (i == 72) use(c);
        if (i == 78) use(c);
        // E: the slot changes with the bobber out
        if (i == 100) look(c, -90.0F, 3.0F);
        if (i == 102) use(c);
        if (i == 108) selectSlot(c, 1);
        if (i == 112) selectSlot(c, 0);
        // F: walking away beyond 32 blocks
        if (i == 120) look(c, -90.0F, 3.0F);
        if (i == 122) use(c);
        if (i >= 126 && i <= 133) walk(c, -5.0);
        if (i >= 140 && i <= 147) walk(c, 5.0);
        // G: in the rain
        if (i == 150) {
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:150 i:1 i:100000");
        }
        if (i == 183) look(c, -90.0F, 3.0F);
        if (i == 185) use(c);
        if (i == 186) pin(c, 300);
        if (i == 200) use(c);
        // J: straight up, back down through the thrower
        if (i == 202) look(c, 0.0F, -90.0F);
        if (i == 204) use(c);
        if (i == 280) use(c);
        // K: the thrower's exemption against a wall at the 4th air tick (wall 1: a block column whose east face is 4.5 west of
        // the player, x = 263) and at the 5th (wall 2: 5.5 west, x = 262); the player steps in front of the wall just before the
        // bobber's tick, so that the bobber's path to the wall (from x = 263.37 / 262.22) crosses the west face of the player's box
        // grown by 0.3 (263.25 / 262.11): `Box.clip` is null for a path that stays inside the box
        if (i == 284) fill(c, px - 5, py, pz - 1, px - 5, py + 2, pz + 1, 1, 0);
        if (i == 285) look(c, 90.0F, 0.0F);
        if (i == 287) use(c);
        if (i == 290) walkTo(c, c.p.x - 3.65, c.p.z);
        if (i == 300) use(c);
        if (i == 301) fill(c, px - 5, py, pz - 1, px - 5, py + 2, pz + 1, 0, 0);
        if (i == 302) walkTo(c, hx, hz);
        if (i == 305) fill(c, px - 6, py, pz - 1, px - 6, py + 2, pz + 1, 1, 0);
        if (i == 306) use(c);
        if (i == 310) walkTo(c, c.p.x - 4.79, c.p.z);
        if (i == 325) use(c);
        if (i == 326) fill(c, px - 6, py, pz - 1, px - 6, py + 2, pz + 1, 0, 0);
        if (i == 327) walkTo(c, hx, hz);
        // K: the distance rule on a bobber in the ground
        if (i == 330) look(c, 90.0F, 25.0F);
        if (i == 332) use(c);
        if (i >= 335 && i <= 352) kWalk(c);
        if (i >= 356 && i <= 360) {
            if (c.p.x + 9.0 < hx) walkTo(c, c.p.x + 9.0, c.p.z);
            else walkTo(c, hx, hz);
        }
        // H: the rod breaks
        if (i == 365) give(c, 0, 346, 1, 63);
        if (i == 366) walkTo(c, c.p.x + 3.0, c.p.z - 4.0);
        if (i == 367) look(c, 90.0F, 25.0F);
        if (i == 369) use(c);
        if (i == 379) use(c);
        // I: creative mode, the rod takes no wear
        if (i == 384) {
            c.p.abilities.creativeMode = true;
            c.lines.add("creative i:384 i:1");
        }
        if (i == 385) give(c, 0, 346, 1, 10);
        if (i == 387) use(c);
        if (i == 397) use(c);
    }
}
