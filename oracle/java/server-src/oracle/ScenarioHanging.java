package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.entity.Entity;
import net.minecraft.entity.decoration.DecorationEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "hanging" (D164): paintings and item frames. An enclosure around the player (a stone floor, four walls 4 blocks
 * away: the front wall full, the left one a strip one block high, the back one a single block and a column two high, the
 * right one full) in which paintings are placed by right-clicking the wall (the motive chosen over the ones that fit: a
 * big wall, a strip, a pillar, a column; a second painting on the same spot hangs over the first; on a torch one is refused after it
 * was constructed; the top of a block does nothing), item frames put on the right wall, filled (a stick, a dyed leather cap, a sword), turned,
 * emptied by hitting; paintings broken by hitting, and some left without their wall (the 101st tick finds out). A second
 * player (joined at 40) watches. Gives are recorded as {@code give}, blocks as {@code wfill}; at the end every hanging
 * entity's save data as {@code hnbt i:tick i:networkId x:nbt} (random UUIDs zeroed).
 */
final class ScenarioHanging extends Scenario {
    int px, py, pz;

    /** A right-click on the block at (x, y, z) from the side {@code face} with the stack of the selected slot in hand. */
    void useOn(Ctx c, int slot, int x, int y, int z, int face) throws Exception {
        ItemStack s = c.p.inventory.items[slot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, s == null ? -1 : s.id, s == null ? 0 : s.size, s == null ? 0 : s.getMetadata(), 0.5F, 0.5F, 0.5F));
    }

    /** The network id of the decoration entity hanging on the wall block (x, y, z), or -1. */
    int find(Ctx c, int x, int y, int z) {
        for (Object o : c.world.entities) {
            if (o instanceof DecorationEntity) {
                DecorationEntity d = (DecorationEntity) o;
                if (d.blockX == x && d.blockY == y && d.blockZ == z && !d.removed) return d.networkId;
            }
        }
        return -1;
    }

    void givecolor(Ctx c, int slot, int id, int color) {
        ItemStack s = new ItemStack(id, 1, 0);
        ((net.minecraft.item.ArmorItem) s.getItem()).setColor(s, color);
        c.p.inventory.items[slot] = s;
        c.lines.add("givecolor i:" + c.i + " i:" + slot + " i:" + id + " i:" + color);
    }

    /** Interacts with the hanging entity on a wall block (action 0 a right-click, 1 a hit). */
    void touch(Ctx c, int x, int y, int z, int action) throws Exception {
        int nid = find(c, x, y, z);
        if (nid < 0) throw new IllegalStateException("no hanging entity at " + x + " " + y + " " + z);
        interact(c, nid, action);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 5, py, pz - 5, px + 5, py + 8, pz + 5, 0, 0);
            PotionUtil.fill(c, px - 5, py - 1, pz - 5, px + 5, py - 1, pz + 5, 1, 0);
            // the front wall (z + 4) and the right wall (x + 4): full; the left wall (x - 4): a strip one block high; the
            // back wall (z - 4): a single block and a column two high
            PotionUtil.fill(c, px - 4, py, pz + 4, px + 4, py + 6, pz + 4, 1, 0);
            PotionUtil.fill(c, px + 4, py, pz - 4, px + 4, py + 6, pz + 4, 1, 0);
            PotionUtil.fill(c, px - 4, py + 1, pz - 4, px - 4, py + 1, pz + 4, 1, 0);
            PotionUtil.fill(c, px, py + 1, pz - 4, px, py + 1, pz - 4, 1, 0);
            PotionUtil.fill(c, px + 2, py + 1, pz - 4, px + 2, py + 2, pz - 4, 1, 0);
            // a torch standing against the front wall: its material is not solid, nothing hangs on it
            PotionUtil.fill(c, px + 1, py + 1, pz + 3, px + 1, py + 1, pz + 3, 50, 5);
            PotionUtil.give(c, 0, 321, 16, 0);
            PotionUtil.give(c, 1, 389, 16, 0);
            PotionUtil.give(c, 2, 280, 8, 0);
            givecolor(c, 3, 298, 0x3366CC);
            PotionUtil.give(c, 4, 276, 1, 0);
            PotionUtil.give(c, 5, 321, 4, 0);
        }
        // the paintings: the front wall (z + 4, face 2), a strip (face 5), a pillar and a column (face 3)
        if (i == 6) useOn(c, 0, px, py + 2, pz + 4, 2);
        if (i == 8) useOn(c, 0, px - 3, py + 1, pz + 4, 2);
        if (i == 10) useOn(c, 0, px + 3, py + 4, pz + 4, 2);
        // on the top and the bottom of a block: nothing
        if (i == 12) useOn(c, 0, px, py + 2, pz + 4, 1);
        if (i == 13) useOn(c, 0, px, py + 2, pz + 4, 0);
        // again on the first one's wall block: it hangs over the first one
        if (i == 14) useOn(c, 0, px, py + 2, pz + 4, 2);
        if (i == 16) useOn(c, 0, px - 4, py + 1, pz + 1, 5);
        if (i == 18) useOn(c, 0, px - 4, py + 1, pz - 3, 5);
        if (i == 20) useOn(c, 0, px, py + 1, pz - 4, 3);
        if (i == 22) useOn(c, 0, px + 2, py + 1, pz - 4, 3);
        // the pillar again: the boxes of the entities (the thin side's extent is negative) never meet, a second painting hangs
        // over the first
        if (i == 24) useOn(c, 0, px, py + 1, pz - 4, 3);
        // the torch: not solid, a painting is refused after it was constructed
        if (i == 25) useOn(c, 0, px + 1, py + 1, pz + 3, 2);
        // item frames on the right wall (x + 4, face 4)
        if (i == 26) selectSlot(c, 1);
        if (i == 28) useOn(c, 1, px + 4, py + 1, pz - 2, 4);
        if (i == 30) useOn(c, 1, px + 4, py + 1, pz, 4);
        if (i == 32) useOn(c, 1, px + 4, py + 2, pz + 2, 4);
        if (i == 34) useOn(c, 1, px + 4, py + 3, pz - 1, 4);
        // a frame on the frame's wall block again: it hangs over the first (the boxes never meet)
        if (i == 36) useOn(c, 1, px + 4, py + 1, pz, 4);
        // on the torch: refused
        if (i == 40) useOn(c, 1, px + 1, py + 1, pz + 3, 2);
        // a frame on the front wall next to a painting's place and on the wall behind a painting: the entities in the way
        if (i == 38) useOn(c, 1, px, py + 2, pz + 4, 2);
        // the items: a stick in the first frame, turned five times (a full turn and one more)
        if (i == 44) selectSlot(c, 2);
        if (i == 46) touch(c, px + 4, py + 1, pz - 2, 0);
        for (int k = 0; k < 5; k++) {
            if (i == 50 + 3 * k) touch(c, px + 4, py + 1, pz - 2, 0);
        }
        // a dyed cap in the second frame, a sword in the third; the empty hand does nothing to an empty frame
        if (i == 70) selectSlot(c, 3);
        if (i == 72) touch(c, px + 4, py + 1, pz, 0);
        if (i == 74) touch(c, px + 4, py + 1, pz, 0);
        if (i == 76) selectSlot(c, 4);
        if (i == 78) touch(c, px + 4, py + 2, pz + 2, 0);
        if (i == 80) selectSlot(c, 8);
        if (i == 82) touch(c, px + 4, py + 3, pz - 1, 0);
        if (i == 84) touch(c, px + 4, py + 2, pz + 2, 0);
        // hitting: the first frame (drops itself and the stick), the dyed cap's frame with the stick in hand
        if (i == 90) touch(c, px + 4, py + 1, pz - 2, 1);
        if (i == 94) touch(c, px + 4, py + 1, pz, 1);
        // a painting: the pillar's
        if (i == 98) touch(c, px, py + 1, pz - 4, 1);
        // the paintings and frames to be left without their wall (the front wall's, hung late)
        if (i == 100) selectSlot(c, 5);
        if (i == 102) useOn(c, 5, px + 4, py + 5, pz - 3, 4);
        if (i == 104) useOn(c, 5, px + 4, py + 5, pz + 2, 4);
        if (i == 106) selectSlot(c, 1);
        if (i == 108) useOn(c, 1, px + 4, py + 5, pz, 4);
        if (i == 110) selectSlot(c, 4);
        if (i == 112) touch(c, px + 4, py + 5, pz, 0);
        // the wall goes (flags 2): the entities find out on their 101st tick
        if (i == 120) {
            PotionUtil.fill(c, px + 4, py + 4, pz - 4, px + 4, py + 6, pz + 4, 0, 0);
        }
        // the first painting, hit
        if (i == 240) touch(c, px, py + 2, pz + 4, 1);
        if (i == 244) touch(c, px - 3, py + 1, pz + 4, 1);
        if (i == 248) touch(c, px - 4, py + 1, pz + 1, 1);
        if (i == 400) {
            // every hanging entity's save data
            for (Object o : c.world.entities) {
                if (o instanceof DecorationEntity) {
                    Entity e = (Entity) o;
                    net.minecraft.nbt.NbtCompound n = new net.minecraft.nbt.NbtCompound();
                    if (!e.removed && e.writeNbt(n)) {
                        EntityNbtProbe.zeroUuids(n);
                        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
                        c.lines.add("hnbt i:" + i + " i:" + e.networkId + " " + ServerProbe.hex(bo.toByteArray()));
                    }
                }
            }
        }
    }
}
