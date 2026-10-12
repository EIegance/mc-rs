package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "blocks2": right-clicks on four note blocks (over stone, planks, glass, and one with a block above), a
 * repeater (all four delays, wired from a lever on a stone block to a lamp), two comparators (reading a cauldron; the
 * second with a redstone block at its side), a cake (eaten while hungry, then not, then to the end), three flower pots
 * (a sapling twice, an empty hand, a stone), a jukebox (insert, eject, insert, eject) and a dragon egg (twice: the
 * second click finds air); a second player watches from 40.
 *
 * <p>Every block set is recorded as {@code put i:x i:y i:z i:id i:meta} (and {@code fill}), in order, so the Rust test
 * sets the same blocks at i == 2. The inventory (slot 0 two spruce saplings, 1 a record, 3 another record, 4 three
 * stone) and the food level (12 at 2, 0 at 130) are set by the test at the same ticks.
 */
final class ScenarioBlocks2 extends Scenario {
    int px, py, pz;

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    /** A right-click on a block face with whatever is in the selected slot. */
    void click(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 0.5F, 0.0F));
    }

    void setFood(Ctx c, int level) throws Exception {
        java.lang.reflect.Field fl = Names.field(net.minecraft.entity.living.player.HungerManager.class, "foodLevel");
        fl.setAccessible(true);
        java.lang.reflect.Field hm = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
        hm.setAccessible(true);
        fl.setInt(hm.get(c.p), level);
        c.lines.add("food i:" + c.i + " i:" + level);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            c.p.inventory.items[0] = new ItemStack(6, 2, 1);
            c.p.inventory.items[1] = new ItemStack(2256, 1, 0);
            c.p.inventory.items[3] = new ItemStack(2257, 1, 0);
            c.p.inventory.items[4] = new ItemStack(1, 3, 0);
            setFood(c, 12);
            // a cleared stage with a stone floor and a stone wall behind (south of) the rows of things
            fill(c, px - 4, py, pz + 1, px + 4, py + 4, pz + 5, 0);
            fill(c, px - 4, py - 1, pz + 1, px + 4, py - 1, pz + 5, 1);
            fill(c, px - 4, py, pz + 5, px + 4, py + 2, pz + 5, 1);
            // row z + 2: four note blocks (the floor under the second is planks, under the third glass; the fourth
            // has stone above), a cake, three flower pots (the third is on row z + 3), a jukebox, a dragon egg
            put(c, px - 3, py - 1, pz + 2, 5, 0);
            put(c, px - 2, py - 1, pz + 2, 20, 0);
            put(c, px - 1, py + 1, pz + 2, 1, 0);
            put(c, px - 4, py, pz + 2, 25, 0);
            put(c, px - 3, py, pz + 2, 25, 0);
            put(c, px - 2, py, pz + 2, 25, 0);
            put(c, px - 1, py, pz + 2, 25, 0);
            put(c, px, py, pz + 2, 92, 0);
            put(c, px + 1, py, pz + 2, 140, 0);
            put(c, px + 2, py, pz + 2, 140, 0);
            put(c, px + 3, py, pz + 2, 84, 0);
            put(c, px + 4, py, pz + 2, 122, 0);
            // row z + 3: stone with a lever on it, a repeater (facing east), a lamp; a cauldron, a comparator
            // (facing east), a lamp; a flower pot; a redstone block
            put(c, px - 4, py, pz + 3, 1, 0);
            put(c, px - 4, py + 1, pz + 3, 69, 5);
            put(c, px - 3, py, pz + 3, 93, 1);
            put(c, px - 2, py, pz + 3, 123, 0);
            put(c, px - 1, py, pz + 3, 118, 3);
            put(c, px, py, pz + 3, 149, 1);
            put(c, px + 1, py, pz + 3, 123, 0);
            put(c, px + 2, py, pz + 3, 140, 0);
            put(c, px + 3, py, pz + 3, 152, 0);
            // row z + 4: a cauldron, a comparator (the redstone block is at its side), a lamp
            put(c, px + 2, py, pz + 4, 118, 3);
            put(c, px + 3, py, pz + 4, 149, 1);
            put(c, px + 4, py, pz + 4, 123, 0);
        }
        if (c.i < 2) return;
        int i = c.i;
        // note block A: 26 clicks (the note wraps after 25)
        if (i >= 6 && i <= 56 && i % 2 == 0) click(c, px - 4, py, pz + 2, 2);
        // B (planks below), C (glass below), D (stone above: no sound)
        if (i == 10 || i == 14 || i == 18) click(c, px - 3, py, pz + 2, 2);
        if (i == 12 || i == 16) click(c, px - 2, py, pz + 2, 2);
        if (i == 20 || i == 22) click(c, px - 1, py, pz + 2, 2);
        // the pots: a sapling (one of two left), the second sapling (the slot empties), an empty hand on a full pot
        if (i == 8) click(c, px + 1, py, pz + 2, 2);
        if (i == 15) click(c, px + 2, py, pz + 2, 2);
        if (i == 18) click(c, px + 2, py, pz + 2, 2);
        // stone in hand on the pot on row z + 3: placed above it, then refused
        if (i == 24) selectSlot(c, 4);
        if (i == 26 || i == 28) click(c, px + 2, py, pz + 3, 1);
        // the jukebox: a record in, the empty hand ejects it, nothing to eject, the second record in, ejected
        if (i == 30) selectSlot(c, 1);
        if (i == 32) click(c, px + 3, py, pz + 2, 2);
        if (i == 34) selectSlot(c, 2);
        if (i == 36 || i == 38) click(c, px + 3, py, pz + 2, 2);
        if (i == 42) selectSlot(c, 3);
        if (i == 44) click(c, px + 3, py, pz + 2, 2);
        if (i == 46) selectSlot(c, 2);
        if (i == 48) click(c, px + 3, py, pz + 2, 2);
        // the repeater, each delay setting driven by the lever on the stone block behind it
        if (i == 60 || i == 70 || i == 74 || i == 84 || i == 88 || i == 98 || i == 102 || i == 112) click(c, px - 4, py + 1, pz + 3, 1);
        if (i == 72 || i == 86 || i == 100 || i == 114) click(c, px - 3, py, pz + 3, 1);
        // the cake: four bites while hungry (food 12 to 20), a click when full, then hungry again: the last bites
        if (i >= 120 && i <= 128 && i % 2 == 0) click(c, px, py, pz + 2, 2);
        if (i == 130) setFood(c, 0);
        if (i == 132 || i == 134 || i == 136) click(c, px, py, pz + 2, 2);
        // the comparators: into the other mode and back (the second one has the redstone block at its side)
        if (i == 140 || i == 144) click(c, px, py, pz + 3, 1);
        if (i == 148 || i == 152 || i == 156) click(c, px + 3, py, pz + 4, 1);
        // the dragon egg: teleports; the second click finds air
        if (i == 160 || i == 190) click(c, px + 4, py, pz + 2, 2);
    }
}
