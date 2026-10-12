package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.util.ArrayList;
import java.util.List;

import net.minecraft.entity.Entity;
import net.minecraft.network.Connection;
import net.minecraft.network.PacketHandler;
import net.minecraft.network.packet.Packet;
import net.minecraft.server.ServerPlayerInteractionManager;
import net.minecraft.server.dedicated.DedicatedServer;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;
import net.minecraft.server.world.ServerWorld;

/**
 * Mode "players" (suites worldjoin*): a player joins a running server through an in-process Connection that records every
 * packet the server sends, and MinecraftServer.tick() runs n times. The packet stream is compared with the port's:
 *   sent i:<tick> i:<id> i:<length> l:<FNV-1a 64 of Packet.write's bytes>      (tick 0: during the login)
 *   playerinfo i:<network id> d:<x> d:<y> d:<z> i:<entity randoms made so far>
 *   pstate i:<tick> d:<x> d:<y> d:<z> f:<yaw> f:<pitch> i:<pending chunks>        (after each tick)
 * Timed client input (variant "move": see the scripted list below) is fed to the network handler's packet handlers as the
 * connection's reader thread would between ticks.
 */
final class PlayerProbe {

    /** The packet stream of one connection. */
    static final class Fake implements Connection {
        final List<String> lines;
        final int[] tick;
        PacketHandler listener;

        Fake(List<String> lines, int[] tick) {
            this.lines = lines;
            this.tick = tick;
        }

        @Override public void setListener(PacketHandler l) { listener = l; }

        @Override public void send(Packet p) {
            try {
                ByteArrayOutputStream bo = new ByteArrayOutputStream();
                p.write(new DataOutputStream(bo));
                byte[] b = bo.toByteArray();
                long h = 0xcbf29ce484222325L;
                for (byte x : b) h = (h ^ (x & 255)) * 0x100000001b3L;
                lines.add("sent i:" + tick[0] + " i:" + p.getId() + " i:" + b.length + " l:" + h);
                if (b.length <= 300) lines.add("sentx i:" + tick[0] + " i:" + p.getId() + " " + ServerProbe.hex(b));
            } catch (java.io.IOException e) {
                throw new RuntimeException(e);
            }
        }

        @Override public void interrupt() {}
        @Override public void tick() {}
        @Override public java.net.SocketAddress getAddress() { return null; }
        @Override public void close() {}
        @Override public int getBlockDataSendQueueSize() { return 0; }
        @Override public void disconnect(String reason, Object... args) {}
    }

    static final long KEEPALIVE_SEED = 4711;

    static List<String> run(DedicatedServer server, ServerWorld world, int n, String variant) throws Exception {
        List<String> lines = new ArrayList<String>();
        // the world as the player suites see it: random ticks around the player draw the LCG and the cave-sound cooldown
        java.lang.reflect.Field lcg = Names.field(net.minecraft.world.World.class, "randomTickLCG");
        lcg.setAccessible(true);
        lcg.setInt(world, ServerProbe.TICK_LCG);
        java.lang.reflect.Field cool = Names.field(net.minecraft.world.World.class, "ambientSoundCooldown");
        cool.setAccessible(true);
        cool.setInt(world, ServerProbe.TICK_SOUND_COOLDOWN);
        // the scheduled ticks generation left (hundreds of thousands, at most 1000 per tick) would delay everything
        java.lang.reflect.Field pending = Names.field(ServerWorld.class, "scheduledTicksInOrder");
        pending.setAccessible(true);
        int warm = 0;
        while (((java.util.Set<?>) pending.get(world)).size() > 300 && warm < 3000) {
            world.tick();
            warm++;
        }
        lines.add("circwarm i:" + warm);
        java.lang.reflect.Field seedF = java.util.Random.class.getDeclaredField("seed");
        seedF.setAccessible(true);
        java.lang.reflect.Field wrF = Names.field(net.minecraft.world.World.class, "random");
        wrF.setAccessible(true);
        lines.add("seedwarm l:" + ((java.util.concurrent.atomic.AtomicLong) seedF.get(wrF.get(world))).get());
        // only what the ticks make remains: every entity of generation is dropped (the flag directly)
        for (Object o : new ArrayList<Object>(world.entities)) ((Entity) o).removed = true;
        world.tickEntities(); // the removal pass
        // item entities (what blocks drop) get their unseeded randomness pinned, as in the entity suites
        @SuppressWarnings("unchecked")
        java.util.List<Object> listeners = (java.util.List<Object>) Names.field(net.minecraft.world.World.class, "eventListeners").get(world);
        listeners.add(new ServerProbe.ItemPinner());
        ServerProbe.resetEntityRandoms();
        // the keep-alive ids come from a static unseeded Random
        java.lang.reflect.Field kr = Names.field(ServerPlayNetworkHandler.class, "random");
        kr.setAccessible(true);
        ((java.util.Random) kr.get(null)).setSeed(KEEPALIVE_SEED);

        int[] tick = {0};
        Fake conn = new Fake(lines, tick);
        ServerPlayerEntity p = new ServerPlayerEntity(server, world, "probe", new ServerPlayerInteractionManager(world));
        lines.add("playerinfo i:" + p.networkId + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.x)) + " d:"
                + Long.toHexString(Double.doubleToRawLongBits(p.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.z))
                + " i:" + ServerProbe.entityRandoms());
        server.getPlayerManager().onLogin(conn, p);
        lines.add("seedlogin l:" + ((java.util.concurrent.atomic.AtomicLong) seedF.get(wrF.get(world))).get());
        java.lang.reflect.Method serverTick = Names.method(net.minecraft.server.MinecraftServer.class, "tick");
        serverTick.setAccessible(true);
        java.lang.reflect.Field seedField = java.util.Random.class.getDeclaredField("seed");
        seedField.setAccessible(true);
        java.lang.reflect.Field wr = Names.field(net.minecraft.world.World.class, "random");
        wr.setAccessible(true);
        java.lang.reflect.Field ticking = Names.field(net.minecraft.world.World.class, "tickingChunks");
        ticking.setAccessible(true);
        for (int i = 1; i <= n; i++) {
            tick[0] = i;
            serverTick.invoke(server);
            net.minecraft.world.WorldData d = world.getData();
            lines.add("tickstate i:" + i + " l:" + d.getTime() + " l:" + ((java.util.concurrent.atomic.AtomicLong) seedField.get(wr.get(world))).get()
                    + " i:" + ((java.util.Set<?>) pending.get(world)).size() + " i:" + lcg.getInt(world));
            // the ticking-chunk HashSet in its iteration order, with each ChunkPos's identity hash
            StringBuilder sb = new StringBuilder("tickorder i:" + i);
            for (Object o : (java.util.Set<?>) ticking.get(world)) {
                net.minecraft.util.math.ChunkPos c = (net.minecraft.util.math.ChunkPos) o;
                sb.append(" i:").append(c.x).append(" i:").append(c.z).append(" i:").append(System.identityHashCode(c));
            }
            lines.add(sb.toString());
            lines.add("pstate i:" + i + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.x)) + " d:"
                    + Long.toHexString(Double.doubleToRawLongBits(p.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.z))
                    + " f:" + Integer.toHexString(Float.floatToRawIntBits(p.yaw)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(p.pitch))
                    + " i:" + p.pendingChunks.size());
        }
        return lines;
    }
}
