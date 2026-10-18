package oracle;

import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4mp" (B4): two players and the portals between the dimensions. Both are invulnerable (a portal takes no time).
 * <ol>
 * <li>{@code probe} (p1) gets a lone nether portal block in its cell and travels to the Nether; {@code probe3} (p3, joined at 3 and put
 *     beside it at 7) watches from the overworld.</li>
 * <li>In the Nether p1 walks 3 blocks away from the portal the forcer built, waits for the cooldown and walks in; {@code
 *     P3_LEAD} steps before it enters, a portal block is set in p3's cell and p3 sends its position: the two change dimension in the SAME
 *     tick in opposite directions (p1 Nether to overworld, p3 overworld to Nether; the Nether's forcer finds the portal built for p1).</li>
 * <li>p3 leaves in transit: its connection is lost right after the arrival (the cooldown running, touching the portal); 6 ticks later
 *     {@code probe3} joins again as session 4 (its file says the Nether) and stands there.</li>
 * </ol>
 * Records: the {@code mp*} of {@link MpPlayers} ({@code mplogin}, {@code mpkt}, {@code mpquit}, {@code mpat}) and {@code mpinvul
 * i:tick i:n}; a session's packets are {@code sent<n>}.
 */
final class ScenarioB4mp extends ScenarioDims {
    static final int P3_LEAD = 11;
    final MpPlayers mp = new MpPlayers();
    int px, py, pz;
    int hops = 0;
    int[] target;
    double awayX, awayZ;
    int p3dim = 0, p3arrived = -1, p3session = 0, walkSteps = 0, p3trigger = -1, p3quit = -1;

    boolean pnbt() {
        return false;
    }

    void arrived(Ctx c, int dim) {
        hops++;
        target = null;
    }

    void p3step(Ctx c, double dx, double dz, boolean ground) throws Exception {
        ServerPlayerEntity p = mp.of(c, p3session);
        mp.send(c, p3session, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x + dx, p.y, p.y + 1.62, p.z + dz, p.yaw, p.pitch, ground));
    }

    /** p3's client: answers its teleports (login, arrival in a dimension) and stands. */
    void p3tick(Ctx c) throws Exception {
        if (p3session == 0 || !mp.active[p3session]) return;
        ServerPlayerEntity p = mp.of(c, p3session);
        if (p == null) return;
        int i = c.i;
        if (i == mp.loginTick[p3session] + 1) {
            mp.answer(c, p3session, p);
            p3dim = p.dimension;
            return;
        }
        if (i <= mp.loginTick[p3session] + 1) return;
        if (p.dimension != p3dim) {
            p3dim = p.dimension;
            p3arrived = i;
            p3step(c, 0, 0, false);
            return;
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
        if (i == 3) {
            mp.login(c, 3, 3);
            p3session = 3;
        }
        if (i == 7) {
            ServerPlayerEntity p3 = mp.of(c, 3);
            p3.setPositionAndAngles(px + 4.5, py, pz + 0.5, 0.0F, 0.0F);
            p3.abilities.invulnerable = true;
            c.lines.add("mpat i:" + i + " i:3 d:" + d(p3.x) + " d:" + d(p3.y) + " d:" + d(p3.z) + " f:" + f(p3.yaw) + " f:" + f(p3.pitch));
            c.lines.add("mpinvul i:" + i + " i:3");
        }
        if (i == 9) put(c, 0, px, py, pz, 90, 0, 2);
        if (hops == 1 && dim == -1) {
            if (since == 2) {
                target = findBlock(c, dim, 90, MathHelper.floor(me(c).x), MathHelper.floor(me(c).y), MathHelper.floor(me(c).z), 4, 3, 4);
                c.lines.add("target i:" + c.i + " i:" + (target == null ? 0 : 1));
                net.minecraft.world.World w = worldOf(c, dim);
                if (w.getBlock(target[0] + 1, target[1], target[2]) == 90 || w.getBlock(target[0] - 1, target[1], target[2]) == 90) {
                    awayX = 0;
                    awayZ = me(c).z - (target[2] + 0.5) >= 0 ? 0.25 : -0.25;
                } else {
                    awayZ = 0;
                    awayX = me(c).x - (target[0] + 0.5) >= 0 ? 0.25 : -0.25;
                }
            }
            if (since >= 3 && since < 15) {
                step(c, awayX, awayZ, true);
            } else if (since >= 30) {
                if (++walkSteps == P3_LEAD && p3trigger < 0) {
                    // p3's portal block, in its cell, and its position packet: it collides in this tick, p1 does in this one or the next
                    ServerPlayerEntity p3 = mp.of(c, 3);
                    put(c, 0, MathHelper.floor(p3.x), MathHelper.floor(p3.y), MathHelper.floor(p3.z), 90, 0, 2);
                    p3trigger = i;
                }
                walkTo(c, target[0] + 0.5, target[2] + 0.5);
            } else {
                step(c, 0, 0, true);
            }
        } else {
            step(c, 0, 0, true);
        }
    }

    /** Every tick, also on the tick p1 arrives. */
    void afterScript(Ctx c) throws Exception {
        p3tick(c);
        int i = c.i;
        // p3's connection is lost the tick after it arrived in the Nether, and it joins again 6 ticks later
        if (p3session == 3 && p3dim == -1 && p3arrived >= 0 && p3quit < 0 && i == p3arrived + 1) {
            mp.quit(c, 3);
            p3quit = i;
            p3session = 0;
        }
        if (p3quit >= 0 && i == p3quit + 6) {
            mp.login(c, 4, 3);
            p3session = 4;
        }
    }
}
