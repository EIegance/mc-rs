package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;

/**
 * Variant "attrmod4" (T10d): equipment modifiers on {@code generic.followRange} (the navigation's search range and the target goals'
 * range read the attribute's value as it is now), and the two save cycles T10c ported without a golden (the per-tick {@code writeNbt}
 * of the probe's hash, a chunk unload's save). The operator (console {@code op probe}) teleports 500 blocks east, where the probe builds
 * a roofed corridor in the air (a stone floor at y 169, walls, a roof; a 3-wide gap in the floor at x + 9 .. 11, 60 blocks long), at tick 10.
 *
 * <p>Six zombies stand 44 blocks east of the player beyond the gap (out of the base range of 40; they cannot reach him: a path to
 * the nearest node before the gap), each wearing a stack whose followRange modifiers put the range 0.03 above (they target him
 * and walk to the gap), 0.03 below (the goal's search, a box grown by the range, still finds him, and its check of the distance
 * drops him again at once: the target flaps) or 1 below (never found) its distance to the player (operation 0 on a helmet,
 * operation 1 held, operation 2 on boots, a mix of all three; one with no stack: the base 40, never found). At 100 and 140 the fifth zombie's helmet is replaced (range 0.03 below,
 * then above: the target is dropped, then taken again). Twelve pigs near the player wander in the corridor (while their age is under 100 ticks) with search ranges
 * of 1.6 (operation 2, -0.9), 40, 4 (operation 1), 1 (operation 0, then 17 from tick 150), 2, 1.6, 3.2, 4 and the base 16.
 *
 * <p>{@code save-all} at 200 (the chunks' save: the equipment's modifiers come off and go on again, the speed / health ones are
 * resent). From 250 to 339 the probe hashes every entity's NBT each tick ({@code enbt}: the writing cycles the modifiers every tick, and
 * zeroes the UUIDs in the live stacks' tags). At 360 the operator teleports back to the spawn: the zombies (far from every player)
 * despawn, the pigs' chunks unload with them; at 470 he returns and the chunks are read again (the pigs with their stacks).
 * {@code enbtoff i:tick} marks the ticks without the hash.
 */
final class ScenarioAttrmod4 extends CmdBase {
    static final int TICKS = 560;
    int spx, spz;
    double sx, sy, sz;
    int X, Z;
    boolean enbtOn;
    int[] zombie = new int[6];
    int[] pig = new int[12];
    double[] dist = new double[6];

    static final long[] UX = ScenarioAttrmod2.C12[0];
    static final long[] UY = ScenarioAttrmod2.C12[1];

    static NbtCompound m(String attr, String name, double amount, int op, long[] id) {
        return ScenarioAttrmod2.mod(attr, name, amount, op, id[0], id[1]);
    }

    static NbtCompound follow(String name, double amount, int op, long id) {
        return ScenarioAttrmod2.mod("generic.followRange", name, amount, op, 0x6C6C0200L + id, 0x7D7D0200L + id);
    }

    @Override
    boolean enbt() {
        return enbtOn;
    }

    void putLate(Ctx c, int x, int y, int z, int id) {
        c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:0 i:2");
    }

    /** {@code a2eq i:tick i:networkId i:slot <NBT hex>}: the stack set in an equipment slot of a mob. */
    void equip(Ctx c, int nid, int slot, ItemStack s) throws Exception {
        net.minecraft.entity.living.mob.MobEntity mob = (net.minecraft.entity.living.mob.MobEntity) entity(c, nid);
        mob.setEquipment(slot, s);
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        c.lines.add("a2eq i:" + c.i + " i:" + mob.networkId + " i:" + slot + " " + ServerProbe.hex(ScenarioAttrmod2.bytes(t)));
    }

    /** A zombie's stack for the range {@code want} (the base is 40): the shape (0: helmet op 0, 1: held op 1, 2: boots op 2, 3: a mix). */
    void zombieEquip(Ctx c, int k, int shape, double want, long idBase) throws Exception {
        switch (shape) {
            case 0:
                equip(c, zombie[k], 4, ScenarioAttrmod2.tagged(298, 0, follow("range", want - 40.0, 0, idBase)));
                break;
            case 1:
                equip(c, zombie[k], 0, ScenarioAttrmod2.tagged(267, 0, follow("range", (want - 40.0) / 40.0, 1, idBase)));
                break;
            case 2:
                equip(c, zombie[k], 1, ScenarioAttrmod2.tagged(301, 0, follow("range", want / 40.0 - 1.0, 2, idBase)));
                break;
            default: {
                // (40 - 6) = 34, times (1 + a1) from operation 1, times (1 + a2): the range is want
                double a0 = -6.0, a1 = -0.1;
                double a2 = want / ((40.0 + a0) + (40.0 + a0) * a1) - 1.0;
                equip(c, zombie[k], 4, ScenarioAttrmod2.tagged(298, 0, follow("a0", a0, 0, idBase), follow("a1", a1, 1, idBase + 1)));
                equip(c, zombie[k], 1, ScenarioAttrmod2.tagged(301, 0, follow("a2", a2, 2, idBase + 2)));
            }
        }
    }

    /** The distance (as {@code getDistanceSqToEntity} takes it) of a mob to the player now. */
    static double distNow(Ctx c, int nid) {
        net.minecraft.entity.Entity z = entity(c, nid);
        double dx = z.x - c.p.x, dy = z.y - c.p.y, dz = z.z - c.p.z;
        return Math.sqrt(dx * dx + dy * dy + dz * dz);
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 250) enbtOn = true;
        if (i == 340) enbtOn = false;
        if (!enbtOn) c.lines.add("enbtoff i:" + i);
        if (i == 2) {
            spx = net.minecraft.util.math.MathHelper.floor(c.p.x);
            spz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            sx = c.p.x;
            sy = c.p.y;
            sz = c.p.z;
            X = spx + 500;
            Z = spz;
        }
        console(c, 3, "op probe");
        // (an argument without a decimal point is centred: +0.5; "170.0" puts the feet on the floor, the eyes in the corridor)
        chat(c, 8, "/tp probe " + (X + 0.5) + " 170.0 " + (Z + 0.5));
        // the client confirms each teleport with its position (the server ignores clicks until the player has moved)
        if (i == 11 || i == 362 || i == 472) {
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        }
        if (i == 10) {
            for (int x = X - 9; x <= X + 50; x++) {
                boolean gap = x >= X + 9 && x <= X + 11;
                for (int z = Z - 6; z <= Z + 6; z++) {
                    if (!gap) putLate(c, x, 169, z, 1);
                    putLate(c, x, 173, z, 1);
                    boolean wall = z == Z - 6 || z == Z + 6 || x == X - 9 || x == X + 50;
                    if (wall) for (int y = 170; y <= 172; y++) putLate(c, x, y, z, 1);
                }
            }
        }
        if (i == 12) {
            for (int k = 0; k < 6; k++) {
                double zx = X + 44.5, zz = Z + (2 * k - 5) + 0.5;
                zombie[k] = D157.place(c, 54, zx, 170.0, zz, 90.0F).networkId;
                double dx = zx - c.p.x, dy = 170.0 - c.p.y, dz = zz - c.p.z;
                dist[k] = Math.sqrt(dx * dx + dy * dy + dz * dz);
            }
            for (int k = 0; k < 12; k++) pig[k] = D157.place(c, 90, X - 4.5 + 2 * (k % 2), 170.0, Z - 4.5 + 2 * (k / 2), 90.0F).networkId;
        }
        if (i == 13) {
            zombieEquip(c, 0, 0, dist[0] + 0.03, 0x10);
            zombieEquip(c, 1, 0, dist[1] - 0.03, 0x20);
            zombieEquip(c, 2, 1, dist[2] - 1.0, 0x30);
            zombieEquip(c, 3, 2, dist[3] - 0.03, 0x40);
            zombieEquip(c, 4, 3, dist[4] + 0.03, 0x50);
            // pig 0: boots (movementSpeed Y, range x 0.1) and a held X; pig 1: held (range + 24, speed X), boots (speed Y);
            // pig 2: helmet (maxHealth Y, range x 0.25 by operation 1), held (maxHealth X); pig 3: held (range - 15)
            equip(c, pig[0], 1, ScenarioAttrmod2.tagged(301, 0, m("generic.movementSpeed", "boots Y", 0.01, 0, UY), follow("pig0", -0.9, 2, 0x60)));
            equip(c, pig[0], 0, ScenarioAttrmod2.tagged(267, 0, m("generic.movementSpeed", "held X", 0.02, 0, UX)));
            equip(c, pig[1], 0, ScenarioAttrmod2.tagged(267, 0, follow("pig1", 24.0, 0, 0x61), m("generic.movementSpeed", "held X", 0.05, 0, UX)));
            equip(c, pig[1], 1, ScenarioAttrmod2.tagged(301, 0, m("generic.movementSpeed", "boots Y", 0.01, 0, UY)));
            equip(c, pig[2], 4, ScenarioAttrmod2.tagged(298, 0, m("generic.maxHealth", "helmet Y", 2.0, 0, UY), follow("pig2", -0.75, 1, 0x62)));
            equip(c, pig[2], 0, ScenarioAttrmod2.tagged(267, 0, m("generic.maxHealth", "held X", 1.0, 0, UX)));
            equip(c, pig[3], 0, ScenarioAttrmod2.tagged(267, 0, follow("pig3", -15.0, 0, 0x63)));
            // pigs 4 .. 10: only followRange (2, 2, 1.6, 1.6, 3.2, 3.2, and 4 by a mix); pig 11 has no stack
            equip(c, pig[4], 0, ScenarioAttrmod2.tagged(267, 0, follow("pig4", -14.0, 0, 0x64)));
            equip(c, pig[5], 0, ScenarioAttrmod2.tagged(267, 0, follow("pig5", -14.0, 0, 0x65)));
            equip(c, pig[6], 4, ScenarioAttrmod2.tagged(298, 0, follow("pig6", -0.9, 2, 0x66)));
            equip(c, pig[7], 4, ScenarioAttrmod2.tagged(298, 0, follow("pig7", -0.9, 2, 0x67)));
            equip(c, pig[8], 1, ScenarioAttrmod2.tagged(301, 0, follow("pig8", -0.8, 1, 0x68)));
            equip(c, pig[9], 1, ScenarioAttrmod2.tagged(301, 0, follow("pig9", -0.8, 1, 0x69)));
            equip(c, pig[10], 0, ScenarioAttrmod2.tagged(267, 0, follow("pig10a", -8.0, 0, 0x6A)));
            equip(c, pig[10], 4, ScenarioAttrmod2.tagged(298, 0, follow("pig10b", -0.5, 1, 0x6B)));
        }
        // the fifth zombie's range, 1 below and then 0.03 above its distance to the player at that moment
        if (i == 100) zombieEquip(c, 4, 3, distNow(c, zombie[4]) - 1.0, 0x70);
        if (i == 140) zombieEquip(c, 4, 3, distNow(c, zombie[4]) + 0.03, 0x80);
        if (i == 150) equip(c, pig[3], 0, ScenarioAttrmod2.tagged(267, 0, follow("pig3b", 1.0, 0, 0x64)));
        console(c, 200, "save-all");
        // the stage's chunks unload; the pigs (and the zombies, if they lived) are saved with them
        chat(c, 360, "/tp probe " + sx + " " + sy + " " + sz);
        chat(c, 470, "/tp probe " + (X + 0.5) + " 170.0 " + (Z + 0.5));
    }
}
