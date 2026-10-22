package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "boatportal": boats drifting into a nether portal (a real frame, obsidian and portal blocks) on a water current in the
 * Overworld, three of them side by side: empty (it goes through: {@code Entity.baseTick}'s portal step, no maximum time for a boat),
 * with the player in it and with a cow on it ({@code PortalBlock.onEntityCollision}: nothing happens to an entity with a rider; the
 * player and the cow have a vehicle). The player never changes dimension.
 *
 * <p>Layout (x east, the portals in the plane x = X0, thickness one, two wide in z, three high): a stone platform one block under the
 * player's feet; per lane a channel of still water sources at its west end, flowing east towards the portal (portal blocks are "solid"
 * to a liquid: it stops one cell short), stone walls beside it. The boats are put in the water one block from the portal at tick 50.
 */
final class ScenarioBoatportal extends ScenarioDims {
    int bx, by, bz;
    Entity boatB;

    /** Lane at z0 (two cells z0, z0 + 1): the frame and portal at x = x0, the channel x0 - 7 .. x0 - 1. */
    void lane(Ctx c, int x0, int z0) {
        for (int y = by - 1; y <= by + 3; y++) {
            for (int z = z0 - 1; z <= z0 + 2; z++) {
                boolean edge = y == by - 1 || y == by + 3 || z == z0 - 1 || z == z0 + 2;
                put(c, 0, x0, y, z, edge ? 49 : 90, edge ? 0 : 2, 2);
            }
        }
        // the walls and the bed (stone) and the water: sources at the west end
        for (int x = x0 - 8; x <= x0 - 1; x++) {
            put(c, 0, x, by - 1, z0 - 1, 1, 0, 2);
            put(c, 0, x, by - 1, z0, 1, 0, 2);
            put(c, 0, x, by - 1, z0 + 1, 1, 0, 2);
            put(c, 0, x, by - 1, z0 + 2, 1, 0, 2);
            put(c, 0, x, by, z0 - 1, 1, 0, 2);
            put(c, 0, x, by, z0 + 2, 1, 0, 2);
        }
        put(c, 0, x0 - 8, by, z0, 1, 0, 2);
        put(c, 0, x0 - 8, by, z0 + 1, 1, 0, 2);
        put(c, 0, x0 - 7, by, z0, 9, 0, 3);
        put(c, 0, x0 - 7, by, z0 + 1, 9, 0, 3);
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (i == 2) {
            invulnerable(c);
            bx = MathHelper.floor(me(c).x);
            by = MathHelper.floor(me(c).y);
            bz = MathHelper.floor(me(c).z);
        }
        if (i == 8) {
            // (after the chunks around are loaded and populated: a lake or a tree would eat the platform)
            fillIn(c, 0, bx - 6, by - 1, bz - 8, bx + 7, by - 1, bz + 10, 1);
            fillIn(c, 0, bx - 6, by, bz - 8, bx + 7, Math.min(by + 5, 255), bz + 10, 0);
        }
        if (i == 10) {
            int x0 = bx + 5;
            lane(c, x0, bz - 7);
            lane(c, x0, bz + 3);
            lane(c, x0, bz + 8);
        }
        if (i == 50) {
            double x = bx + 5 - 1.8;
            // (empty one: lane z0 = bz + 8; the player's: z0 = bz + 3; the cow's: z0 = bz - 7)
            ent(c, 0, 41, x, by, bz + 9.0, 0.0, 0.0, 0.0, 0);
            boatB = ent(c, 0, 41, x, by, bz + 4.0, 0.0, 0.0, 0.0, 0);
            Entity boatC = ent(c, 0, 41, x, by, bz - 6.0, 0.0, 0.0, 0.0, 0);
            Entity cow = ent(c, 0, 92, x, by + 0.5, bz - 6.0, 0.0, 0.0, 0.0, 0);
            cow.startRiding(boatC);
            c.lines.add("dmount i:" + c.i + " i:0 i:" + cow.networkId + " i:" + boatC.networkId);
        }
        if (i == 51) interact(c, boatB.networkId, 0);
        step(c, 0, 0, true);
    }
}
