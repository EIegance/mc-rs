package oracle;

/**
 * Variant "golembuild" (D157): golems built from blocks (PumpkinBlock.onAdded). Night (time of day 13800), the player
 * stands still with Resistance V ({@code effect}); a stone platform east of him, cleared above. The blocks are set like a
 * player's build would (flags 3, the pumpkin last; recorded {@code wfill i:tick i:x0 i:y0 i:z0 i:x1 i:y1 i:z1 i:id i:meta}, in
 * order): at 5 an iron golem (an iron T along x, a pumpkin on top), at 10 a snow golem (two snow blocks and a pumpkin), at 12
 * an iron T with an arm missing and a pumpkin (nothing happens), at 14 an iron golem along z, at 16 a jack o'lantern on
 * two snow blocks (a snow golem too). Zombies come at 60, 70 and 200 ({@code mobat}): the snow golems throw snowballs at them,
 * the iron golems fight them; the snow golems leave snow behind where it is cold enough. 880 ticks.
 */
final class ScenarioGolembuild extends Scenario {
    int px, py, pz;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta, int flags) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 879) D157.dumpAll(c);
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(13800L);
            c.lines.add("wtime i:1 l:13800");
        }
        if (c.i == 2) {
            px = net.minecraft.util.math.MathHelper.floor(c.p.x);
            py = net.minecraft.util.math.MathHelper.floor(c.p.y);
            pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            fill(c, px + 2, py, pz - 8, px + 24, py + 6, pz + 8, 0, 0, 2);
            fill(c, px + 2, py - 1, pz - 8, px + 24, py - 1, pz + 8, 1, 0, 2);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
        }
        if (c.i == 5) {
            // an iron golem: the T along x
            fill(c, px + 5, py, pz - 3, px + 5, py + 1, pz - 3, 42, 0, 3);
            fill(c, px + 4, py + 1, pz - 3, px + 4, py + 1, pz - 3, 42, 0, 3);
            fill(c, px + 6, py + 1, pz - 3, px + 6, py + 1, pz - 3, 42, 0, 3);
            fill(c, px + 5, py + 2, pz - 3, px + 5, py + 2, pz - 3, 86, 0, 3);
        }
        if (c.i == 10) {
            fill(c, px + 5, py, pz + 3, px + 5, py + 1, pz + 3, 80, 0, 3);
            fill(c, px + 5, py + 2, pz + 3, px + 5, py + 2, pz + 3, 86, 0, 3);
        }
        if (c.i == 12) {
            // an arm missing: no golem
            fill(c, px + 9, py, pz + 6, px + 9, py + 1, pz + 6, 42, 0, 3);
            fill(c, px + 8, py + 1, pz + 6, px + 8, py + 1, pz + 6, 42, 0, 3);
            fill(c, px + 9, py + 2, pz + 6, px + 9, py + 2, pz + 6, 86, 0, 3);
        }
        if (c.i == 14) {
            // an iron golem: the T along z
            fill(c, px + 9, py, pz, px + 9, py + 1, pz, 42, 0, 3);
            fill(c, px + 9, py + 1, pz - 1, px + 9, py + 1, pz - 1, 42, 0, 3);
            fill(c, px + 9, py + 1, pz + 1, px + 9, py + 1, pz + 1, 42, 0, 3);
            fill(c, px + 9, py + 2, pz, px + 9, py + 2, pz, 86, 0, 3);
        }
        if (c.i == 16) {
            fill(c, px + 12, py, pz + 3, px + 12, py + 1, pz + 3, 80, 0, 3);
            fill(c, px + 12, py + 2, pz + 3, px + 12, py + 2, pz + 3, 91, 0, 3);
        }
        if (c.i == 60) D157.place(c, 54, px + 18.5, py, pz - 6.5, 90.0F);
        if (c.i == 70) D157.place(c, 54, px + 19.5, py, pz + 6.5, 90.0F);
        if (c.i == 200) D157.place(c, 54, px + 18.5, py, pz + 0.5, 90.0F);
    }
}
