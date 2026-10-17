package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;

import net.minecraft.network.packet.Packet;
import net.minecraft.server.ServerPlayerInteractionManager;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;

/**
 * The extra players of the B2 many-players scenarios (sessions n = 3, 4, ...: connections {@code sent<n>}, players named
 * {@code probe<k>}), replayed by {@code common/mp.rs}: {@code mplogin i:tick i:n i:k}, {@code mpkt i:n i:tick hex} (what the
 * session's client sends), {@code mpquit i:tick i:n}. A session's client stands (an on-ground packet per tick), confirms the login
 * teleport and each respawn's, and asks to respawn 3 ticks after the player died.
 */
final class MpPlayers {
    static final int MAX = 12;
    final PlayerProbe.Fake[] conn = new PlayerProbe.Fake[MAX];
    final int[] loginTick = new int[MAX];
    final int[] playerK = new int[MAX];
    final boolean[] active = new boolean[MAX];
    final int[] deadAt = new int[MAX];
    final int[] respawnedAt = new int[MAX];

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    static ServerPlayerEntity player(Scenario.Ctx c, int k) {
        // (every dimension: a player in the Nether is not in the overworld's list)
        for (Object o : c.server.getPlayerManager().players) {
            ServerPlayerEntity p = (ServerPlayerEntity) o;
            if (p.getCommandSourceName().equals("probe" + k)) return p;
        }
        return null;
    }

    ServerPlayerEntity of(Scenario.Ctx c, int n) {
        return player(c, playerK[n]);
    }

    void login(Scenario.Ctx c, int n, int k) {
        conn[n] = new PlayerProbe.Fake(c.lines, c.conn.tick, "sent" + n);
        ServerPlayerEntity p = new ServerPlayerEntity(c.server, c.world, "probe" + k, new ServerPlayerInteractionManager(c.world));
        c.lines.add("mplogin i:" + c.i + " i:" + n + " i:" + k);
        c.server.getPlayerManager().onLogin(conn[n], p);
        loginTick[n] = c.i;
        playerK[n] = k;
        active[n] = true;
        deadAt[n] = -1;
        respawnedAt[n] = -1;
    }

    void send(Scenario.Ctx c, int n, Packet pk) throws Exception {
        conn[n].incoming.add(new Object[]{c.i, pk});
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        bo.write(pk.getId());
        pk.write(new DataOutputStream(bo));
        c.lines.add("mpkt i:" + n + " i:" + c.i + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void quit(Scenario.Ctx c, int n) {
        c.lines.add("mpquit i:" + c.i + " i:" + n);
        ((ServerPlayNetworkHandler) conn[n].listener).onDisconnect("disconnect.endOfStream", new Object[0]);
        active[n] = false;
    }

    void answer(Scenario.Ctx c, int n, ServerPlayerEntity p) throws Exception {
        send(c, n, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
    }

    void respawnRequest(Scenario.Ctx c, int n) throws Exception {
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        new DataOutputStream(bo).writeByte(1);
        Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
        cs.read(new DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        send(c, n, cs);
    }

    /** One tick of the session's client: true when the player is alive and the client stood (the caller may act). */
    boolean tick(Scenario.Ctx c, int n) throws Exception {
        if (!active[n]) return false;
        int i = c.i;
        ServerPlayerEntity p = of(c, n);
        if (p == null) return false;
        if (p.getHealth() <= 0.0F || p.removed) {
            if (deadAt[n] < 0) deadAt[n] = i;
            if (i == deadAt[n] + 3) {
                respawnRequest(c, n);
                respawnedAt[n] = i;
            }
            return false;
        }
        if (deadAt[n] >= 0) deadAt[n] = -1;
        if (respawnedAt[n] >= 0 && i == respawnedAt[n] + 1) {
            answer(c, n, p);
            return false;
        }
        if (i == loginTick[n] + 1) {
            answer(c, n, p);
        } else if (i > loginTick[n] + 1) {
            ByteArrayOutputStream bo = new ByteArrayOutputStream();
            new DataOutputStream(bo).writeBoolean(true);
            Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            send(c, n, mv);
        }
        return true;
    }
}
