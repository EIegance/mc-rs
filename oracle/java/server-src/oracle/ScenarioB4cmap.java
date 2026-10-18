package oracle;

import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4cmap" (B4c): {@link ScenarioB4mp} (two players and the portals between the dimensions) with a filled map (damage 0, {@code map_0},
 * made by the first player's first update in the overworld) in the first slot of both players. The maps are the dimensions' common
 * storage and a map's holder is the player object itself, wherever it is, so a player in the Nether stays a holder of the map that the
 * overworld's player ticks (and the other way round); both are sent the updates. The first player goes to the Nether and back while the
 * second one watches, then the two cross in the same tick, and the second one's connection is lost in transit (see b4mp).
 */
final class ScenarioB4cmap extends ScenarioDims {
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
            held(c, 0, 358, 1, 0);
        }
        if (i == 7) {
            ServerPlayerEntity p3 = mp.of(c, 3);
            p3.setPositionAndAngles(px + 4.5, py, pz + 0.5, 0.0F, 0.0F);
            p3.abilities.invulnerable = true;
            c.lines.add("mpat i:" + i + " i:3 d:" + d(p3.x) + " d:" + d(p3.y) + " d:" + d(p3.z) + " f:" + f(p3.yaw) + " f:" + f(p3.pitch));
            c.lines.add("mpinvul i:" + i + " i:3");
            p3.inventory.items[0] = new net.minecraft.item.ItemStack(358, 1, 0);
            c.lines.add("mpgive i:" + i + " i:3 i:0 i:358 i:1 i:0");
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
