package oracle;

import net.minecraft.entity.living.mob.monster.ZombieEntity;
import net.minecraft.item.ItemStack;

/**
 * Variant "zombiecure" (D157): zombie villagers, weakness and curing. The dusk of "villagenight" over a small village
 * (five huts, three villagers) and the player, who carries a golden apple and Resistance V ({@code give}, {@code effect}),
 * outside the box. Three zombie villagers ({@code setType(true)}; the first standing beside the player): the first with
 * Weakness for 2000 ticks, cured by the player's right-click with the golden apple at 30 ({@code interactMob}: {@code
 * setConversionTime(nextInt(2401) + 3600)}, event 16, Strength); the second a child, put into conversion by the probe
 * ({@code setConversionTime(150)}, recorded {@code zconv i:tick i:index i:time}) so it turns back into a villager within the
 * run ({@code convertToVillager}, nausea, world event 1017); the third has no weakness and is not cured (the apple is
 * refused). Records {@code zvil i:tick i:index d:x d:y d:z f:yaw i:baby i:weak}.
 */
final class ScenarioZombiecure extends ScenarioVillage {
    int[] zs = new int[3];

    long timeOfDay() {
        return 12600L;
    }

    int huts() {
        return 5;
    }

    double[][] spots() {
        return new double[][]{{px + 20.5, pz + 5.5}, {px + 34.5, pz + 5.5}, {px + 27.5, pz - 4.5}};
    }

    void zv(Ctx c, int k, double x, double z, int baby, int weak) {
        ZombieEntity m = (ZombieEntity) D157.place(c, 54, x, py, z, 90.0F * k);
        m.setType(true);
        if (baby == 1) m.setBaby(true);
        if (weak > 0) m.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(18, weak, 0));
        zs[k] = m.networkId;
        c.lines.add("zvil i:" + c.i + " i:" + k + " d:" + D157.d(x) + " d:" + D157.d(py) + " d:" + D157.d(z) + " f:" + D157.f(90.0F * k) + " i:" + baby + " i:" + weak);
    }

    void extra(Ctx c) throws Exception {
        if (c.i == 879) D157.dumpAll(c);
        if (c.i == 2) {
            c.p.inventory.items[0] = new ItemStack(322, 4, 0);
            c.lines.add("give i:2 i:0 i:322 i:4 i:0");
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
        }
        if (c.i == 4) {
            zv(c, 0, px + 2.5, pz + 1.5, 0, 2000);
            zv(c, 1, px + 8.5, pz + 6.5, 1, 0);
            zv(c, 2, px + 3.5, pz - 2.5, 0, 0);
        }
        if (c.i == 20) {
            java.lang.reflect.Method sct = Names.method(ZombieEntity.class, "setConversionTime", int.class);
            sct.setAccessible(true);
            sct.invoke(entity(c, zs[1]), 150);
            c.lines.add("zconv i:20 i:1 i:150");
        }
        if (c.i == 30) interact(c, zs[0], 0);
        if (c.i == 45) interact(c, zs[2], 0);
    }
}
