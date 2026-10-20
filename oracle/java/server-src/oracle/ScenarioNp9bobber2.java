package oracle;

import net.minecraft.entity.Entity;

/**
 * Variant "np9bobber2" (NP9): {@link ScenarioB4bobber2} (a fishing bobber of the player's touches the end portal block in the End and
 * finishes its tick in the overworld) in the rain, the first bobber on fire ({@code setOnFireFor(5)}): the rest of {@code Entity.move} in the
 * destination finds the bobber wet ({@code isInWaterOrRain}: it rains where it stands) and burning, and puts it out ({@code random.fizz}
 * from its own Random). The overworld rains from tick 3. The second bobber is not burning. Recorded as {@code dent} kind 190 (extra 2:
 * burning) and {@code wweather}. 70 ticks.
 */
final class ScenarioNp9bobber2 extends ScenarioB4endout {
    ScenarioNp9bobber2() {
        zoff = 0;
        script = new int[][]{{190, 2}, {190, 0}};
    }

    Entity ent(Ctx c, int dim, int kind, double x, double y, double z, double vx, double vy, double vz, int extra) {
        if (kind != 190) return super.ent(c, dim, kind, x, y, z, vx, vy, vz, extra);
        net.minecraft.world.World w = worldOf(c, dim);
        net.minecraft.entity.FishingBobberEntity b = new net.minecraft.entity.FishingBobberEntity(w, me(c));
        b.setPosition(x, y, z);
        b.velocityX = 0.0;
        b.velocityY = 0.0;
        b.velocityZ = 0.0;
        if (extra == 2) b.setOnFireFor(5);
        w.addEntity(b);
        c.lines.add("dent i:" + c.i + " i:" + dim + " i:190 d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:0 d:0 d:0 i:" + extra);
        return b;
    }

    void script(Ctx c, int dim) throws Exception {
        // the sky over the destination (x and z times 8: the cells (819..820, 49.., 3..4) of the overworld), so that it rains there
        if (dim == 1 && since == 3) fillIn(c, 0, 819, 49, 3, 820, 127, 4, 0);
        // fire in the second bobber's box at the destination (the first, burning, arrives at 15, the second at 20)
        if (dim == 1 && since == 17) put(c, 0, 820, 49, 4, 51, 0, 2);
        if (c.i == 3) {
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:3 i:1 i:100000");
        }
        if (c.i == 4) held(c, 0, 346, 1, 0);
        super.script(c, dim);
    }
}
