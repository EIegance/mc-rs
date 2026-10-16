package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "armortag" (D193): armour with tags is put on by a right-click in the air ({@code ArmorItem.startUsing}: into the
 * empty slot of its kind, the stack consumed). At 5 the slots hold an enchanted leather helmet (protection II), an iron
 * chestplate (thorns I, protection IV), diamond leggings (unbreaking III, blast protection II), named gold boots, a named
 * iron helmet and iron boots with feather falling IV. From 44 the player selects and uses slots 0 to 5 in turn: the first
 * four are worn, the last two find their slot taken (nothing changes). The second player (joined at 40) sees each piece
 * ({@code EntityEquipment}). The static {@code Item.random} is pinned at tick 1.
 */
final class ScenarioArmortag extends StageMode {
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
        if (c.i == 5) {
            give(c, 0, 298, 1, 0, 0, 2);
            give(c, 1, 307, 1, 0, 7, 1, 0, 4);
            give(c, 2, 312, 1, 0, 34, 3, 3, 2);
            give(c, 5, 309, 1, 0, 2, 4);
        }
        runNamedGives(c);
        if (c.i < 4) return;
        runPlan(c);
    }

    void buildPlan() {
        giveNamedAt(5, 3, 317, 1, 0, "Boots");
        giveNamedAt(5, 4, 306, 1, 0, "Helm");
        int t = 44;
        for (int slot = 0; slot <= 5; slot++) {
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
