package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4ride" (B4b): mobs that ride other entities, through a chunk save / load and through a nether portal.
 *
 * <p>Part 1 (the {@code Riding} compound): the invulnerable player is teleported 320 blocks away (far from the spawn area the overworld keeps
 * loaded), where riders are mounted ({@code Entity.startRiding}, recorded as {@code dmount i:tick i:dim i:riderNid i:vehicleNid}): a cow on a pig,
 * a pig on a minecart, a chicken on a sheep on a minecart (a chain of three). The player goes home; the far chunks unload and save the riders
 * with their {@code Riding} compounds ({@code writeNbtIfNotMount}: the vehicles are not written alone); the player returns and the chunks are
 * read back ({@code AnvilChunkStorage.loadChunk}: the rider made, then its vehicles down the chain, mounted).
 *
 * <p>Part 2 (the portal crossing of a ridden entity): a minecart with a cow on it stands in a lone nether portal block together with the player;
 * the cart crosses (copied from its NBT, the rider is not part of it), the cow stays in the overworld.
 */
final class ScenarioB4ride extends ScenarioDims {
    int bx, by, bz, fx, fz;

    void ptp(Ctx c, double x, double y, double z) {
        me(c).networkHandler.teleport(x, y, z, 0.0F, 0.0F);
        c.lines.add("ptp i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(0.0F) + " f:" + f(0.0F));
    }

    void mount(Ctx c, int dim, Entity rider, Entity vehicle) {
        rider.startRiding(vehicle);
        c.lines.add("dmount i:" + c.i + " i:" + dim + " i:" + rider.networkId + " i:" + vehicle.networkId);
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (i == 2) {
            invulnerable(c);
            bx = MathHelper.floor(me(c).x);
            by = MathHelper.floor(me(c).y);
            bz = MathHelper.floor(me(c).z);
            // the middle of a chunk 320 blocks west
            fx = ((bx - 320) >> 4 << 4) + 8;
            fz = (bz >> 4 << 4) + 8;
        }
        if (i == 4) ptp(c, fx + 0.5, by, fz + 0.5);
        if (i == 8) {
            // (after the chunks around are loaded and populated: a lake or a tree would eat the platform)
            fillIn(c, 0, fx - 3, by - 1, fz - 3, fx + 3, by - 1, fz + 3, 1);
            fillIn(c, 0, fx - 3, by, fz - 3, fx + 3, Math.min(by + 5, 255), fz + 3, 0);
        }
        if (i == 12) {
            Entity pig = ent(c, 0, 90, fx - 2.5, by, fz - 2.5, 0.0, 0.0, 0.0, 0);
            Entity cow = ent(c, 0, 92, fx - 2.5, by + 1.0, fz - 2.5, 0.0, 0.0, 0.0, 0);
            mount(c, 0, cow, pig);
            Entity cart1 = ent(c, 0, 42, fx + 2.5, by, fz - 2.5, 0.0, 0.0, 0.0, 0);
            Entity pig2 = ent(c, 0, 90, fx + 2.5, by + 1.0, fz - 2.5, 0.0, 0.0, 0.0, 0);
            mount(c, 0, pig2, cart1);
            Entity cart2 = ent(c, 0, 42, fx + 0.5, by, fz + 2.5, 0.0, 0.0, 0.0, 0);
            Entity sheep = ent(c, 0, 91, fx + 0.5, by + 1.0, fz + 2.5, 0.0, 0.0, 0.0, 0);
            Entity chicken = ent(c, 0, 93, fx + 0.5, by + 2.0, fz + 2.5, 0.0, 0.0, 0.0, 0);
            mount(c, 0, sheep, cart2);
            mount(c, 0, chicken, sheep);
        }
        if (i == 40) ptp(c, bx + 0.5, by, bz + 0.5);
        if (i == 80) ptp(c, fx + 0.5, by, fz + 0.5);
        if (i == 120) ptp(c, bx + 0.5, by, bz + 0.5);
        if (i == 124) {
            Entity cart = ent(c, 0, 42, bx + 0.5, by, bz + 0.5, 0.0, 0.0, 0.0, 0);
            Entity cow = ent(c, 0, 92, bx + 0.5, by + 1.0, bz + 0.5, 0.0, 0.0, 0.0, 0);
            mount(c, 0, cow, cart);
            put(c, 0, bx, by, bz, 90, 0, 2);
        }
        step(c, 0, 0, true);
    }
}
