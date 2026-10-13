package oracle;

import net.minecraft.item.ItemStack;

/**
 * Variant "mooshroom": three mooshrooms and a cow level with the player. A bowl right-clicked twice on the first
 * mooshroom (the stack of two: stew added and one bowl used; then the last bowl becomes the stew), shears on the
 * second (it becomes a cow, five red mushrooms drop), wheat on the first and third (they breed: a baby mooshroom) and
 * on the cow, a bucket on a mooshroom (milk, Cow.interactMob). A second player joins at 40.
 */
final class ScenarioMooshroom extends Scenario {
    int[] ids;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            ids = placeMobs(c, 96, 96, 96, 92);
            c.p.inventory.items[0] = new ItemStack(281, 2, 0);
            c.p.inventory.items[1] = new ItemStack(359, 1, 0);
            c.p.inventory.items[2] = new ItemStack(296, 8, 0);
            c.p.inventory.items[3] = new ItemStack(325, 2, 0);
        }
        if (c.i == 10 || c.i == 12) interact(c, ids[0], 0);
        if (c.i == 20) selectSlot(c, 1);
        if (c.i == 22) interact(c, ids[1], 0);
        if (c.i == 30) selectSlot(c, 2);
        if (c.i == 32 || c.i == 34 || c.i == 36) interact(c, ids[c.i == 32 ? 0 : c.i == 34 ? 2 : 3], 0);
        if (c.i == 38) selectSlot(c, 3);
        if (c.i == 40) interact(c, ids[2], 0);
    }
}
