package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "flowerpot" (D164): flower pots. Twelve pots (the item) placed on the floor in a row, filled one by one with the
 * plants a pot takes (a poppy, a dandelion, the four saplings, both mushrooms, a cactus, a dead bush, a fern), a pot refused
 * its plant by the grass (metadata 1), a full pot refused another plant, seeds and a stick refused, the empty hand;
 * then pots mined by hand (the pot and its plant drop) and the floor taken from under one (the pot drops). A second
 * player (joined at 40) watches. Gives are recorded as {@code give}, blocks as {@code wfill}.
 */
final class ScenarioFlowerpot extends Scenario {
    /** The plants: item id, damage. */
    static final int[][] PLANTS = {{38, 0}, {37, 0}, {6, 0}, {6, 1}, {6, 2}, {6, 3}, {40, 0}, {39, 0}, {81, 0}, {32, 0}, {31, 2}, {31, 1}};
    int px, py, pz;

    void useOn(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack s = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, s == null ? -1 : s.id, s == null ? 0 : s.size, s == null ? 0 : s.getMetadata(), 0.5F, 1.0F, 0.5F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 1, py, pz + 1, px + 13, py + 3, pz + 4, 0, 0);
            PotionUtil.fill(c, px - 1, py - 1, pz + 1, px + 13, py - 1, pz + 4, 1, 0);
            PotionUtil.give(c, 0, 390, 14, 0);
        }
        // the pots, one every two ticks along the floor
        if (i >= 6 && i < 6 + 24 && i % 2 == 0) useOn(c, px + (i - 6) / 2, py - 1, pz + 2, 1);
        // the plants: the hotbar slot 1 gets each in turn and is used on its pot
        if (i >= 40 && i < 40 + 12 * 4 && (i - 40) % 4 == 0) {
            int k = (i - 40) / 4;
            PotionUtil.give(c, 1, PLANTS[k][0], 2, PLANTS[k][1]);
        }
        if (i >= 42 && i < 42 + 12 * 4 && (i - 42) % 4 == 0) {
            int k = (i - 42) / 4;
            selectSlot(c, 1);
            useOn(c, px + k, py, pz + 2, 1);
        }
        if (i >= 43 && i < 43 + 12 * 4 && (i - 43) % 4 == 0) selectSlot(c, 0);
        // a full pot refuses another plant; seeds, a stick and the empty hand are refused by an empty pot
        if (i == 100) PotionUtil.give(c, 2, 37, 3, 0);
        if (i == 102) selectSlot(c, 2);
        if (i == 104) useOn(c, px, py, pz + 2, 1);
        if (i == 106) PotionUtil.give(c, 2, 295, 3, 0);
        if (i == 108) useOn(c, px + 11, py, pz + 2, 1);
        if (i == 110) PotionUtil.give(c, 2, 280, 3, 0);
        if (i == 112) useOn(c, px + 11, py, pz + 2, 1);
        if (i == 114) selectSlot(c, 8);
        if (i == 116) useOn(c, px + 11, py, pz + 2, 1);
        if (i == 118) useOn(c, px + 4, py, pz + 2, 1);
        // two pots mined by hand
        if (i == 124 || i == 130) {
            int x = i == 124 ? px : px + 2;
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, x, py, pz + 2, 1));
        }
        if (i == 126 || i == 132) {
            int x = i == 126 ? px : px + 2;
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(2, x, py, pz + 2, 1));
        }
        // the floor under a pot (neighbours told): the pot drops with its plant
        if (i == 140) {
            c.world.setBlockWithMetadata(px + 5, py - 1, pz + 2, 0, 0, 3);
            c.lines.add("wfill i:" + i + " i:" + (px + 5) + " i:" + (py - 1) + " i:" + (pz + 2) + " i:" + (px + 5) + " i:" + (py - 1) + " i:" + (pz + 2) + " i:0 i:0 i:3");
        }
        if (i == 146) {
            c.world.setBlockWithMetadata(px + 6, py - 1, pz + 2, 0, 0, 3);
            c.lines.add("wfill i:" + i + " i:" + (px + 6) + " i:" + (py - 1) + " i:" + (pz + 2) + " i:" + (px + 6) + " i:" + (py - 1) + " i:" + (pz + 2) + " i:0 i:0 i:3");
        }
    }
}
