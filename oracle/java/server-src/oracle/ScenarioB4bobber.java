package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4bobber" (B4b): a fishing bobber of the player's touches an end portal block ({@code EndPortalBlock.onEntityCollision} ->
 * {@code Entity.changeDimension(1)}). The bobber has no registry key: no copy is made from its NBT; {@code World.removeEntity} calls
 * {@code FishingBobberEntity.remove()} (the thrower forgets its bobber) and the old object is placed on the End's obsidian platform (the
 * End has nobody in it: the forcer loads the chunks it needs), where the rest of its tick runs. The player holds the rod all along; a
 * second bobber follows 10 ticks later (the thrower has none by then).
 */
final class ScenarioB4bobber extends ScenarioDims {
    int bx, by, bz;

    /** A bobber of the player's at rest at (x, y, z), recorded as {@code dent} kind 190. */
    void bobber(Ctx c, double x, double y, double z) {
        net.minecraft.world.World w = worldOf(c, 0);
        net.minecraft.entity.FishingBobberEntity b = new net.minecraft.entity.FishingBobberEntity(w, me(c));
        b.setPosition(x, y, z);
        b.velocityX = 0.0;
        b.velocityY = 0.0;
        b.velocityZ = 0.0;
        w.addEntity(b);
        c.lines.add("dent i:" + c.i + " i:0 i:190 d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:0 d:0 d:0 i:0");
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (i == 2) {
            invulnerable(c);
            bx = MathHelper.floor(me(c).x);
            by = MathHelper.floor(me(c).y);
            bz = MathHelper.floor(me(c).z);
        }
        if (i == 4) held(c, 0, 346, 1, 0);
        if (i == 8) {
            put(c, 0, bx + 2, by, bz, 119, 0, 2);
            bobber(c, bx + 2.5, by + 0.5, bz + 0.5);
        }
        if (i == 20) bobber(c, bx + 2.5, by + 0.5, bz + 0.5);
        step(c, 0, 0, true);
    }
}
