package oracle;

import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "dimwatch": a player watches another one arrive in its dimension (user playtest: after a portal trip the others saw the
 * traveller invisible or deep in the ground for about 30 seconds). Both are invulnerable (a portal takes no time).
 * <ol>
 * <li>{@code probe3} (p3, joined at 3, put beside p1 at 7) goes to the Nether through a lone portal block in its cell and walks 3 blocks
 *     away from the portal the forcer built; p1 stays in the overworld (it sees p3 leave).</li>
 * <li>p1 goes to the Nether through a lone portal block in its cell, WAIT ticks after p3 settled there: p3 WATCHES THE ARRIVAL (spawn packet,
 *     then the moves). p1 walks a block away from the portal and both stand for the rest of the run (allow-flight: the fake clients have no
 *     gravity), long enough for the tracker's forced teleport (ticksWithoutVehicle > 400, one per two ticks).</li>
 * </ol>
 * Records: the {@code mp*} of {@link MpPlayers}; p3's packets are {@code sent3}.
 */
final class ScenarioDimwatch extends ScenarioDims {
    static final int WAIT = 15;
    final MpPlayers mp = new MpPlayers();
    int px, py, pz;
    int hops = 0;
    int[] t1, t3;
    double a1x, a1z, a3x, a3z;
    int p3dim = 0, p3hops = 0, p3arrived = -1, p1arrived = -1;
    int p3walk = 0;
    boolean p3in = false;

    boolean pnbt() {
        return false;
    }

    void arrived(Ctx c, int dim) {
        hops++;
        p1arrived = c.i;
        t1 = null;
    }

    void p3step(Ctx c, double dx, double dz, boolean ground) throws Exception {
        ServerPlayerEntity p = mp.of(c, 3);
        mp.send(c, 3, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x + dx, Math.floor(p.y), Math.floor(p.y) + 1.62, p.z + dz, p.yaw, p.pitch, ground));
    }

    /** p1's client packet: it walks (dx, dz) and falls to the block under it (the fake client has no gravity: a player the portal put half a block
     * above the platform would be kicked for flying after 80 ticks). */
    void mstep(Ctx c, double dx, double dz, boolean ground) throws Exception {
        ServerPlayerEntity p = me(c);
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x + dx, Math.floor(p.y), Math.floor(p.y) + 1.62, p.z + dz, p.yaw, p.pitch, ground));
    }

    /** The portal block nearest to the player (in its feet cell or the one above), as {x, y, z}, or null. */
    int[] nearest(Ctx c, int dim, ServerPlayerEntity p) {
        net.minecraft.world.World w = worldOf(c, dim);
        int fx = MathHelper.floor(p.x), fy = MathHelper.floor(p.y), fz = MathHelper.floor(p.z);
        int[] best = null;
        double bd = 1e9;
        for (int y = fy; y <= fy + 1; y++)
            for (int x = fx - 4; x <= fx + 4; x++)
                for (int z = fz - 4; z <= fz + 4; z++) {
                    if (w.getBlock(x, y, z) != 90) continue;
                    double dx = x + 0.5 - p.x, dz = z + 0.5 - p.z;
                    double dd = dx * dx + dz * dz;
                    if (dd < bd) {
                        bd = dd;
                        best = new int[]{x, y, z};
                    }
                }
        return best;
    }

    /** The vector (0.25 long) leading away from the portal block {@code t} (a portal is a wall along x or along z). */
    double[] away(Ctx c, int dim, ServerPlayerEntity p, int[] t) {
        net.minecraft.world.World w = worldOf(c, dim);
        if (w.getBlock(t[0] + 1, t[1], t[2]) == 90 || w.getBlock(t[0] - 1, t[1], t[2]) == 90) {
            return new double[]{0, p.z - (t[2] + 0.5) >= 0 ? 0.25 : -0.25};
        }
        return new double[]{p.x - (t[0] + 0.5) >= 0 ? 0.25 : -0.25, 0};
    }

    /** p3's client: answers its teleports (login, arrival in a dimension) and acts by the script. */
    void p3tick(Ctx c) throws Exception {
        if (!mp.active[3]) return;
        ServerPlayerEntity p = mp.of(c, 3);
        if (p == null) return;
        int i = c.i;
        if (i == mp.loginTick[3] + 1) {
            mp.answer(c, 3, p);
            p3dim = p.dimension;
            return;
        }
        if (i <= mp.loginTick[3] + 1) return;
        if (p.dimension != p3dim) {
            p3dim = p.dimension;
            p3hops++;
            p3arrived = i;
            p3walk = 0;
            t3 = null;
            p3step(c, 0, 0, false);
            return;
        }
        if (p3arrived >= 0) {
            int since3 = i - p3arrived;
            if (since3 == 2) {
                t3 = nearest(c, p3dim, p);
                c.lines.add("target i:" + i + " i:" + (t3 == null ? 0 : 1));
                double[] a = away(c, p3dim, p, t3);
                a3x = a[0];
                a3z = a[1];
            }
            if (since3 >= 3 && since3 < 7) {
                p3step(c, a3x, a3z, true);
                return;
            }
        }
        p3step(c, 0, 0, true);
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(me(c).x);
            py = MathHelper.floor(me(c).y);
            pz = MathHelper.floor(me(c).z);
            invulnerable(c);
        }
        if (i == 3) mp.login(c, 3, 3);
        if (i == 7) {
            ServerPlayerEntity p3 = mp.of(c, 3);
            p3.setPositionAndAngles(px + 4.5, py, pz + 0.5, 0.0F, 0.0F);
            p3.abilities.invulnerable = true;
            c.lines.add("mpat i:" + i + " i:3 d:" + d(p3.x) + " d:" + d(p3.y) + " d:" + d(p3.z) + " f:" + f(p3.yaw) + " f:" + f(p3.pitch));
            c.lines.add("mpinvul i:" + i + " i:3");
        }
        // 1. p3 to the Nether
        if (i == 9) {
            ServerPlayerEntity p3 = mp.of(c, 3);
            put(c, 0, MathHelper.floor(p3.x), MathHelper.floor(p3.y), MathHelper.floor(p3.z), 90, 0, 2);
        }
        // 2. p1 to the Nether, WAIT ticks after p3 settled there
        if (hops == 0 && p3hops == 1 && p3arrived >= 0 && i == p3arrived + WAIT) {
            put(c, 0, px, py, pz, 90, 0, 2);
        }
        if (hops == 1 && dim == -1) {
            if (since == 2) {
                t1 = nearest(c, dim, me(c));
                c.lines.add("target i:" + c.i + " i:" + (t1 == null ? 0 : 1));
                double[] a = away(c, dim, me(c), t1);
                a1x = a[0];
                a1z = a[1];
            }
            if (since >= 3 && since < 7) {
                mstep(c, a1x, a1z, true);
                return;
            }
        }
        mstep(c, 0, 0, true);
    }

    void afterScript(Ctx c) throws Exception {
        p3tick(c);
    }
}
