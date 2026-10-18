package oracle;

import net.minecraft.entity.Entity;

/**
 * Variant "b4bobber2" (B4b): {@link ScenarioB4endout2} with a fishing bobber of the player's (kind 190, the player holds the rod from
 * tick 4) as the entity that touches the end portal block in the End: {@code changeDimension(1)} from dimension 1 goes to the overworld
 * (no copy: the bobber has no registry key; the old object is not added there), and the rest of its tick runs in the overworld at the
 * coordinates times 8, reading the cells of the block-collision loop's old bounds there.
 */
final class ScenarioB4bobber2 extends ScenarioB4endout {
    ScenarioB4bobber2() {
        zoff = 0;
        script = new int[][]{{190, 0}, {190, 0}};
    }

    Entity ent(Ctx c, int dim, int kind, double x, double y, double z, double vx, double vy, double vz, int extra) {
        if (kind != 190) return super.ent(c, dim, kind, x, y, z, vx, vy, vz, extra);
        net.minecraft.world.World w = worldOf(c, dim);
        net.minecraft.entity.FishingBobberEntity b = new net.minecraft.entity.FishingBobberEntity(w, me(c));
        b.setPosition(x, y, z);
        b.velocityX = 0.0;
        b.velocityY = 0.0;
        b.velocityZ = 0.0;
        w.addEntity(b);
        c.lines.add("dent i:" + c.i + " i:" + dim + " i:190 d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:0 d:0 d:0 i:0");
        return b;
    }

    void script(Ctx c, int dim) throws Exception {
        if (c.i == 4) held(c, 0, 346, 1, 0);
        super.script(c, dim);
    }
}
