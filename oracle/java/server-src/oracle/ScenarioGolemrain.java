package oracle;

/**
 * Variant "golemrain" (D157): a snow golem in the rain. Night is not needed: the player stands still with Resistance V on a
 * stone platform cleared above; a snow golem is placed at 5 ({@code mobat}, entity 97) and leaves snow where it
 * walks; at 20 it starts to rain ({@code wweather i:tick i:raining i:rainTime}: {@code WorldData.setRaining(true)},
 * {@code setRainTime(1000)}): once it rains at its place (the rain strength above 0.2) the snow golem takes drowning damage
 * (1 per hit, the invulnerability window between) until it dies (its snowballs drop). 880 ticks.
 */
final class ScenarioGolemrain extends Scenario {
    int px, py, pz;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta, int flags) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = net.minecraft.util.math.MathHelper.floor(c.p.x);
            py = net.minecraft.util.math.MathHelper.floor(c.p.y);
            pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            fill(c, px + 2, py, pz - 8, px + 16, py + 6, pz + 8, 0, 0, 2);
            fill(c, px + 2, py - 1, pz - 8, px + 16, py - 1, pz + 8, 1, 0, 2);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
        }
        if (c.i == 5) D157.place(c, 97, px + 6.5, py, pz + 0.5, 0.0F);
        if (c.i == 20) {
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(1000);
            c.lines.add("wweather i:20 i:1 i:1000");
        }
    }
}
