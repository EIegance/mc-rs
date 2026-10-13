package oracle;

import net.minecraft.item.ItemStack;

/**
 * Variant "wolves": three wild wolves and a sheep level with the player. Bones on the first two (a third of the clicks
 * tame: hearts or smoke, the owner, sitting; later bones just toggle the sitting), beef on a tame wolf (healing or
 * love), a red dye on the collar, an empty hand to make them stand, beef to both (love, breeding: a tame pup). A second
 * player joins at 40.
 */
final class ScenarioWolves extends Scenario {
    int[] ids;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            ids = placeMobs(c, 95, 95, 95, 91);
            c.p.inventory.items[0] = new ItemStack(352, 32, 0);
            c.p.inventory.items[1] = new ItemStack(364, 16, 0);
            c.p.inventory.items[2] = new ItemStack(351, 2, 4);
            c.p.inventory.items[3] = new ItemStack(267, 1, 0);
        }
        if (c.i == 6 || c.i == 10 || c.i == 14 || c.i == 18 || c.i == 22 || c.i == 26) interact(c, ids[0], 0);
        if (c.i == 30 || c.i == 34 || c.i == 38 || c.i == 42 || c.i == 46 || c.i == 50) interact(c, ids[1], 0);
        if (c.i == 54) selectSlot(c, 2);
        if (c.i == 56) interact(c, ids[0], 0);
        if (c.i == 58) interact(c, ids[0], 0);
        if (c.i == 60) selectSlot(c, 4);
        if (c.i == 62) interact(c, ids[0], 0);
        if (c.i == 64) interact(c, ids[1], 0);
        if (c.i == 66) selectSlot(c, 1);
        if (c.i == 68) interact(c, ids[0], 0);
        if (c.i == 70) interact(c, ids[1], 0);
        if (c.i == 72) interact(c, ids[0], 0);
    }
}
