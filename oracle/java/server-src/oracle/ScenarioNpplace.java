package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "npplace" (P8-6c): a player right-clicks cake, repeater, comparator, flower pot, cauldron and brewing stand into the
 * cell it stands in (and next to it), a slab onto a slab and snow onto snow in its own cell. {@code PlaceableItem.useOn} passes
 * entity null to {@code World.canPlace}, so the player counts as an obstacle there ({@code BlockItem} passes the player and so
 * ignores it); {@code SlabItem} and the snow layer merge use {@code isUnobstructed(box)} (no entity ignored).
 *
 * <p>Slots 0-5 the six items, 6 slabs, 7 snow layers. Ticks: 2 the stage; 4..14 (step 2) the six items on the floor under the
 * feet (refused); 16..26 the six on the floor next to the player (placed); 28 a snow layer (meta 0) in the feet cell, 30..40 the
 * six on it (the same cell); 42 a bottom slab in the feet cell, 44 a slab on it (refused); 46 four snow layers in the feet cell,
 * 48 snow on it (refused); 50 a slab next to the player, 52 a slab on it (merged); 54 water in the feet cell, 56..66 the six items on the
 * floor under the feet. Recorded as {@code put i:tick ...}, {@code fill i:tick ...}.
 */
final class ScenarioNpplace extends Scenario {
    int px, py, pz;
    static final int[] ITEMS = {354, 356, 404, 390, 380, 379};

    boolean secondPlayer() {
        return false;
    }

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void click(Ctx c, int slot, int x, int y, int z, int face) throws Exception {
        selectSlot(c, slot);
        ItemStack held = c.p.inventory.items[slot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 0.5F, 0.5F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            for (int k = 0; k < 6; k++) c.p.inventory.items[k] = new ItemStack(ITEMS[k], 64, 0);
            c.p.inventory.items[6] = new ItemStack(44, 64, 0);
            c.p.inventory.items[7] = new ItemStack(78, 64, 0);
            fill(c, px - 6, py, pz - 6, px + 6, py + 3, pz + 6, 0);
            fill(c, px - 6, py - 1, pz - 6, px + 6, py - 1, pz + 6, 1);
        }
        int i = c.i;
        if (i >= 4 && i <= 14 && i % 2 == 0) click(c, (i - 4) / 2, px, py - 1, pz, 1);
        if (i >= 16 && i <= 26 && i % 2 == 0) click(c, (i - 16) / 2, px + 2, py - 1, pz - 3 + (i - 16) / 2, 1);
        if (i == 28) put(c, px, py, pz, 78, 0);
        if (i >= 30 && i <= 40 && i % 2 == 0) click(c, (i - 30) / 2, px, py, pz, 1);
        if (i == 42) put(c, px, py, pz, 44, 0);
        if (i == 44) click(c, 6, px, py, pz, 1);
        if (i == 46) put(c, px, py, pz, 78, 3);
        if (i == 48) click(c, 7, px, py, pz, 1);
        if (i == 50) put(c, px - 3, py, pz, 44, 0);
        if (i == 52) click(c, 6, px - 3, py, pz, 1);
        if (i == 54) put(c, px, py, pz, 9, 0);
        if (i >= 56 && i <= 66 && i % 2 == 0) click(c, (i - 56) / 2, px, py - 1, pz, 1);
    }
}
