package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "mining" (D134 part I): a survival player mines the blocks whose classes override a mining hook, with the
 * shears (leaves, tall grass, tripwire, vine), the bare hand (leaves, tall grass, dead bush, tripwire, TNT, snow, ice,
 * note block, doors, trapdoor, repeaters, comparators, a stone button), an iron pickaxe (stone stairs, iron door, redstone
 * ore) and an iron shovel (three-layer snow); the second TNT is primed at the end by its own mining. A
 * second player watches from 40.
 *
 * <p>The stage is seven blocks wide and four deep, south of the player (within the 6-block reach of the server's
 * hand-action check), with a stone wall at its back. Every block set is recorded as {@code put i:x i:y i:z i:id i:meta}
 * (and {@code fill}), so the Rust test sets the same blocks at i == 2. The inventory (slot 0 shears, 1 an iron pickaxe,
 * 2 an iron shovel, 5 empty) is set by the test at the same tick. The hand actions are queued at their ticks (start 0,
 * abort 1, finish 2); the hotbar selections too.
 *
 * <p>The north row (z - 1, in front of the player) holds six doors with their upper halves: facing 1, 2 and 3 closed,
 * facing 0 open, facing 0 closed with the hinge on the other side (the upper half's bit 0), and facing 1 open with that
 * hinge. Above each door four dirt blocks (y + 2 .. y + 5): the bare hand mines them bottom first (20 ticks each), so
 * four items fall onto the door's collision box; then the upper half of the first door (100 ticks: no drop, the lower
 * half goes with it).
 */
final class ScenarioMining extends Scenario {
    int px, py, pz;
    /** {tick, action, x, y, z}: action -1 selects the hotbar slot x. */
    final java.util.List<int[]> plan = new java.util.ArrayList<int[]>();

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void at(int tick, int action, int x, int y, int z) {
        plan.add(new int[]{tick, action, x, y, z});
    }

    /** A start at {@code start} and, when {@code finish} > 0, a finish at {@code finish} (an instant block: 0). */
    void mine(int start, int finish, int x, int y, int z) {
        at(start, 0, x, y, z);
        if (finish > 0) at(finish, 2, x, y, z);
    }

    void select(int tick, int slot) {
        plan.add(new int[]{tick, -1, slot, 0, 0});
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            c.p.inventory.items[0] = new ItemStack(359, 1, 0);
            c.p.inventory.items[1] = new ItemStack(257, 1, 0);
            c.p.inventory.items[2] = new ItemStack(256, 1, 0);
            // a cleared stage: air, a stone floor under it, a stone wall at its back (south)
            fill(c, px - 3, py, pz + 1, px + 3, py + 3, pz + 4, 0);
            fill(c, px - 3, py - 1, pz + 1, px + 3, py - 1, pz + 4, 1);
            fill(c, px - 3, py, pz + 5, px + 3, py + 3, pz + 5, 1);
            // the floors the plants and the dead bush need, the air under the ice that has no floor
            put(c, px - 2, py - 1, pz + 1, 2, 0);
            put(c, px + 1, py - 1, pz + 1, 2, 0);
            put(c, px + 2, py - 1, pz + 1, 12, 0);
            put(c, px, py - 1, pz + 4, 0, 0);
            // row A
            put(c, px - 3, py, pz + 1, 18, 0);
            put(c, px - 2, py, pz + 1, 31, 1);
            put(c, px - 1, py, pz + 1, 132, 0);
            put(c, px, py, pz + 1, 18, 1);
            put(c, px + 1, py, pz + 1, 31, 2);
            put(c, px + 2, py, pz + 1, 32, 0);
            put(c, px + 3, py, pz + 1, 132, 0);
            // row B
            put(c, px - 3, py, pz + 2, 46, 0);
            put(c, px - 2, py, pz + 2, 46, 1);
            put(c, px - 1, py, pz + 2, 78, 0);
            put(c, px, py, pz + 2, 78, 2);
            put(c, px + 1, py, pz + 2, 79, 0);
            put(c, px + 2, py, pz + 2, 25, 0);
            put(c, px + 3, py, pz + 2, 93, 1);
            // row C: two stairs, a trapdoor, an iron door and a wooden door (both two halves), two redstone ores
            put(c, px - 3, py, pz + 3, 67, 0);
            put(c, px - 2, py, pz + 3, 53, 0);
            put(c, px, py, pz + 3, 71, 0);
            put(c, px, py + 1, pz + 3, 71, 8);
            put(c, px + 1, py, pz + 3, 64, 0);
            put(c, px + 1, py + 1, pz + 3, 64, 8);
            put(c, px + 2, py, pz + 3, 73, 0);
            put(c, px + 3, py, pz + 3, 74, 0);
            // row D: two comparators and a repeater (powered variants 150 and 94), an ice, a piston head, a vine
            put(c, px - 3, py, pz + 4, 149, 1);
            put(c, px - 2, py, pz + 4, 150, 1);
            put(c, px - 1, py, pz + 4, 94, 1);
            put(c, px, py, pz + 4, 79, 0);
            put(c, px + 2, py, pz + 4, 106, 1);
            // a stone button on the wall at the back (metadata 3: attached to the south)
            put(c, px + 3, py, pz + 4, 77, 3);
            // the trapdoor last: the diodes' updates above would drop it at placement
            put(c, px - 1, py, pz + 3, 96, 0);
            // the north row: the doors (lower half at y, upper half at y + 1), and a dirt block over each door
            fill(c, px - 3, py, pz - 1, px + 3, py + 5, pz - 1, 0);
            fill(c, px - 3, py - 1, pz - 1, px + 3, py - 1, pz - 1, 1);
            door(c, px - 3, pz - 1, 1, false, false);
            door(c, px - 2, pz - 1, 2, false, false);
            door(c, px - 1, pz - 1, 3, false, false);
            door(c, px, pz - 1, 0, true, false);
            door(c, px + 1, pz - 1, 0, false, true);
            door(c, px + 2, pz - 1, 1, true, true);
            for (int x = px - 3; x <= px + 2; x++) for (int y = py + 2; y <= py + 5; y++) put(c, x, y, pz - 1, 3, 0);
        }
        if (c.i < 2) return;
        if (c.i == 2) buildPlan(c);
        for (int[] e : plan) {
            if (e[0] != c.i) continue;
            if (e[1] < 0) selectSlot(c, e[2]);
            else PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(e[1], e[2], e[3], e[4], 1));
        }
    }

    /** A wooden door at (x, py, z): the lower half (facing; bit 4 open), the upper half (8, and bit 0 for the hinge on the other side). */
    void door(Ctx c, int x, int z, int facing, boolean open, boolean hinge) {
        put(c, x, py, z, 64, facing | (open ? 4 : 0));
        put(c, x, py + 1, z, 64, 8 | (hinge ? 1 : 0));
    }

    /** The mining schedule: the sequence never overlaps (one target at a time). */
    void buildPlan(Ctx c) {
        int ax = px, ay = py, az = pz + 1, bz = pz + 2, cz = pz + 3, dz = pz + 4;
        // shears: leaves, tall grass, tripwire (instant), a vine (speed 1 / 0.2 / 30)
        select(10, 0);
        mine(12, 0, ax - 3, ay, az);
        mine(14, 0, ax - 2, ay, az);
        mine(16, 0, ax - 1, ay, az);
        mine(18, 22, ax + 2, ay, dz);
        // the bare hand: leaves (speed 1 / 0.2 / 30, four ticks), tall grass, dead bush, tripwire, TNT
        select(24, 5);
        mine(26, 30, ax, ay, az);
        mine(32, 0, ax + 1, ay, az);
        mine(34, 0, ax + 2, ay, az);
        mine(36, 0, ax + 3, ay, az);
        mine(38, 0, ax - 3, ay, bz);
        // the iron pickaxe: stone stairs, then the bare hand on oak stairs (42 ticks), iron door lower half
        select(40, 1);
        mine(42, 49, ax - 3, ay, cz);
        select(51, 5);
        mine(53, 95, ax - 2, ay, cz);
        select(97, 1);
        mine(99, 117, ax, ay, cz);
        mine(119, 130, ax + 2, ay, cz);
        mine(132, 143, ax + 3, ay, cz);
        // the bare hand: wooden door lower half (63 ticks), trapdoor (63 ticks)
        select(145, 5);
        mine(147, 210, ax + 1, ay, cz);
        mine(212, 275, ax - 1, ay, cz);
        // the iron shovel: three layers of snow (instant); then the bare hand: one layer (no tool: no drop), ice on stone
        select(277, 2);
        mine(279, 0, ax, ay, bz);
        select(281, 5);
        mine(283, 290, ax - 1, ay, bz);
        mine(292, 305, ax + 1, ay, bz);
        // the note block: a start (the note plays), an abort, a start again, the finish
        at(307, 0, ax + 2, ay, bz);
        at(309, 1, ax + 2, ay, bz);
        mine(311, 328, ax + 2, ay, bz);
        // the repeater and the comparators (instant), the powered repeater
        mine(330, 0, ax + 3, ay, bz);
        mine(332, 0, ax - 3, ay, dz);
        mine(334, 0, ax - 2, ay, dz);
        mine(336, 0, ax - 1, ay, dz);
        // the ice with air below (no water), the second TNT (primed)
        mine(338, 349, ax, ay, dz);
        // the stone button (bare hand: 0.5 hardness, 11 ticks)
        mine(352, 363, ax + 3, ay, dz);
        // the north row: the dirt blocks over each door (y + 2 .. y + 5), mined bottom first by the bare hand (20 ticks
        // each): every item falls onto its door (the door's box is 3/16 thick on one side: the items land on it or not)
        select(374, 5);
        int t = 376;
        for (int k = 0; k < 6; k++) {
            for (int y = py + 2; y <= py + 5; y++) {
                mine(t, t + 20, px - 3 + k, y, pz - 1);
                t += 22;
            }
        }
        // the upper half of the first door (100 ticks by hand: no drop, the lower half goes with it)
        mine(t, t + 100, px - 3, py + 1, pz - 1);
        // the second TNT last: primed here, it explodes 80 ticks later (its blast reaches the doors' ray traces; the
        // floor under the feet goes, and the flying check would kick the probe 80 ticks after the blast, past the end)
        mine(t + 104, 0, ax - 2, ay, bz);
    }
}
