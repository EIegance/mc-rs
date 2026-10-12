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
        /** "sent" for the first player's connection, "sent2" ... for others. */
        final String tag;
        PacketHandler listener;

        Fake(List<String> lines, int[] tick) {
            this(lines, tick, "sent");
        }

        Fake(List<String> lines, int[] tick, String tag) {
            this.lines = lines;
            this.tick = tick;
            this.tag = tag;
        }

        @Override public void setListener(PacketHandler l) { listener = l; }

        @Override public void send(Packet p) {
            try {
                ByteArrayOutputStream bo = new ByteArrayOutputStream();
                p.write(new DataOutputStream(bo));
                byte[] b = bo.toByteArray();
                long h = 0xcbf29ce484222325L;
                for (byte x : b) h = (h ^ (x & 255)) * 0x100000001b3L;
                lines.add(tag + " i:" + tick[0] + " i:" + p.getId() + " i:" + b.length + " l:" + h);
                if (b.length <= 300) lines.add(tag + "x i:" + tick[0] + " i:" + p.getId() + " " + ServerProbe.hex(b));
            } catch (java.io.IOException e) {
                throw new RuntimeException(e);
            }
        }

        /** Packets the client "sends": (tick, packet), handled by the listener when the handler ticks (connection.tick()). */
        final List<Object[]> incoming = new ArrayList<Object[]>();

        @Override public void interrupt() {}
        @Override public void tick() {
            for (Object[] e : new ArrayList<Object[]>(incoming)) {
                if ((Integer) e[0] == tick[0]) {
                    incoming.remove(e);
                    ((Packet) e[1]).handle(listener);
                }
            }
        }
        @Override public java.net.SocketAddress getAddress() { return null; }
        @Override public void close() {}
        @Override public int getBlockDataSendQueueSize() { return 0; }
        @Override public void disconnect(String reason, Object... args) {}
    }

    static final long KEEPALIVE_SEED = 4711;

    /**
     * Records the identity hashes of a living entity's trackable attribute instances when it is added (the tracker's
     * HashSet of instances iterates in the order of these hashes):  attrhash i:<network id> i:<maxHealth> i:<movementSpeed>
     */
    static final class AttrRecorder implements net.minecraft.world.WorldEventListener {
        final List<String> lines;
        final int[] tick;

        AttrRecorder(List<String> lines, int[] tick) {
            this.lines = lines;
            this.tick = tick;
        }

        @Override public void notifyEntityAdded(Entity e) {
            lines.add("entadd i:" + tick[0] + " i:" + e.networkId + " " + net.minecraft.entity.Entities.getKey(e) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.x)) + " d:"
                    + Long.toHexString(Double.doubleToRawLongBits(e.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.z)));
            if (e instanceof net.minecraft.entity.living.LivingEntity) {
                net.minecraft.entity.living.LivingEntity l = (net.minecraft.entity.living.LivingEntity) e;
                lines.add("attrhash i:" + e.networkId + " i:"
                        + System.identityHashCode(l.getAttribute(net.minecraft.entity.living.attribute.EntityAttributes.MAX_HEALTH)) + " i:"
                        + System.identityHashCode(l.getAttribute(net.minecraft.entity.living.attribute.EntityAttributes.MOVEMENT_SPEED)));
            }
        }

        @Override public void notifyBlockChanged(int x, int y, int z) {}
        @Override public void notifyLightChanged(int x, int y, int z) {}
        @Override public void notifyRegionChanged(int a, int b, int c, int d, int e, int f) {}
        @Override public void playSound(String n, double x, double y, double z, float v, float p) {}
        @Override public void playSound(net.minecraft.entity.living.player.PlayerEntity s, String n, double x, double y, double z, float v, float p) {}
        @Override public void addParticle(String t, double x, double y, double z, double a, double b, double c) {}
        @Override public void notifyEntityRemoved(Entity e) {
            if (System.getProperty("oracle.trace") != null && e.networkId == Integer.getInteger("oracle.trace")) {
                new Throwable("removal of " + e.networkId).printStackTrace();
            }
            lines.add("entrm i:" + tick[0] + " i:" + e.networkId + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.x)) + " d:"
                    + Long.toHexString(Double.doubleToRawLongBits(e.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.z)));
        }
        @Override public void playRecordMusic(String r, int x, int y, int z) {}
        @Override public void doGlobalEvent(int t, int x, int y, int z, int d) {}
        @Override public void doEvent(net.minecraft.entity.living.player.PlayerEntity s, int t, int x, int y, int z, int d) {}
        @Override public void updateBlockMiningProgress(int id, int x, int y, int z, int p) {}
    }

    static List<String> run(DedicatedServer server, ServerWorld world, int n, String variant) throws Exception {
        List<String> lines = new ArrayList<String>();
        int[] tick = {0};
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
        listeners.add(new AttrRecorder(lines, tick));
        ServerProbe.resetEntityRandoms();
        // the keep-alive ids come from a static unseeded Random
        java.lang.reflect.Field kr = Names.field(ServerPlayNetworkHandler.class, "random");
        kr.setAccessible(true);
        ((java.util.Random) kr.get(null)).setSeed(KEEPALIVE_SEED);

        Fake conn = new Fake(lines, tick);
        ServerPlayerEntity p = new ServerPlayerEntity(server, world, "probe", new ServerPlayerInteractionManager(world));
        lines.add("playerinfo i:" + p.networkId + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.x)) + " d:"
                + Long.toHexString(Double.doubleToRawLongBits(p.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.z))
                + " i:" + ServerProbe.entityRandoms());
        // the tracker's HashSet has been as large as the entities of generation made it (its table never shrinks)
        java.lang.reflect.Field hsMap = java.util.HashSet.class.getDeclaredField("map");
        hsMap.setAccessible(true);
        java.lang.reflect.Field hmTable = java.util.HashMap.class.getDeclaredField("table");
        hmTable.setAccessible(true);
        java.lang.reflect.Field entsField = Names.field(net.minecraft.server.EntityMap.class, "entities");
        entsField.setAccessible(true);
        Object[] tab = (Object[]) hmTable.get(hsMap.get(entsField.get(world.getEntityMap())));
        lines.add("trackcap i:" + (tab == null ? 0 : tab.length));
        server.getPlayerManager().onLogin(conn, p);
        lines.add("seedlogin l:" + ((java.util.concurrent.atomic.AtomicLong) seedF.get(wrF.get(world))).get());
        java.lang.reflect.Method serverTick = Names.method(net.minecraft.server.MinecraftServer.class, "tick");
        serverTick.setAccessible(true);
        java.lang.reflect.Field unloadField = Names.field(net.minecraft.server.world.chunk.ServerChunkCache.class, "chunksToUnload");
        unloadField.setAccessible(true);
        java.lang.reflect.Field entitiesField = Names.field(net.minecraft.server.EntityMap.class, "entities");
        entitiesField.setAccessible(true);
        java.lang.reflect.Field hunger = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
        hunger.setAccessible(true);
        java.lang.reflect.Field exhaustion = Names.field(net.minecraft.entity.living.player.HungerManager.class, "exhaustion");
        exhaustion.setAccessible(true);
        java.lang.reflect.Field seedField = java.util.Random.class.getDeclaredField("seed");
        seedField.setAccessible(true);
        java.lang.reflect.Field wr = Names.field(net.minecraft.world.World.class, "random");
        wr.setAccessible(true);
        java.lang.reflect.Field ticking = Names.field(net.minecraft.world.World.class, "tickingChunks");
        ticking.setAccessible(true);
        if (variant.startsWith("fly")) {
            // fly = east, flyw / flyn / flys: west, north, south
            int dirx = variant.equals("flyw") ? -1 : variant.equals("fly") ? 1 : 0;
            int dirz = variant.equals("flyn") ? -1 : variant.equals("flys") ? 1 : 0;
            // the client: answers the teleport, then flies east at altitude 3 blocks per tick for 70 ticks, bobbing and turning
            double x0 = p.x, y0 = p.y, z0 = p.z;
            double alt = y0 + 40;
            for (int t = 1; t <= 71; t++) {
                double x = x0 + (t == 1 ? 0 : 3.0 * (t - 1) * dirx);
                double y = t == 1 ? y0 : alt + (t % 10 == 0 ? -1.0 : t % 10 == 5 ? 1.0 : 0.0);
                double z = z0 + (t == 1 ? 0 : 3.0 * (t - 1) * dirz);
                float yaw = t == 1 ? p.yaw : ((t * 7) % 360) - 180;
                float pitch = t == 1 ? p.pitch : ((t * 3) % 90) - 45;
                net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles pk =
                        new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(x, y, y + 1.62, z, yaw, pitch, t == 1);
                conn.incoming.add(new Object[]{t, pk});
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                bo.write(pk.getId());
                pk.write(new DataOutputStream(bo));
                lines.add("clientpkt i:" + t + " " + ServerProbe.hex(bo.toByteArray()));
            }
        }
        Fake conn2 = null;
        for (int i = 1; i <= n; i++) {
            tick[0] = i;
            if (variant.equals("two") && i == 40) {
                // a second player logs in between ticks 39 and 40 (its login packets are recorded at tick 40)
                conn2 = new Fake(lines, tick, "sent2");
                ServerPlayerEntity p2 = new ServerPlayerEntity(server, world, "probe2", new ServerPlayerInteractionManager(world));
                lines.add("playerinfo2 i:" + p2.networkId + " d:" + Long.toHexString(Double.doubleToRawLongBits(p2.x)) + " d:"
                        + Long.toHexString(Double.doubleToRawLongBits(p2.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(p2.z))
                        + " i:" + ServerProbe.entityRandoms());
                server.getPlayerManager().onLogin(conn2, p2);
            }
            if (variant.equals("two") && i == 120) {
                // and its connection is lost between ticks 119 and 120
                ((ServerPlayNetworkHandler) conn2.listener).onDisconnect("disconnect.endOfStream", new Object[0]);
            }
            if (System.getProperty("oracle.trace") != null) {
                for (Object o : world.entities) {
                    Entity en = (Entity) o;
                    if (en.networkId == Integer.getInteger("oracle.trace")) {
                        System.err.println("trace tick " + i + " entity " + en.networkId + " removed=" + en.removed + " inChunk=" + en.inChunk
                                + " chunk=" + en.chunkX + "," + en.chunkZ + " health=" + ((net.minecraft.entity.living.LivingEntity) en).getHealth());
                    }
                }
            }
            if (System.getProperty("oracle.trace") != null && i == 21) {
                // MinecraftServer.tick() for the overworld by hand, looking at the entity between the phases
                Entity tr = null;
                for (Object o : world.entities) if (((Entity) o).networkId == Integer.getInteger("oracle.trace")) tr = (Entity) o;
                java.lang.reflect.Field ticksF = Names.field(net.minecraft.server.MinecraftServer.class, "ticks");
                ticksF.setAccessible(true);
                ticksF.setInt(server, ticksF.getInt(server) + 1);
                world.tick();
                System.err.println("trace after world.tick removed=" + tr.removed);
                world.tickEntities();
                System.err.println("trace after tickEntities removed=" + tr.removed);
                world.getEntityMap().tick();
                server.getConnection().tick();
                server.getPlayerManager().tick();
            } else
            serverTick.invoke(server);
            // the entity tracker's HashSet in iteration order (to locate a divergence)
            java.util.Set<?> trackedSet = (java.util.Set<?>) entitiesField.get(world.getEntityMap());
            StringBuilder to = new StringBuilder("trackorder i:" + i);
            for (Object o : trackedSet) to.append(" i:").append(((net.minecraft.server.TrackedEntity) o).entity.networkId);
            lines.add(to.toString());
            // the chunk cache's unload queue in iteration order
            java.util.Set<?> queued = (java.util.Set<?>) unloadField.get(world.chunkCache);
            StringBuilder uq = new StringBuilder("unloadq i:" + i);
            for (Object o : queued) { long v = (Long) o; uq.append(" i:").append((int) v).append(" i:").append((int) (v >> 32)); }
            lines.add(uq.toString());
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
                    + " i:" + p.pendingChunks.size()
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.velocityX)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.velocityY))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.velocityZ)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(p.fallDistance))
                    + " z:" + (p.onGround ? 1 : 0) + " f:" + Integer.toHexString(Float.floatToRawIntBits(p.getHealth()))
                    + " i:" + ((net.minecraft.entity.living.player.HungerManager) hunger.get(p)).getFoodLevel() + " f:" + Integer.toHexString(Float.floatToRawIntBits(((net.minecraft.entity.living.player.HungerManager) hunger.get(p)).getSaturationLevel()))
                    + " f:" + Integer.toHexString(Float.floatToRawIntBits(((Float) exhaustion.get(hunger.get(p))).floatValue())));
        }
        return lines;
    }
}
