package oracle;

import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "np10pearl" (NP10): an ender pearl lands in the Nether after its thrower died there and respawned in the overworld,
 * while a second player keeps the Nether loaded. Both players ({@code probe}, and {@code probe3} joined at 3 and put 4.5 blocks east)
 * stand in a lone nether portal block set at 9 and arrive in the Nether about 80 ticks later. Ten ticks after the first one's
 * arrival the air over the portal is cleared (18 blocks high), it gets three ender pearls and looks straight up (a move packet with pitch -85), throws one two ticks later and takes
 * 100 void damage the tick after that ({@code dkill i:tick i:took}); its client asks to respawn {@link #respawnDelay} ticks after
 * the death ({@code respawned i:tick}). {@code EnderPearlEntity.onCollision}: the thrower object is the dead body, {@code
 * body.world == world} (the Nether), {@code networkHandler.disconnected} is false, so the handler's player - the respawned one,
 * in the overworld - is moved to the pearl's coordinates ({@code ServerPlayNetworkHandler.teleport}), and the body takes the fall
 * damage (dead: nothing).
 */
class ScenarioNp10pearl extends ScenarioDims {
    final MpPlayers mp = new MpPlayers();
    int px, py, pz;
    int p3dim = 0;
    int throwTick = -1, killTick = -1;
    boolean respawnSent = false, p3moved = false;

    /** Ticks between the death and the client's request to respawn. */
    int respawnDelay() {
        return 0;
    }

    boolean pnbt() {
        return false;
    }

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
            mp.send(c, 3, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, false));
            return;
        }
        mp.send(c, 3, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(me(c).x);
            py = MathHelper.floor(me(c).y);
            pz = MathHelper.floor(me(c).z);
        }
        if (i == 3) mp.login(c, 3, 3);
        if (i == 7) {
            ServerPlayerEntity p3 = mp.of(c, 3);
            p3.setPositionAndAngles(px + 4.5, py, pz + 0.5, 0.0F, 0.0F);
            p3.abilities.invulnerable = true;
            c.lines.add("mpat i:" + i + " i:3 d:" + d(p3.x) + " d:" + d(p3.y) + " d:" + d(p3.z) + " f:" + f(p3.yaw) + " f:" + f(p3.pitch));
            c.lines.add("mpinvul i:" + i + " i:3");
        }
        if (i == 9) {
            put(c, 0, px, py, pz, 90, 0, 2);
            ServerPlayerEntity p3 = mp.of(c, 3);
            put(c, 0, MathHelper.floor(p3.x), MathHelper.floor(p3.y), MathHelper.floor(p3.z), 90, 0, 2);
        }
        if (dim == -1 && throwTick < 0) {
            if (since == 5) {
                // the portal blocks and the air over them, 20 blocks high: a pearl that touches a portal block changes dimension in its next tick
                ServerPlayerEntity p = me(c);
                int bx = MathHelper.floor(p.x), by = MathHelper.floor(p.y), bz = MathHelper.floor(p.z);
                fillIn(c, -1, bx - 3, by, bz - 3, bx + 3, by + 20, bz + 3, 0);
            }
            if (since >= 6 && !p3moved && mp.of(c, 3).dimension == -1) {
                // the second player arrived on the same spot: it stands 2.5 blocks aside (the pearl would hit it)
                ServerPlayerEntity p = me(c), p3 = mp.of(c, 3);
                p3.setPositionAndAngles(p.x + 2.5, p.y, p.z, 0.0F, 0.0F);
                c.lines.add("mpat i:" + i + " i:3 d:" + d(p3.x) + " d:" + d(p3.y) + " d:" + d(p3.z) + " f:" + f(p3.yaw) + " f:" + f(p3.pitch));
                p3moved = true;
            }
            if (since == 10) {
                held(c, 0, 368, 3, 0);
            }
            if (since == 11) {
                ServerPlayerEntity p = me(c);
                PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, -85.0F, true));
                return;
            }
            if (since == 12) {
                ServerPlayerEntity q = me(c);
                StringBuilder sb = new StringBuilder("dbg i:" + i + " d:" + d(q.x) + " d:" + d(q.y) + " d:" + d(q.z));
                for (int yy = -2; yy <= 8; yy++) sb.append(" i:").append(worldOf(c, -1).getBlock(MathHelper.floor(q.x), MathHelper.floor(q.y) + yy, MathHelper.floor(q.z)));
                c.lines.add(sb.toString());
                PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 368, 3, 0, 0.0F, 0.0F, 0.0F));
                throwTick = i;
            }
        }
        if (throwTick >= 0 && killTick < 0 && i == throwTick + 1) {
            boolean took = me(c).takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
            c.lines.add("dkill i:" + i + " i:" + (took ? 1 : 0));
            killTick = i;
            if (respawnDelay() == 0) {
                requestRespawn(c);
                respawnSent = true;
            }
            return;
        }
        if (killTick >= 0) {
            // a dead client sends nothing; it asks to respawn
            if (!respawnSent && i == killTick + respawnDelay()) {
                requestRespawn(c);
                respawnSent = true;
                return;
            }
            if (respawnSent) step(c, 0, 0, true);
            return;
        }
        step(c, 0, 0, true);
    }

    void afterScript(Ctx c) throws Exception {
        p3tick(c);
    }
}
