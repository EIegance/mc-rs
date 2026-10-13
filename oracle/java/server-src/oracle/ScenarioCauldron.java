package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "cauldron" (D162): cauldron items placed (and a brewing stand item) on the floor; a water bucket emptied into a
 * cauldron (a full one refuses the second), a stack of glass bottles filled from it one level at a time (the player's menu
 * is sent in between), a full inventory (the water bottle is dropped as an item entity), a leather helmet washed clean of
 * its dye, an undyed leather boot, an iron helmet (both levels lost or not), glass bottles filled from water (the
 * block looked at: the ray trace with liquids) and a comparator reading the level into a lamp; then, from 300, rain over a
 * platform of cauldrons covering four chunks next to the player's (the random precipitation tick fills them one in twenty
 * times). Gives are recorded as {@code give}, dyed gives as {@code givecolor i:tick i:slot i:id i:color}, blocks as
 * {@code wfill} (flags 2, with the metadata), item entities as {@code itemat i:tick d:x d:y d:z i:id i:count i:meta}, the weather as {@code wweather i:tick i:raining i:rainTime}; a second player
 * (joined at 40) watches.
 */
final class ScenarioCauldron extends Scenario {
    int px, py, pz;

    /** A right-click on the block at (x, y, z) from above with the stack in hand. */
    void useOn(Ctx c, int x, int y, int z, int id, int count, int meta) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, 1, id, count, meta, 0.5F, 1.0F, 0.5F));
    }

    void hand(Ctx c, int action, int x, int y, int z) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(action, x, y, z, 1));
    }

    void givecolor(Ctx c, int slot, int id, int color) {
        ItemStack s = new ItemStack(id, 1, 0);
        ((net.minecraft.item.ArmorItem) s.getItem()).setColor(s, color);
        c.p.inventory.items[slot] = s;
        c.lines.add("givecolor i:" + c.i + " i:" + slot + " i:" + id + " i:" + color);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 1, py, pz + 1, px + 5, py + 4, pz + 6, 0, 0);
            PotionUtil.fill(c, px - 1, py - 1, pz + 1, px + 5, py - 1, pz + 6, 1, 0);
            // the comparator behind cauldron A reads its level (facing 2: its input is the block at z - 1), a lamp in front
            PotionUtil.fill(c, px + 1, py, pz + 4, px + 1, py, pz + 4, 149, 2);
            PotionUtil.fill(c, px + 1, py, pz + 5, px + 1, py, pz + 5, 123, 0);
            // the stack in the first slots
            PotionUtil.give(c, 0, 380, 2, 0);
            PotionUtil.give(c, 1, 379, 2, 0);
            PotionUtil.give(c, 2, 326, 1, 0);
            PotionUtil.give(c, 3, 326, 1, 0);
            PotionUtil.give(c, 4, 374, 3, 0);
            PotionUtil.give(c, 8, 374, 1, 0);
        }
        // place two cauldrons (A at px + 1, B at px + 2) and a brewing stand (px + 3), three blocks ahead
        if (i == 8) useOn(c, px + 1, py - 1, pz + 3, 380, 2, 0);
        if (i == 10) useOn(c, px + 2, py - 1, pz + 3, 380, 1, 0);
        if (i == 12) selectSlot(c, 1);
        if (i == 14) useOn(c, px + 3, py - 1, pz + 3, 379, 2, 0);
        if (i == 15) useOn(c, px + 4, py - 1, pz + 3, 379, 1, 0);
        // a water bucket into A (it becomes an empty bucket), the second bucket refused by the full cauldron, and into B
        if (i == 16) selectSlot(c, 2);
        if (i == 18) useOn(c, px + 1, py, pz + 3, 326, 1, 0);
        if (i == 22) selectSlot(c, 3);
        if (i == 24) useOn(c, px + 1, py, pz + 3, 326, 1, 0);
        if (i == 28) useOn(c, px + 2, py, pz + 3, 326, 1, 0);
        // the glass bottles (slot 4) filled from A: 3 levels, then none left in hand
        if (i == 30) selectSlot(c, 4);
        if (i == 32 || i == 36 || i == 40) useOn(c, px + 1, py, pz + 3, 374, 3 - (i - 32) / 4, 0);
        if (i == 44) useOn(c, px + 1, py, pz + 3, -1, 0, 0);
        // a full inventory: the bottle (slot 8) drains B, its potions drop as items (a stack of 2 first)
        if (i == 50) {
            for (int j = 0; j < 36; j++) {
                if (j != 8) {
                    PotionUtil.give(c, j, 1, 64, 0);
                }
            }
            PotionUtil.give(c, 8, 374, 2, 0);
            selectSlot(c, 8);
        }
        if (i == 54 || i == 58) useOn(c, px + 2, py, pz + 3, 374, 2, 0);
        // leather: A is filled again from the bucket in slot 3
        if (i == 62) {
            PotionUtil.give(c, 3, 326, 1, 0);
            givecolor(c, 5, 298, 0xA06540);
            PotionUtil.give(c, 6, 301, 1, 0);
            PotionUtil.give(c, 7, 306, 1, 0);
            selectSlot(c, 3);
        }
        if (i == 64) useOn(c, px + 1, py, pz + 3, 326, 1, 0);
        if (i == 68) selectSlot(c, 5);
        if (i == 70) useOn(c, px + 1, py, pz + 3, 298, 1, 0);
        if (i == 74) selectSlot(c, 6);
        if (i == 76) useOn(c, px + 1, py, pz + 3, 301, 1, 0);
        if (i == 80) selectSlot(c, 7);
        if (i == 82) useOn(c, px + 1, py, pz + 3, 306, 1, 0);
        // glass bottles filled from water: a source block in the pit B's neighbour (the player looks down at it)
        if (i == 100) {
            PotionUtil.fill(c, px + 4, py - 1, pz + 1, px + 4, py - 1, pz + 1, 9, 0);
            PotionUtil.give(c, 0, 374, 3, 0);
            selectSlot(c, 0);
        }
        if (i == 102) ScenarioBow.look(c, -75.0F, 30.0F);
        if (i == 104 || i == 108) PotionUtil.use(c, 374, 3 - (i - 104) / 4, 0);
        if (i == 112) ScenarioBow.look(c, 0.0F, 0.0F);
        if (i == 114) PotionUtil.use(c, 374, 1, 0);
        // two stones fall onto the brewing stand: onto its rod and onto its base (the collision boxes)
        if (i == 90) {
            double[][] at = {{px + 3.5, py + 3.0, pz + 3.5}, {px + 3.15, py + 3.0, pz + 3.15}};
            for (double[] a : at) {
                c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, a[0], a[1], a[2], new ItemStack(1, 1, 0)));
                c.lines.add("itemat i:" + c.i + " d:" + D157.d(a[0]) + " d:" + D157.d(a[1]) + " d:" + D157.d(a[2]) + " i:1 i:1 i:0");
            }
        }
        // mining: cauldron B and the second stand with an iron pickaxe (they drop their items), the first stand by hand
        // (iron needs a tool: nothing drops)
        if (i == 112) PotionUtil.give(c, 8, 257, 1, 0);
        if (i == 116) selectSlot(c, 8);
        if (i == 118) hand(c, 0, px + 2, py, pz + 3);
        if (i == 130) hand(c, 2, px + 2, py, pz + 3);
        if (i == 134) hand(c, 0, px + 4, py, pz + 3);
        if (i == 140) hand(c, 2, px + 4, py, pz + 3);
        if (i == 144) selectSlot(c, 7);
        if (i == 146) hand(c, 0, px + 3, py, pz + 3);
        if (i == 190) hand(c, 2, px + 3, py, pz + 3);
        // the platform of cauldrons over the four chunks east of the player's, then rain
        if (i == 200) {
            int cx = (px >> 4) + 1, cz = pz >> 4;
            PotionUtil.fill(c, cx * 16, py, cz * 16, cx * 16 + 31, py + 10, cz * 16 + 31, 0, 0);
            PotionUtil.fill(c, cx * 16, py - 1, cz * 16, cx * 16 + 31, py - 1, cz * 16 + 31, 1, 0);
            PotionUtil.fill(c, cx * 16, py, cz * 16, cx * 16 + 31, py, cz * 16 + 31, 118, 0);
        }
        if (i == 300) {
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:300 i:1 i:100000");
        }
    }
}
