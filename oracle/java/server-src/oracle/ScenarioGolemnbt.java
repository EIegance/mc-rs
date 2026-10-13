package oracle;

import net.minecraft.entity.living.mob.passive.VillagerEntity;

/**
 * Variant "golemnbt" (D157): what the golems, zombie villagers and villagers look like saved. "zombiecure" (three zombie
 * villagers: a weakened one cured with the golden apple at 30, a child put into conversion at 20, a plain one; three villagers,
 * one of them a child) with an iron golem placed at 6 ({@code mobat}), an iron golem built at 8 (the T of iron blocks and
 * the pumpkin, {@code wfill} with flags 3: player-made) and a snow golem placed at 10. 100 ticks: before the last tick (100)
 * every golem, zombie and villager is saved, read back and saved again ({@code entnbt}, see {@link D157#dumpNbt}: the read-back
 * entities take entity ids and {@code Math.random()} draws, so nothing may happen after it). The test runs 99 ticks.
 */
final class ScenarioGolemnbt extends ScenarioZombiecure {
    void extra(Ctx c) throws Exception {
        super.extra(c);
        if (c.i == 3) {
            VillagerEntity v = (VillagerEntity) D157.first(c, VillagerEntity.class);
            v.setBreedingAge(-24000);
            c.lines.add("vilbaby i:3 i:0");
        }
        if (c.i == 6) D157.place(c, 99, px + 12.5, py, pz + 5.5, 90.0F);
        if (c.i == 8) {
            fill(c, px + 30, py, pz + 10, px + 30, py + 1, pz + 10, 42, 0, 3);
            fill(c, px + 29, py + 1, pz + 10, px + 29, py + 1, pz + 10, 42, 0, 3);
            fill(c, px + 31, py + 1, pz + 10, px + 31, py + 1, pz + 10, 42, 0, 3);
            fill(c, px + 30, py + 2, pz + 10, px + 30, py + 2, pz + 10, 86, 0, 3);
        }
        if (c.i == 10) D157.place(c, 97, px + 18.5, py, pz + 9.5, 0.0F);
        if (c.i == 100) D157.dumpAll(c);
    }

    int zmax() {
        return 14;
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta, int flags) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:" + flags);
    }
}
