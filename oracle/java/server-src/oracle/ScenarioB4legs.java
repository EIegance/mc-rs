package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Base of the portals-at-the-extremes soaks of B4 (variants {@code b4high}, {@code b4low}, {@code b4edge}): the invulnerable player makes a
 * series of trips. Each leg: a platform (stone floor, air above) is built where the player is to be put, the server teleports it there
 * ({@code ptp i:tick d:x d:y d:z f:yaw f:pitch}, the client answers with its position), 3 ticks later (14 after the first leg: the player's portal cooldown is renewed every tick it touches a portal) a lone nether portal block is set
 * in its cell, and the portal takes it to the other dimension (its coordinates divided or multiplied by 8, clamped at 29999872 on the
 * way into the overworld) where the {@code PortalForcer} finds or builds a portal; after 14 ticks the next leg starts, wherever the
 * player is. Subclasses give the legs as {x, y, z}.
 */
abstract class ScenarioB4legs extends ScenarioDims {
    abstract double[][] legs();

    int leg = 0, state = 0, stateTick = 0;
    int bx, by, bz;
    double[][] legs;

    void arrived(Ctx c, int dim) {
        if (state == 2) {
            state = 0;
            leg++;
        }
    }

    void ptp(Ctx c, double x, double y, double z) {
        me(c).networkHandler.teleport(x, y, z, 0.0F, 0.0F);
        c.lines.add("ptp i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(0.0F) + " f:" + f(0.0F));
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (legs == null) legs = legs();
        if (i == 2) invulnerable(c);
        if (leg < legs.length && state == 0 && (since >= 14 || (leg == 0 && i >= 4))) {
            double[] l = legs[leg];
            bx = MathHelper.floor(l[0]);
            by = MathHelper.floor(l[1]);
            bz = MathHelper.floor(l[2]);
            fillIn(c, dim, bx - 2, by - 1, bz - 2, bx + 2, by - 1, bz + 2, 1);
            fillIn(c, dim, bx - 2, by, bz - 2, bx + 2, Math.min(by + 4, 255), bz + 2, 0);
            ptp(c, l[0], l[1], l[2]);
            watch(dim, bx, by - 1, bz);
            watch(dim, bx, by + 1, bz);
            watch(dim, bx, by + 2, bz);
            state = 1;
            stateTick = i;
        } else if (state == 1 && i == stateTick + (leg == 0 ? 3 : 14)) {
            put(c, dim, bx, by, bz, 90, 0, 2);
            state = 2;
        }
        step(c, 0, 0, true);
    }
}
