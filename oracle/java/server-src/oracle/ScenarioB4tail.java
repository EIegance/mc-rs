package oracle;

import net.minecraft.entity.Entity;

/**
 * Variant "b4tail" (B4c): {@link ScenarioB4mp2} (entities from the Nether into the End, a player in each) with the entities whose tick goes
 * on in the destination after {@code Entity.changeDimension(1)} returned into the middle of {@code Entity.move}
 * ({@code checkBlockCollisions}): the rest of the move and of the tick runs in the END, on the removed old object that
 * {@code PlayerManager.changeDimension} added there. A rocket (its launch sound at age 0), a primed TNT with a fuse of 0 (it
 * explodes in the End), a falling sand block that lands in the same tick (a stone slab under the portal block; its 5th tick, so the
 * first-tick check does not remove it; it places a block in the End), an orb, an arrow, an item (24 ticks old: the 25th tick's branch).
 * Kinds above 400 are this probe's: {@code 401} item with {@code Entity.ticks = extra}, {@code 402} primed TNT with a fuse of {@code
 * extra}, {@code 403} falling sand with {@code fallingTicks = extra}.
 */
final class ScenarioB4tail extends ScenarioB4mp2 {
    ScenarioB4tail() {
        script = new int[][]{{22, 0}, {402, 0}, {403, 5}, {2, 3}, {10, 0}, {401, 24}};
    }

    Entity ent(Ctx c, int dim, int kind, double x, double y, double z, double vx, double vy, double vz, int extra) {
        if (kind < 401) return super.ent(c, dim, kind, x, y, z, vx, vy, vz, extra);
        return tailEnt(c, dim, kind, x, y, z, vx, vy, vz, extra);
    }

    /** The probe's own kinds (above 400), made, added to the world of {@code dim} and recorded as {@code dent}. */
    static Entity tailEnt(Ctx c, int dim, int kind, double x, double y, double z, double vx, double vy, double vz, int extra) {
        net.minecraft.world.World w = worldOf(c, dim);
        // (the entities are made 0.1 above the cell floor: an item must start in the cell above the portal block, since one inside it is pushed out of it (the portal block counts as a full cube to `pushAwayFrom`) and falls into the block in its first tick, falling sand's position is its
        // middle, so that its box rests 0.02 above the slab)
        if (kind == 401) y += 1.045;
        if (kind == 403) y += 0.41;
        Entity e;
        if (kind == 401) {
            e = Dimmake.make(w, 1, x, y, z, vx, vy, vz, 0);
            e.ticks = extra;
            // (at rest: a sideways drift would take it out of the portal block's column)
            e.velocityX = 0.0;
            e.velocityY = 0.0;
            e.velocityZ = 0.0;
        } else if (kind == 402) {
            e = Dimmake.make(w, 20, x, y, z, vx, vy, vz, 0);
            ((net.minecraft.entity.PrimedTntEntity) e).fuseTimer = extra;
        } else {
            e = Dimmake.make(w, 21, x, y, z, vx, vy, vz, 12);
            ((net.minecraft.entity.FallingBlockEntity) e).fallingTicks = extra;
        }
        w.addEntity(e);
        c.lines.add("dent i:" + c.i + " i:" + dim + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(vx) + " d:" + d(vy) + " d:" + d(vz) + " i:" + extra);
        return e;
    }

    void script(Ctx c, int dim) throws Exception {
        super.script(c, dim);
        // (a slab under the portal block: the sand lands in the cell of the portal block)
        if (hops == 1 && dim == -1 && since == 12) put(c, -1, block[0], block[1] - 1, block[2], 1, 0, 2);
    }
}
