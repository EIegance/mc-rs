package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "creativearmor" (parity read audit, item 2): a creative player right-clicks armour in the air
 * ({@code ArmorItem.startUsing} empties the stack: {@code stack.size = 0}; {@code ServerPlayerInteractionManager.useItem}
 * gives the old size (and damage) back in creative mode, so the hand keeps the armour while the slot holds a copy). Slots 0
 * to 3 hold a leather helmet, an iron chestplate with thorns, a worn (damaged) diamond leggings stack and named gold boots
 * (all four worn at once), slots 4 and 5 an iron helmet and iron boots with feather falling IV (their slots are taken: nothing
 * changes). Slot 6 holds a stack of two iron helmets, used while the helmet slot is taken. The player becomes creative at 3.
 * The static {@code Item.random} is pinned at tick 1. A second player watches from 40.
 */
final class ScenarioCreativearmor extends StageMode {
    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 196);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            buildPlan();
        }
        if (c.i == 3) gameMode(c, 1);
        if (c.i == 5) {
            give(c, 0, 298, 1, 0, 0, 2);
            give(c, 1, 307, 1, 0, 7, 1, 0, 4);
            give(c, 2, 312, 1, 20, 34, 3, 3, 2);
            give(c, 5, 309, 1, 0, 2, 4);
            give(c, 6, 306, 2, 0);
        }
        runNamedGives(c);
        if (c.i < 4) return;
        runPlan(c);
    }

    void buildPlan() {
        giveNamedAt(5, 3, 317, 1, 0, "Boots");
        giveNamedAt(5, 4, 306, 1, 0, "Helm");
        int t = 44;
        for (int slot = 0; slot <= 6; slot++) {
            select(t, slot);
            useAir(t + 2);
            t += 6;
        }
    }

    @Override
    boolean pnbt() {
        return true;
    }
}
