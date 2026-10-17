package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.util.ArrayList;
import java.util.List;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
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
        /** A scenario that plays a client (ScenarioBlastfly) hears every packet the server sends this connection. */
        java.util.function.Consumer<Packet> tap;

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
            if (tap != null) tap.accept(p);
            try {
                ByteArrayOutputStream bo = new ByteArrayOutputStream();
                p.write(new DataOutputStream(bo));
                byte[] b = bo.toByteArray();
                long h = 0xcbf29ce484222325L;
                for (byte x : b) h = (h ^ (x & 255)) * 0x100000001b3L;
                lines.add(tag + " i:" + tick[0] + " i:" + p.getId() + " i:" + b.length + " l:" + h);
                // (a blast, packet 60, is kept whole whatever its size: the client tests replay what it pushes the player with)
                if (b.length <= 300 || p.getId() == 60) lines.add(tag + "x i:" + tick[0] + " i:" + p.getId() + " " + ServerProbe.hex(b));
            } catch (java.io.IOException e) {
                throw new RuntimeException(e);
            }
        }

        /** Packets the client "sends": (tick, packet), handled by the listener when the handler ticks (connection.tick()). */
        final List<Object[]> incoming = new ArrayList<Object[]>();

        @Override public void interrupt() {}
        // (the client jar's Connection also has stop(): the integrated probe compiles this file against it; no @Override for the server jar's)
        public void stop() {}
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

    static int[] digAt;
    static int[] tableAt;
    static int[] attackIds;
    static double[] startPos;

    static short interaction = 0;

    static Packet clickPacket(int menu, int slot, int button, int id, int action, ItemStack item) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        DataOutputStream o = new DataOutputStream(bo);
        o.writeByte(menu);
        o.writeShort(slot);
        o.writeByte(button);
        o.writeShort(id);
        o.writeByte(action);
        if (item == null) {
            o.writeShort(-1);
        } else {
            o.writeShort(item.id);
            o.writeByte(item.size);
            o.writeShort(item.getMetadata());
            o.writeShort(-1);
        }
        Packet pk = new net.minecraft.network.packet.InventoryMenuClickSlotPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        return pk;
    }

    static Packet action(int id, int action) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        DataOutputStream o = new DataOutputStream(bo);
        o.writeInt(id);
        o.writeByte(action);
        o.writeInt(0);
        Packet pk = new net.minecraft.network.packet.PlayerMovementActionPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        return pk;
    }

    static Packet settings(String lang, int view, int chat, int difficulty, boolean cape) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        DataOutputStream o = new DataOutputStream(bo);
        o.writeShort(lang.length());
        o.writeChars(lang);
        o.writeByte(view);
        o.writeByte(chat);
        o.writeByte(difficulty);
        o.writeBoolean(cape);
        Packet pk = new net.minecraft.network.packet.ClientSettingsPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        return pk;
    }

    static int[] signAt;
    static int[] wallAt;
    static int signCount;

    /** A SignUpdatePacket (client to server): the position of the sign's block entity and its four lines. */
    static Packet signText(int x, int y, int z, String a, String b, String c, String d) {
        net.minecraft.network.packet.SignUpdatePacket pk = new net.minecraft.network.packet.SignUpdatePacket();
        pk.x = x;
        pk.y = y;
        pk.z = z;
        pk.lines = new String[]{a, b, c, d};
        return pk;
    }

    /** What the second player's client sends (recorded as clientpkt2). */
    static void queue2(Fake conn, List<String> lines, int tick, Packet pk) throws Exception {
        conn.incoming.add(new Object[]{tick, pk});
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        bo.write(pk.getId());
        pk.write(new DataOutputStream(bo));
        lines.add("clientpkt2 i:" + tick + " " + ServerProbe.hex(bo.toByteArray()));
    }

    static int ioEpoch;

    /**
     * Between ticks: when a tick registered a chunk-save task ({@code oracle.iogate.pending}), the gate opens and the
     * File IO Thread (the probe's ChunkIo) writes everything queued and answers {@code idle:<n>}; the gate shuts again and
     * the thread confirms it is parked ({@code parked:<n>}) before the next tick starts. String-keyed system properties
     * only: no identity hash is generated on this thread.
     */
    static void drainIo() throws InterruptedException {
        if (!"1".equals(System.getProperty("oracle.iogate.pending"))) return;
        String n = Integer.toString(++ioEpoch);
        System.setProperty("oracle.iogate.pending", "0");
        System.setProperty("oracle.iogate", "open:" + n);
        while (!("idle:" + n).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        System.setProperty("oracle.iogate", "closed:" + n);
        while (!("parked:" + n).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
    }

    static void queue(Fake conn, List<String> lines, int tick, Packet pk) throws Exception {
        conn.incoming.add(new Object[]{tick, pk});
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        bo.write(pk.getId());
        pk.write(new DataOutputStream(bo));
        lines.add("clientpkt i:" + tick + " " + ServerProbe.hex(bo.toByteArray()));
    }

    /** A PlayerUsePacket as the client writes it (item -1: none). */
    static Packet use(int x, int y, int z, int face, int item, int count, int damage, float hx, float hy, float hz) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        DataOutputStream o = new DataOutputStream(bo);
        o.writeInt(x);
        o.write(y);
        o.writeInt(z);
        o.write(face);
        o.writeShort(item);
        if (item >= 0) {
            o.writeByte(count);
            o.writeShort(damage);
            o.writeShort(-1);
        }
        o.write((int) (hx * 16.0F));
        o.write((int) (hy * 16.0F));
        o.write((int) (hz * 16.0F));
        net.minecraft.network.packet.PlayerUsePacket pk = new net.minecraft.network.packet.PlayerUsePacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        return pk;
    }
    /** The scripted client's position (what it last told the server). */
    static double[] walker;

    /**
     * Variant "pickup": the client walks toward the item the dig dropped, 0.25 a tick, stepping up 0.5 when the way is
     * blocked and down when it is clear, until it stands within 0.3 of it (the move packet is recorded as clientpkt).
     */
    static void walkToDrop(ServerWorld world, ServerPlayerEntity p, Fake conn, List<String> lines, int tick) throws Exception {
        if (walker == null) walker = new double[]{p.x, p.y, p.z};
        net.minecraft.entity.ItemEntity item = null;
        for (Object o : world.entities) {
            if (o instanceof net.minecraft.entity.ItemEntity) {
                net.minecraft.entity.ItemEntity it = (net.minecraft.entity.ItemEntity) o;
                double dx = it.x - (digAt[0] + 0.5), dz = it.z - (digAt[2] + 0.5);
                if (!it.removed && dx * dx + dz * dz < 4.0) item = it;
            }
        }
        if (item == null) return;
        // (an item lying in a hole is below the player's reach: walk to the middle of the hole and down into it)
        boolean low = item.y < walker[1] - 0.4;
        double dx = (low ? Math.floor(item.x) + 0.5 : item.x) - walker[0], dz = (low ? Math.floor(item.z) + 0.5 : item.z) - walker[2];
        double d = Math.sqrt(dx * dx + dz * dz);
        if (!low && d < 0.3) return;
        double step = d < 0.02 ? 0 : Math.min(0.25, d);
        double nx = step == 0 ? walker[0] : walker[0] + dx / d * step, nz = step == 0 ? walker[2] : walker[2] + dz / d * step, ny = walker[1];
        net.minecraft.util.math.Box here = p.shape.moved(nx - p.x, ny - p.y, nz - p.z);
        if (!world.getBlockCollisions(here).isEmpty()) {
            ny += 0.5;
            if (!world.getBlockCollisions(p.shape.moved(nx - p.x, ny - p.y, nz - p.z)).isEmpty()) {
                ny += 0.5;
            }
        } else if (world.getBlockCollisions(p.shape.moved(nx - p.x, ny - 0.5 - p.y, nz - p.z)).isEmpty()) {
            ny -= 0.5;
        }
        boolean ground = !world.getBlockCollisions(p.shape.moved(nx - p.x, ny - 0.01 - p.y, nz - p.z)).isEmpty();
        walker = new double[]{nx, ny, nz};
        net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles pk =
                new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(nx, ny, ny + 1.62, nz, p.yaw, p.pitch, ground);
        conn.incoming.add(new Object[]{tick, pk});
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        bo.write(pk.getId());
        pk.write(new DataOutputStream(bo));
        lines.add("clientpkt i:" + tick + " " + ServerProbe.hex(bo.toByteArray()));
    }

    static net.minecraft.network.packet.PlayerHandActionPacket hand(int action, int x, int y, int z, int face) {
        net.minecraft.network.packet.PlayerHandActionPacket h = new net.minecraft.network.packet.PlayerHandActionPacket();
        h.action = action;
        h.x = x;
        h.y = y;
        h.z = z;
        h.face = face;
        return h;
    }

    /**
     * Records the identity hashes of a living entity's trackable attribute instances when it is added (the tracker's
     * HashSet of instances iterates in the order of these hashes):  attrhash i:<network id> i:<maxHealth> i:<movementSpeed>
     */
    static final class AttrRecorder implements net.minecraft.world.WorldEventListener {
        final List<String> lines;
        final int[] tick;
        final boolean horses;

        AttrRecorder(List<String> lines, int[] tick) {
            this(lines, tick, false);
        }

        AttrRecorder(List<String> lines, int[] tick, boolean horses) {
            this.lines = lines;
            this.tick = tick;
            this.horses = horses;
        }

        @Override public void notifyEntityAdded(Entity e) {
            lines.add("entadd i:" + tick[0] + " i:" + e.networkId + " " + net.minecraft.entity.Entities.getKey(e) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.x)) + " d:"
                    + Long.toHexString(Double.doubleToRawLongBits(e.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.z)));
            if (e instanceof net.minecraft.entity.living.LivingEntity) {
                net.minecraft.entity.living.LivingEntity l = (net.minecraft.entity.living.LivingEntity) e;
                lines.add("attrhash i:" + e.networkId + " i:"
                        + System.identityHashCode(l.getAttribute(net.minecraft.entity.living.attribute.EntityAttributes.MAX_HEALTH)) + " i:"
                        + System.identityHashCode(l.getAttribute(net.minecraft.entity.living.attribute.EntityAttributes.MOVEMENT_SPEED)));
                if (horses && l instanceof net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity) {
                    // a horse the chunk population made: its jump strength instance was hashed while it was made (the tracker's set)
                    try {
                        java.lang.reflect.Field f = Names.field(net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity.class, "JUMP_STRENGTH_ATTRIBUTE");
                        f.setAccessible(true);
                        lines.add("horsehash i:" + e.networkId + " i:" + System.identityHashCode(l.getAttribute((net.minecraft.entity.living.attribute.EntityAttribute) f.get(null))));
                    } catch (ReflectiveOperationException ex) {
                        throw new RuntimeException(ex);
                    }
                }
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
        listeners.add(new AttrRecorder(lines, tick, variant.startsWith("fly") || variant.equals("lightstream")));
        ServerProbe.resetEntityRandoms();
        // the keep-alive ids come from a static unseeded Random
        java.lang.reflect.Field kr = Names.field(ServerPlayNetworkHandler.class, "random");
        kr.setAccessible(true);
        ((java.util.Random) kr.get(null)).setSeed(KEEPALIVE_SEED);

        // the container blocks' own Randoms (each block object makes one: where their contents scatter when broken)
        // are pinned: 6000 + the block id
        for (int bid : new int[]{23, 54, 61, 62, 146, 154, 158}) {
            net.minecraft.block.Block blk = net.minecraft.block.Block.BY_ID[bid];
            Class<?> c = blk.getClass();
            java.lang.reflect.Field rf = null;
            while (c != null && rf == null) {
                for (java.lang.reflect.Field f : c.getDeclaredFields()) {
                    if (f.getType() == java.util.Random.class && !java.lang.reflect.Modifier.isStatic(f.getModifiers())) rf = f;
                }
                c = c.getSuperclass();
            }
            rf.setAccessible(true);
            ((java.util.Random) rf.get(blk)).setSeed(6000 + bid);
        }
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
        if (variant.equals("tools")) {
            // an iron shovel one use from breaking digs two grass / dirt blocks (the second use breaks it), then the bare
            // hand digs a third
            int px = net.minecraft.util.math.MathHelper.floor(p.x), py = net.minecraft.util.math.MathHelper.floor(p.y), pz = net.minecraft.util.math.MathHelper.floor(p.z);
            int[][] offs = {{2, 0}, {0, 2}, {-2, 0}, {0, -2}, {2, 1}, {1, 2}, {-2, 1}, {-1, 2}, {2, -1}, {-1, -2}, {1, -2}, {-2, -1}};
            List<int[]> found = new ArrayList<int[]>();
            for (int[] o : offs) {
                int x = px + o[0], z = pz + o[1], y = py + 1;
                while (y > 0 && world.getBlock(x, y, z) == 0) y--;
                double dx = p.x - (x + 0.5), dy = p.y - (y + 0.5) + 1.5, dz = p.z - (z + 0.5);
                int id = world.getBlock(x, y, z);
                if ((id == 2 || id == 3) && dx * dx + dy * dy + dz * dz <= 30.0 && found.size() < 3) found.add(new int[]{x, y, z});
            }
            for (int[] b : found) lines.add("toolblock i:" + b[0] + " i:" + b[1] + " i:" + b[2] + " i:" + world.getBlock(b[0], b[1], b[2]));
            List<Object[]> script = new ArrayList<Object[]>();
            script.add(new Object[]{1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true)});
            int[] starts = {60, 70, 80};
            int[] lengths = {3, 3, 15};
            for (int k = 0; k < found.size(); k++) {
                int[] b = found.get(k);
                script.add(new Object[]{starts[k], hand(0, b[0], b[1], b[2], 1)});
                for (int t = starts[k]; t < starts[k] + lengths[k]; t++) script.add(new Object[]{t, new net.minecraft.network.packet.EntityAnimationPacket(p, 1)});
                script.add(new Object[]{starts[k] + lengths[k], hand(2, b[0], b[1], b[2], 1)});
            }
            for (Object[] e : script) {
                conn.incoming.add(e);
                Packet pk = (Packet) e[1];
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                bo.write(pk.getId());
                pk.write(new DataOutputStream(bo));
                lines.add("clientpkt i:" + e[0] + " " + ServerProbe.hex(bo.toByteArray()));
            }
        }
        if (variant.equals("dig") || variant.equals("pickup") || variant.equals("place")) {
            // the client: answers the teleport on the ground, then digs a block 3 east of its feet (start, an arm swing every
            // tick, finish 15 ticks later as the client would), then starts on the block south of that one and gives up
            // the first grass / dirt column top 2 blocks away within reach (the drop must not land within pickup range)
            int px = net.minecraft.util.math.MathHelper.floor(p.x), py = net.minecraft.util.math.MathHelper.floor(p.y), pz = net.minecraft.util.math.MathHelper.floor(p.z);
            int[][] offs = {{2, 0}, {0, 2}, {-2, 0}, {0, -2}, {2, 1}, {1, 2}, {-2, 1}, {-1, 2}, {2, -1}, {-1, -2}};
            if (variant.equals("place")) {
                // (more columns to choose from: a flat 3x3 floor is needed, see below)
                List<int[]> more = new ArrayList<int[]>(java.util.Arrays.asList(offs));
                for (int r = 2; r <= 4; r++) {
                    for (int ox = -r; ox <= r; ox++) {
                        for (int oz = -r; oz <= r; oz++) {
                            if (Math.max(Math.abs(ox), Math.abs(oz)) == r) more.add(new int[]{ox, oz});
                        }
                    }
                }
                offs = more.toArray(new int[0][]);
            }
            int bx = 0, by = 0, bz = 0;
            for (int[] o : offs) {
                int x = px + o[0], z = pz + o[1], y = py + 1;
                while (y > 0 && world.getBlock(x, y, z) == 0) y--;
                double dx = p.x - (x + 0.5), dy = p.y - (y + 0.5) + 1.5, dz = p.z - (z + 0.5);
                int id = world.getBlock(x, y, z);
                // ("place" needs the drop to stay on the ground to be picked up: solid stone, dirt or grass under the hole)
                // (and under the 3x3 around it, the drop is thrown up to 0.7 aside)
                boolean floor = true;
                if (variant.equals("place")) {
                    for (int fx = -1; fx <= 1; fx++) {
                        for (int fz = -1; fz <= 1; fz++) {
                            int top = world.getBlock(x + fx, y, z + fz);
                            int under = world.getBlock(x + fx, y - 1, z + fz);
                            if (top == 0 || top == 8 || top == 9 || top == 10 || top == 11 || world.getBlock(x + fx, y + 1, z + fz) != 0
                                    || under == 0 || under == 8 || under == 9 || under == 10 || under == 11) floor = false;
                        }
                    }
                }
                if ((id == 2 || id == 3) && floor && dx * dx + dy * dy + dz * dz <= 30.0) {
                    bx = x;
                    by = y;
                    bz = z;
                    break;
                }
            }
            // the mined-block stats (Stats.BLOCKS_MINED after mergeBlockStats): id, or -1 for none
            StringBuilder st = new StringBuilder("statmined");
            for (int b = 0; b < 256; b++) {
                net.minecraft.stat.Stat x = net.minecraft.stat.Stats.BLOCKS_MINED[b];
                st.append(" i:").append(x == null ? -1 : x.id);
            }
            lines.add(st.toString());
            StringBuilder su = new StringBuilder("statused");
            for (int b = 0; b < 512; b++) {
                net.minecraft.stat.Stat x = net.minecraft.stat.Stats.ITEMS_USED[b];
                su.append(" i:").append(x == null ? -1 : x.id);
            }
            lines.add(su.toString());
            lines.add("digblock i:" + bx + " i:" + by + " i:" + bz + " i:" + world.getBlock(bx, by, bz) + " i:" + world.getBlock(bx, by, bz + 1));
            List<Object[]> script = new ArrayList<Object[]>();
            script.add(new Object[]{1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true)});
            script.add(new Object[]{60, hand(0, bx, by, bz, 1)});
            for (int t = 60; t < 75; t++) script.add(new Object[]{t, new net.minecraft.network.packet.EntityAnimationPacket(p, 1)});
            script.add(new Object[]{75, hand(2, bx, by, bz, 1)});
            if (variant.equals("dig")) {
                script.add(new Object[]{90, hand(0, bx, by, bz + 1, 1)});
                for (int t = 90; t < 95; t++) script.add(new Object[]{t, new net.minecraft.network.packet.EntityAnimationPacket(p, 1)});
                script.add(new Object[]{95, hand(1, bx, by, bz + 1, 1)});
            }
            digAt = new int[]{bx, by, bz};
            startPos = new double[]{p.x, p.y, p.z};
            for (Object[] e : script) {
                conn.incoming.add(e);
                Packet pk = (Packet) e[1];
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                bo.write(pk.getId());
                pk.write(new DataOutputStream(bo));
                lines.add("clientpkt i:" + e[0] + " " + ServerProbe.hex(bo.toByteArray()));
            }
        }
        Fake conn2 = null;
        // a scenario in a file of its own (oracle/ScenarioFoo.java for variant "foo"), when this is not a built-in variant
        Scenario scn = Scenario.byName(variant);
        Scenario.Ctx sc = new Scenario.Ctx();
        sc.server = server;
        sc.world = world;
        sc.conn = conn;
        sc.lines = lines;
        // The File IO Thread may only write between ticks (the probe's own ChunkIo, oracle/java/server-src/net/minecraft/
        // world/chunk/storage/io/ChunkIo.java: the capture would otherwise depend on the clock); nothing here may draw an
        // identity hash on this thread (the goldens record them: tickorder, attrhash) - no class loaded from a jar, no
        // reflection, only string-keyed system properties. -Doracle.nogate: the original's racy behaviour, to investigate;
        // -Doracle.diag: queue sizes and identity-hash samples after every tick (IoDiag).
        boolean gate = System.getProperty("oracle.nogate") == null;
        boolean diag = System.getProperty("oracle.diag") != null;
        if (gate) System.setProperty("oracle.iogate", "closed:0");
        for (int i = 1; i <= n; i++) {
            tick[0] = i;
            if (gate) drainIo();
            ServerProbe.flushLines(lines);
            if ((variant.equals("pickup") || variant.equals("place")) && i >= 85 && i <= 99) walkToDrop(world, p, conn, lines, i);
            if (variant.equals("place") && i == 100) {
                // the dirt back on the block the player first stood on; then a click into the player's own position with an
                // empty hand; then a click in the air
                int sx = net.minecraft.util.math.MathHelper.floor(startPos[0]), sy = net.minecraft.util.math.MathHelper.floor(startPos[1]),
                        sz = net.minecraft.util.math.MathHelper.floor(startPos[2]);
                // (the player may stand on that spot by now, which refuses the placement: the first of the block and its
                // neighbours on the same floor that is free and out of the player's way)
                int[][] spots = {{0, 0}, {1, 0}, {-1, 0}, {0, 1}, {0, -1}, {1, 1}, {-1, -1}, {1, -1}, {-1, 1}};
                for (int[] o : spots) {
                    int tx = sx + o[0], tz = sz + o[1];
                    int below = world.getBlock(tx, sy - 1, tz);
                    boolean clear = world.getBlock(tx, sy, tz) == 0 && (below == 1 || below == 2 || below == 3);
                    boolean hit = Math.abs(p.x - (tx + 0.5)) < 0.9 && Math.abs(p.z - (tz + 0.5)) < 0.9 && p.y < sy + 1.0 && p.y + 1.9 > sy;
                    if (clear && !hit) {
                        sx = tx;
                        sz = tz;
                        break;
                    }
                }
                lines.add("placeat i:" + sx + " i:" + sy + " i:" + sz);
                queue(conn, lines, 100, use(sx, sy - 1, sz, 1, 3, 1, 0, 0.5F, 1.0F, 0.5F));
                int qx = net.minecraft.util.math.MathHelper.floor(p.x), qy = net.minecraft.util.math.MathHelper.floor(p.y),
                        qz = net.minecraft.util.math.MathHelper.floor(p.z);
                queue(conn, lines, 105, use(qx, qy - 1, qz, 1, -1, 0, 0, 0.5F, 1.0F, 0.5F));
                queue(conn, lines, 110, use(-1, 255, -1, 255, -1, 0, 0, 0.0F, 0.0F, 0.0F));
            }
            if (variant.equals("actions") && i == 1) {
                // the client: answers the teleport, then (with a second player in view from 40) sneaks, sprints, picks
                // hotbar slot 3, stops sprinting and sneaking, sends its settings (chat: commands only, no cape), chats
                // (refused), a plugin message and a keep-alive answer with a wrong id
                queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                queue(conn, lines, 50, action(p.networkId, 1));
                queue(conn, lines, 52, action(p.networkId, 4));
                queue(conn, lines, 54, new net.minecraft.network.packet.SelectSlotPacket(3));
                queue(conn, lines, 56, action(p.networkId, 5));
                queue(conn, lines, 58, action(p.networkId, 2));
                queue(conn, lines, 60, settings("en_US", 0, 1, 0, false));
                queue(conn, lines, 62, new net.minecraft.network.packet.ChatMessagePacket("refused"));
                queue(conn, lines, 63, new net.minecraft.network.packet.CustomPayloadPacket("MC|Brand", "vanilla".getBytes("UTF-8")));
                queue(conn, lines, 64, new net.minecraft.network.packet.KeepAlivePacket(12345));
                queue(conn, lines, 66, settings("en_US", 0, 2, 0, true));
                queue(conn, lines, 68, new net.minecraft.network.packet.ChatMessagePacket("hidden"));
                queue(conn, lines, 70, action(p.networkId, 4));
                queue(conn, lines, 71, action(p.networkId, 4));
            }
            if (variant.equals("menu") && i == 1) {
                queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
            }
            if (variant.equals("tools") && i == 2) {
                p.inventory.items[0] = new ItemStack(256, 1, 249);
                lines.add("given i:2");
            }
            if (variant.equals("menu") && i == 2) {
                // the player is given things to craft, repair, wear and drop (the menu's listener sends them)
                p.inventory.items[0] = new ItemStack(17, 3, 0);
                p.inventory.items[1] = new ItemStack(4, 10, 0);
                p.inventory.items[2] = new ItemStack(257, 1, 30);
                p.inventory.items[3] = new ItemStack(257, 1, 60);
                p.inventory.items[4] = new ItemStack(298, 1, 0);
                lines.add("given i:2");
            }
            if (variant.equals("menu")) {
                int[][] clicks = {
                    {50, 36, 0, 0}, {51, 1, 1, 0}, {52, 41, 0, 0}, {53, 0, 0, 0}, {54, 42, 0, 0}, {55, 41, 0, 1}, {56, 42, 0, 0},
                    {57, -999, 0, 5}, {57, 1, 1, 5}, {57, 2, 1, 5}, {57, 3, 1, 5}, {57, 4, 1, 5}, {57, -999, 2, 5},
                    {58, 0, 0, 1}, {59, 38, 0, 0}, {60, 1, 0, 0}, {61, 39, 0, 0}, {62, 4, 0, 0}, {63, 0, 1, 0}, {64, 43, 0, 0},
                    {65, 40, 2, 2}, {66, 37, 0, 4}, {67, 37, 1, 4}, {68, 38, 0, 1}, {69, 9, 0, 0}, {70, -999, 1, 0}, {71, 2, 0, 0},
                    {73, 44, 0, 0}, {74, 36, 0, 0}, {76, 36, 0, 0}, {77, 30, 0, 6}, {78, 30, 0, 0}};
                for (int[] c : clicks) {
                    if (c[0] != i) continue;
                    ItemStack expect = null;
                    if (c[3] == 0 || c[3] == 1) {
                        if (c[1] >= 0) {
                            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) p.menu.slots.get(c[1])).getItem();
                            expect = cur == null ? null : cur.copy();
                        }
                    }
                    // tick 73: the client is wrong about the slot (a diamond): rejected; 74 is ignored until it confirms
                    if (i == 73) expect = new ItemStack(264, 1, 0);
                    queue(conn, lines, i, clickPacket(0, c[1], c[2], ++interaction, c[3], expect));
                }
                if (i == 72) queue(conn, lines, 72, new net.minecraft.network.packet.CloseInventoryMenuPacket(0));
                if (i == 75) queue(conn, lines, 75, new net.minecraft.network.packet.InventoryMenuConfirmPacket(0, (short) 30, true));
            }
            if (variant.equals("chest") && i == 1) {
                queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
            }
            if (variant.equals("chest") && i == 2) {
                // a chest 2 blocks east of the player's feet with cobblestone and dirt in it; logs for the player
                p.inventory.items[0] = new ItemStack(17, 3, 0);
                int cx = net.minecraft.util.math.MathHelper.floor(p.x) + 2, cy = net.minecraft.util.math.MathHelper.floor(p.y), cz = net.minecraft.util.math.MathHelper.floor(p.z);
                world.setBlock(cx, cy, cz, 54);
                net.minecraft.block.entity.ChestBlockEntity be = (net.minecraft.block.entity.ChestBlockEntity) world.getBlockEntity(cx, cy, cz);
                be.setItem(0, new ItemStack(4, 5, 0));
                be.setItem(26, new ItemStack(3, 1, 0));
                tableAt = new int[]{cx, cy, cz};
                lines.add("chestat i:" + cx + " i:" + cy + " i:" + cz);
            }
            if (variant.equals("chest")) {
                if (i == 50 || i == 65) queue(conn, lines, i, use(tableAt[0], tableAt[1], tableAt[2], 4, p.inventory.items[0] == null ? -1 : p.inventory.items[0].id, p.inventory.items[0] == null ? 0 : p.inventory.items[0].size, 0, 0.0F, 0.5F, 0.5F));
                int[][] clicks = {
                    {52, 1, 0, 0, 1}, {53, 1, 54, 0, 0}, {54, 1, 5, 1, 0}, {55, 1, 54, 0, 0}, {56, 1, 54, 0, 1},
                    {67, 2, 5, 0, 0}, {68, 2, 30, 1, 0}, {69, 2, 5, 0, 0}, {70, 2, 30, 0, 0}, {71, 2, 5, 0, 0}};
                for (int[] c : clicks) {
                    if (c[0] != i) continue;
                    ItemStack expect = null;
                    if ((c[4] == 0 || c[4] == 1) && c[2] >= 0 && c[2] < p.menu.slots.size()) {
                        ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) p.menu.slots.get(c[2])).getItem();
                        expect = cur == null ? null : cur.copy();
                    }
                    queue(conn, lines, i, clickPacket(c[1], c[2], c[3], ++interaction, c[4], expect));
                }
                if (i == 60) queue(conn, lines, 60, new net.minecraft.network.packet.CloseInventoryMenuPacket(1));
                if (i == 62) {
                    // a second chest south of the first: a double chest
                    world.setBlock(tableAt[0], tableAt[1], tableAt[2] + 1, 54);
                    lines.add("chest2 i:62");
                }
                if (i == 75) {
                    // the (emptied) second chest goes away while the double chest's menu is open
                    world.setBlock(tableAt[0], tableAt[1], tableAt[2] + 1, 0);
                    lines.add("chestgone i:75");
                }
            }
            if (variant.equals("death") && i == 1) {
                queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
            }
            if (variant.equals("death") && i == 2) {
                p.inventory.items[0] = new ItemStack(17, 3, 0);
                p.inventory.items[3] = new ItemStack(3, 5, 0);
                p.inventory.armor[3] = new ItemStack(298, 1, 0);
                lines.add("given i:2");
            }
            if (variant.equals("death") && i == 50) {
                // the void takes 100: the player dies (between ticks 49 and 50)
                boolean took = p.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
                lines.add("damaged z:" + (took ? 1 : 0));
            }
            if (variant.equals("death") && i == 70) {
                // the client asks to respawn
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new DataOutputStream(bo).writeByte(1);
                Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
                cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                queue(conn, lines, 70, cs);
            }
            if (variant.equals("breakchest") && i == 1) {
                queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
            }
            if (variant.equals("breakchest") && i == 2) {
                // a filled chest 2 blocks east of the player's feet; an iron axe in the hand
                p.inventory.items[0] = new ItemStack(258, 1, 0);
                int cx = net.minecraft.util.math.MathHelper.floor(p.x) + 2, cy = net.minecraft.util.math.MathHelper.floor(p.y), cz = net.minecraft.util.math.MathHelper.floor(p.z);
                world.setBlock(cx, cy, cz, 54);
                net.minecraft.block.entity.ChestBlockEntity be = (net.minecraft.block.entity.ChestBlockEntity) world.getBlockEntity(cx, cy, cz);
                be.setItem(0, new ItemStack(4, 40, 0));
                be.setItem(5, new ItemStack(17, 3, 0));
                be.setItem(13, new ItemStack(267, 1, 17));
                tableAt = new int[]{cx, cy, cz};
                lines.add("chestat i:" + cx + " i:" + cy + " i:" + cz);
            }
            if (variant.equals("breakchest")) {
                if (i == 50) queue(conn, lines, 50, hand(0, tableAt[0], tableAt[1], tableAt[2], 1));
                if (i >= 50 && i < 63) queue(conn, lines, i, new net.minecraft.network.packet.EntityAnimationPacket(p, 1));
                if (i == 63) queue(conn, lines, 63, hand(2, tableAt[0], tableAt[1], tableAt[2], 1));
            }
            if (variant.equals("eat")) {
                // the client sends a move packet every tick (on the ground, as a standing client does)
                if (i == 1) {
                    queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                } else {
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    new DataOutputStream(bo).writeBoolean(true);
                    Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                    mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                    queue(conn, lines, i, mv);
                }
                if (i == 2) {
                    // hungry, with bread
                    java.lang.reflect.Field fl = Names.field(net.minecraft.entity.living.player.HungerManager.class, "foodLevel");
                    fl.setAccessible(true);
                    java.lang.reflect.Field hm = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
                    hm.setAccessible(true);
                    fl.setInt(hm.get(p), 10);
                    p.inventory.items[0] = new ItemStack(297, 3, 0);
                    lines.add("given i:2");
                }
                if (i == 50 || i == 90) queue(conn, lines, i, use(-1, 255, -1, 255, 297, p.inventory.items[0] == null ? 0 : p.inventory.items[0].size, 0, 0.0F, 0.0F, 0.0F));
                // the second bread is not finished: the hotbar slot changes, then back
                if (i == 100) queue(conn, lines, i, new net.minecraft.network.packet.SelectSlotPacket(1));
                if (i == 105) queue(conn, lines, i, new net.minecraft.network.packet.SelectSlotPacket(0));
            }
            if (variant.equals("furnace")) {
                // the client sends a move packet every tick
                if (i == 1) {
                    queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                } else {
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    new DataOutputStream(bo).writeBoolean(true);
                    Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                    mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                    queue(conn, lines, i, mv);
                }
                if (i == 2) {
                    // iron ore and coal; a furnace 2 blocks east of the player's feet
                    p.inventory.items[0] = new ItemStack(15, 2, 0);
                    p.inventory.items[1] = new ItemStack(263, 2, 0);
                    int fx = net.minecraft.util.math.MathHelper.floor(p.x) + 2, fy = net.minecraft.util.math.MathHelper.floor(p.y), fz = net.minecraft.util.math.MathHelper.floor(p.z);
                    world.setBlock(fx, fy, fz, 61);
                    tableAt = new int[]{fx, fy, fz};
                    lines.add("furnaceat i:" + fx + " i:" + fy + " i:" + fz);
                }
                if (i == 50) queue(conn, lines, 50, use(tableAt[0], tableAt[1], tableAt[2], 4, 15, p.inventory.items[0] == null ? 0 : p.inventory.items[0].size, 0, 0.0F, 0.5F, 0.5F));
                // {tick, menu, slot, button, mode}: ore into the input (shift-click: a smeltable goes there), coal by
                // hand into the fuel slot; the ingot taken by a shift-click, later the second by a click
                int[][] clicks = {{52, 1, 30, 0, 1}, {54, 1, 31, 0, 0}, {55, 1, 1, 0, 0}, {256, 1, 2, 0, 1}, {460, 1, 2, 0, 0}, {461, 1, 32, 0, 0}};
                for (int[] c : clicks) {
                    if (c[0] != i) continue;
                    ItemStack expect = null;
                    if ((c[4] == 0 || c[4] == 1) && c[2] >= 0 && c[2] < p.menu.slots.size()) {
                        ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) p.menu.slots.get(c[2])).getItem();
                        expect = cur == null ? null : cur.copy();
                    }
                    queue(conn, lines, i, clickPacket(c[1], c[2], c[3], ++interaction, c[4], expect));
                }
                if (i == 470) queue(conn, lines, 470, new net.minecraft.network.packet.CloseInventoryMenuPacket(1));
            }
            if (variant.equals("orbs")) {
                // the client sends a move packet every tick
                if (i == 1) {
                    queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                } else {
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    new DataOutputStream(bo).writeBoolean(true);
                    Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                    mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                    queue(conn, lines, i, mv);
                }
                // experience orbs near the player (and one out of its reach), between ticks
                double[][] orbs = {{50, 3, 1, 0, 7}, {50, -2, 2, 1, 7}, {55, 0, 4, -3, 17}, {60, 12, 1, 0, 3}, {70, 1, 0.5, 1, 1}, {100, 2, 0, 0, 20}, {100, 2, 0, 0, 20}, {100, 2, 0, 0, 20}};
                for (double[] o : orbs) {
                    if ((int) o[0] != i) continue;
                    net.minecraft.entity.ExperienceOrbEntity orb = new net.minecraft.entity.ExperienceOrbEntity(world, p.x + o[1], p.y + o[2], p.z + o[3], (int) o[4]);
                    world.addEntity(orb);
                    lines.add("orb i:" + i + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.x + o[1])) + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.y + o[2]))
                            + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.z + o[3])) + " i:" + (int) o[4]);
                }
            }
            if (variant.equals("spawning")) {
                // the client sends a move packet every tick
                if (i == 1) {
                    queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                    java.util.Calendar cal = world.getCalendar();
                    lines.add("calendar i:" + (cal.get(2) + 1) + " i:" + cal.get(5));
                } else {
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    new DataOutputStream(bo).writeBoolean(true);
                    Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                    mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                    queue(conn, lines, i, mv);
                }
            }
            if (variant.equals("breed")) {
                // the client sends a move packet every tick
                if (i == 1) {
                    queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                    world.getGameRules().set("doMobSpawning", "false");
                } else {
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    new DataOutputStream(bo).writeBoolean(true);
                    Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                    mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                    queue(conn, lines, i, mv);
                }
                if (i == 2) {
                    // two cows and two sheep next to the player, on spots level with its feet (not initialized); wheat
                    int[] kinds = {92, 92, 91, 91};
                    int[][] spots = {{1, 0}, {0, 1}, {-1, 0}, {0, -1}, {1, 1}, {-1, 1}, {1, -1}, {-1, -1}, {2, 0}, {0, 2}, {-2, 0}, {0, -2}};
                    java.util.List<int[]> at = new java.util.ArrayList<int[]>();
                    int fy = net.minecraft.util.math.MathHelper.floor(p.y);
                    for (int[] o : spots) {
                        if (at.size() == kinds.length) break;
                        int bx = net.minecraft.util.math.MathHelper.floor(p.x) + o[0], bz = net.minecraft.util.math.MathHelper.floor(p.z) + o[1];
                        if (world.getSurfaceHeight(bx, bz) == fy) at.add(new int[]{kinds[at.size()], o[0], o[1]});
                    }
                    attackIds = new int[at.size()];
                    int k = 0;
                    for (int[] a : at) {
                        int bx = net.minecraft.util.math.MathHelper.floor(p.x) + a[1], bz = net.minecraft.util.math.MathHelper.floor(p.z) + a[2];
                        int by = world.getSurfaceHeight(bx, bz);
                        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(a[0], world);
                        float yaw = 90.0F * k;
                        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, yaw, 0.0F);
                        world.addEntity(m);
                        attackIds[k++] = m.networkId;
                        lines.add("mob i:" + a[0] + " d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                                + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)));
                    }
                    p.inventory.items[0] = new ItemStack(296, 8, 0);
                }
                // each animal fed by a right-click (interact), a second feeding of the first cow (already in love)
                int[][] feeds = {{20, 0}, {22, 1}, {24, 2}, {26, 3}, {28, 0}};
                for (int[] f : feeds) {
                    if (f[0] != i || f[1] >= attackIds.length) continue;
                    net.minecraft.network.packet.PlayerInteractEntityPacket pie = new net.minecraft.network.packet.PlayerInteractEntityPacket();
                    pie.playerId = p.networkId;
                    pie.targetId = attackIds[f[1]];
                    pie.action = 0;
                    queue(conn, lines, i, pie);
                }
            }
            if (variant.equals("signs")) {
                // the client sends a move packet every tick (at 15 it also turns to yaw 200)
                if (i == 1) {
                    queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                    world.getGameRules().set("doMobSpawning", "false");
                } else if (i == 15) {
                    queue(conn, lines, 15, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, 200.0F, p.pitch, true));
                } else if (i == 62) {
                    // a yaw whose rotation (yaw + 180) * 16 / 360 + 0.5 rounds up in float arithmetic (9) and down in double (8)
                    queue(conn, lines, 62, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, Float.intBitsToFloat(0x4133fffc), p.pitch, true));
                } else {
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    new DataOutputStream(bo).writeBoolean(true);
                    Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                    mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                    queue(conn, lines, i, mv);
                }
                if (i == 2) {
                    // signs; the first goes on the top of the block below a spot 2 away at the player's feet (a standing sign), the
                    // second on the side of a solid block at the player's feet (a wall sign), more on the other faces of that
                    // block, and one on top of the first sign; exactly as many as will be placed
                    int px = net.minecraft.util.math.MathHelper.floor(p.x), fy = net.minecraft.util.math.MathHelper.floor(p.y), pz = net.minecraft.util.math.MathHelper.floor(p.z);
                    int[][] offs = {{2, 0}, {0, 2}, {-2, 0}, {0, -2}, {2, 1}, {1, 2}, {-2, 1}, {-1, 2}, {2, -1}, {-1, -2}, {1, -2}, {-2, -1}};
                    signAt = null;
                    for (int[] o : offs) {
                        int bx = px + o[0], bz = pz + o[1];
                        if (world.getMaterial(bx, fy - 1, bz).isSolid() && world.getBlock(bx, fy, bz) == 0 && world.getBlock(bx, fy + 1, bz) == 0) {
                            signAt = new int[]{bx, fy - 1, bz};
                            break;
                        }
                    }
                    lines.add("signspot1 i:" + signAt[0] + " i:" + signAt[1] + " i:" + signAt[2] + " i:" + world.getBlock(signAt[0], signAt[1], signAt[2]));
                    // the wall: a solid block at the player's feet level with air next to it (face 2 north, 3 south, 4 west, 5 east)
                    int[][] dirs = {{0, -1, 2}, {0, 1, 3}, {-1, 0, 4}, {1, 0, 5}};
                    int[][] offs2 = {{2, 0}, {-2, 0}, {0, 2}, {0, -2}, {2, 1}, {-2, 1}, {1, 2}, {-1, 2}, {2, -1}, {-2, -1}, {1, -2}, {-1, -2}, {3, 0}, {-3, 0}, {0, 3}, {0, -3}, {3, 1}, {-3, 1}, {1, 3}, {-1, 3}, {3, -1}, {-3, -1}, {1, -3}, {-1, -3}};
                    wallAt = null;
                    for (int[] o : offs2) {
                        int bx = px + o[0], bz = pz + o[1];
                        if (!world.getMaterial(bx, fy, bz).isSolid()) continue;
                        for (int[] d : dirs) {
                            int sx = bx + d[0], sz = bz + d[1];
                            if (world.getBlock(sx, fy, sz) != 0 || sx == signAt[0] && sz == signAt[2] || sx == px && sz == pz) continue;
                            if (wallAt == null) wallAt = new int[]{bx, fy, bz, d[2]};
                        }
                        if (wallAt != null) break;
                    }
                    int count = 2;
                    if (wallAt != null) {
                        lines.add("signspot2 i:" + wallAt[0] + " i:" + wallAt[1] + " i:" + wallAt[2] + " i:" + wallAt[3] + " i:" + world.getBlock(wallAt[0], wallAt[1], wallAt[2]));
                        count++;
                        // the other faces of the wall's block: accepted when the place next to it is air or replaceable
                        for (int f : new int[]{2, 3, 4, 5, 1}) {
                            if (f == wallAt[3]) continue;
                            int tx = wallAt[0] + (f == 4 ? -1 : f == 5 ? 1 : 0), ty = wallAt[1] + (f == 1 ? 1 : 0), tz = wallAt[2] + (f == 2 ? -1 : f == 3 ? 1 : 0);
                            boolean ok = world.getBlock(tx, ty, tz) == 0 || world.getMaterial(tx, ty, tz).isReplaceable();
                            lines.add("signextra i:" + f + " i:" + tx + " i:" + ty + " i:" + tz + " i:" + (ok ? 1 : 0));
                            if (ok) count++;
                        }
                    } else {
                        lines.add("signspot2 none");
                    }
                    p.inventory.items[0] = new ItemStack(323, count, 0);
                    lines.add("signcount i:" + count);
                    signCount = count;
                }
                if (i == 3) {
                    // a standing sign on the block below (the client sends the stack as it is after its own use)
                    int left = signCount - 1;
                    queue(conn, lines, 20, use(signAt[0], signAt[1], signAt[2], 1, 323, left, 0, 0.5F, 1.0F, 0.5F));
                    // its text: the longest a line can be (15), a short one, empty ones
                    queue(conn, lines, 25, signText(signAt[0], signAt[1] + 1, signAt[2], "Hello", "exactly 15 char", "", "world"));
                    // still editable by its editor
                    queue(conn, lines, 30, signText(signAt[0], signAt[1] + 1, signAt[2], "again", "", "", ""));
                    if (wallAt != null) {
                        // the wall sign: on the side of the solid block
                        int sx = wallAt[0], sz = wallAt[2];
                        switch (wallAt[3]) {
                            case 2: sz--; break;
                            case 3: sz++; break;
                            case 4: sx--; break;
                            default: sx++; break;
                        }
                        left--;
                        queue(conn, lines, 50, use(wallAt[0], wallAt[1], wallAt[2], wallAt[3], 323, left, 0, 0.5F, 0.5F, 0.5F));
                        // the other faces of that block (the top one makes a standing sign on it)
                        int at = 51;
                        for (int f : new int[]{2, 3, 4, 5, 1}) {
                            if (f == wallAt[3]) continue;
                            int tx = wallAt[0] + (f == 4 ? -1 : f == 5 ? 1 : 0), ty = wallAt[1] + (f == 1 ? 1 : 0), tz = wallAt[2] + (f == 2 ? -1 : f == 3 ? 1 : 0);
                            if (world.getBlock(tx, ty, tz) == 0 || world.getMaterial(tx, ty, tz).isReplaceable()) left--;
                            queue(conn, lines, at++, use(wallAt[0], wallAt[1], wallAt[2], f, 323, left, 0, 0.5F, 0.5F, 0.5F));
                        }
                        // characters outside font.txt: a section sign, CJK, a backtick; and the ones that are in it
                        queue(conn, lines, 56, signText(sx, wallAt[1], sz, "caf\u00e9 \u00c7\u00fc\u2302", "bad \u00a7 char", "\u4e2d\u6587", "tick`quote'"));
                        // a click on the underside of the wall's block is refused (face 0)
                        queue(conn, lines, 60, use(wallAt[0], wallAt[1], wallAt[2], 0, 323, left, 0, 0.5F, 0.0F, 0.5F));
                    }
                    // a sign on top of a sign (a sign's material is solid): the first sign's top face; the stack is then empty
                    left--;
                    queue(conn, lines, 65, use(signAt[0], signAt[1] + 1, signAt[2], 1, 323, left, 0, 0.5F, 1.0F, 0.5F));
                    queue(conn, lines, 68, signText(signAt[0], signAt[1] + 2, signAt[2], "top", "of", "a", "sign"));
                    // the first sign's editor once more (after the other player's attempt), and an update for a block that is no sign
                    queue(conn, lines, 80, signText(signAt[0], signAt[1] + 1, signAt[2], "back", "to", "the", "editor"));
                    queue(conn, lines, 85, signText(signAt[0], signAt[1], signAt[2], "not", "a", "sign", "x"));
                    // the bare hand digs the block under the first sign (the sign breaks, and the one on it with it), then the
                    // wall's block (the wall sign breaks): the swings and the finish as the client sends them
                    int[][] digs = {{90, signAt[0], signAt[1], signAt[2]}, {110, wallAt == null ? 0 : wallAt[0], wallAt == null ? 0 : wallAt[1], wallAt == null ? 0 : wallAt[2]}};
                    for (int[] d : digs) {
                        if (d[0] == 110 && wallAt == null) continue;
                        queue(conn, lines, d[0], hand(0, d[1], d[2], d[3], 1));
                        for (int t = d[0]; t < d[0] + 15; t++) queue(conn, lines, t, new net.minecraft.network.packet.EntityAnimationPacket(p, 1));
                        queue(conn, lines, d[0] + 15, hand(2, d[1], d[2], d[3], 1));
                    }
                    // an update for the position of the broken sign
                    queue(conn, lines, 130, signText(signAt[0], signAt[1] + 1, signAt[2], "gone", "", "", ""));
                }
                if (i == 41) {
                    // the second player tries to change the first sign and the wall sign (it is not their editor), and sends a
                    // position in no loaded chunk
                    queue2(conn2, lines, 70, signText(signAt[0], signAt[1] + 1, signAt[2], "stolen", "", "", ""));
                    if (wallAt != null) {
                        int sx = wallAt[0], sz = wallAt[2];
                        switch (wallAt[3]) {
                            case 2: sz--; break;
                            case 3: sz++; break;
                            case 4: sx--; break;
                            default: sx++; break;
                        }
                        queue2(conn2, lines, 72, signText(sx, wallAt[1], sz, "stolen", "too", "", ""));
                    }
                    queue2(conn2, lines, 74, signText(signAt[0] + 100000, signAt[1], signAt[2], "far", "", "", ""));
                }
            }
            if (variant.equals("shear")) {
                // the client sends a move packet every tick
                if (i == 1) {
                    queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                    world.getGameRules().set("doMobSpawning", "false");
                } else {
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    new DataOutputStream(bo).writeBoolean(true);
                    Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                    mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                    queue(conn, lines, i, mv);
                }
                if (i == 2) {
                    // two sheep, a cow and a pig next to the player, on spots level with its feet (not initialized);
                    // shears, two buckets and a saddle in the hotbar
                    int[] kinds = {91, 91, 92, 90};
                    int[][] spots = {{1, 0}, {0, 1}, {-1, 0}, {0, -1}, {1, 1}, {-1, 1}, {1, -1}, {-1, -1}, {2, 0}, {0, 2}, {-2, 0}, {0, -2}};
                    java.util.List<int[]> at = new java.util.ArrayList<int[]>();
                    int fy = net.minecraft.util.math.MathHelper.floor(p.y);
                    for (int[] o : spots) {
                        if (at.size() == kinds.length) break;
                        int bx = net.minecraft.util.math.MathHelper.floor(p.x) + o[0], bz = net.minecraft.util.math.MathHelper.floor(p.z) + o[1];
                        if (world.getSurfaceHeight(bx, bz) == fy) at.add(new int[]{kinds[at.size()], o[0], o[1]});
                    }
                    attackIds = new int[at.size()];
                    int k = 0;
                    for (int[] a : at) {
                        int bx = net.minecraft.util.math.MathHelper.floor(p.x) + a[1], bz = net.minecraft.util.math.MathHelper.floor(p.z) + a[2];
                        int by = world.getSurfaceHeight(bx, bz);
                        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(a[0], world);
                        float yaw = 90.0F * k;
                        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, yaw, 0.0F);
                        world.addEntity(m);
                        attackIds[k++] = m.networkId;
                        lines.add("mob i:" + a[0] + " d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                                + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)));
                    }
                    p.inventory.items[0] = new ItemStack(359, 1, 0);
                    p.inventory.items[1] = new ItemStack(325, 2, 0);
                    p.inventory.items[2] = new ItemStack(329, 1, 0);
                }
                // {tick, target (0 sheep A, 1 sheep B, 2 cow, 3 pig), slot to select first (-1: none)}: shear A (then again:
                // nothing), shear B; milk the cow twice (the second empties the stack); saddle the pig. Never the saddled pig
                // again (riding is not ported).
                int[][] acts = {{20, 0, -1}, {22, 0, -1}, {24, 1, -1}, {30, -1, 1}, {32, 2, -1}, {34, 2, -1}, {44, -1, 2}, {46, 3, -1}};
                for (int[] a : acts) {
                    if (a[0] != i) continue;
                    if (a[2] >= 0) queue(conn, lines, i, new net.minecraft.network.packet.SelectSlotPacket(a[2]));
                    if (a[1] < 0 || a[1] >= attackIds.length) continue;
                    net.minecraft.network.packet.PlayerInteractEntityPacket pie = new net.minecraft.network.packet.PlayerInteractEntityPacket();
                    pie.playerId = p.networkId;
                    pie.targetId = attackIds[a[1]];
                    pie.action = 0;
                    queue(conn, lines, i, pie);
                }
            }
            if (variant.equals("attack")) {
                // the client sends a move packet every tick
                if (i == 1) {
                    queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                    world.getGameRules().set("doMobSpawning", "false");
                } else {
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    new DataOutputStream(bo).writeBoolean(true);
                    Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                    mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                    queue(conn, lines, i, mv);
                }
                if (i == 2) {
                    // a pig, a cow and a chicken next to the player, on the first spots around it level with its feet
                    // (not initialized)
                    int[] kinds = {90, 92, 93};
                    int[][] spots = {{1, 0}, {0, 1}, {-1, 0}, {0, -1}, {1, 1}, {-1, 1}, {1, -1}, {-1, -1}, {2, 0}, {0, 2}, {-2, 0}, {0, -2}};
                    java.util.List<int[]> at = new java.util.ArrayList<int[]>();
                    int fy = net.minecraft.util.math.MathHelper.floor(p.y);
                    for (int[] o : spots) {
                        if (at.size() == kinds.length) break;
                        int bx = net.minecraft.util.math.MathHelper.floor(p.x) + o[0], bz = net.minecraft.util.math.MathHelper.floor(p.z) + o[1];
                        if (world.getSurfaceHeight(bx, bz) == fy) at.add(new int[]{kinds[at.size()], o[0], o[1]});
                    }
                    attackIds = new int[at.size()];
                    int k = 0;
                    for (int[] a : at) {
                        int bx = net.minecraft.util.math.MathHelper.floor(p.x) + a[1], bz = net.minecraft.util.math.MathHelper.floor(p.z) + a[2];
                        int by = world.getSurfaceHeight(bx, bz);
                        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(a[0], world);
                        float yaw = 90.0F * k;
                        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, yaw, 0.0F);
                        world.addEntity(m);
                        attackIds[k++] = m.networkId;
                        lines.add("mob i:" + a[0] + " d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                                + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)));
                    }
                }
                if (i == 60) p.inventory.items[0] = new ItemStack(267, 1, 0);
                // {tick, target (0 pig, 1 cow, 2 chicken)}: punches (the second within the invulnerability window), then the sword
                int[][] hits = {{20, 0}, {22, 0}, {25, 1}, {35, 1}, {62, 0}, {64, 2}, {75, 0}, {80, 1}, {100, 1}, {120, 1}};
                for (int[] h : hits) {
                    if (h[0] != i) continue;
                    // the client swings, then sends the attack
                    queue(conn, lines, i, new net.minecraft.network.packet.EntityAnimationPacket(p, 1));
                    net.minecraft.network.packet.PlayerInteractEntityPacket pie = new net.minecraft.network.packet.PlayerInteractEntityPacket();
                    pie.playerId = p.networkId;
                    pie.targetId = attackIds[h[1]];
                    pie.action = 1;
                    queue(conn, lines, i, pie);
                }
            }
            if (variant.equals("animals")) {
                // the client sends a move packet every tick
                if (i == 1) {
                    queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                } else {
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    new DataOutputStream(bo).writeBoolean(true);
                    Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                    mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                    queue(conn, lines, i, mv);
                }
                if (i == 1) {
                    // no natural spawning (the animals stay: spawn-animals is on)
                    world.getGameRules().set("doMobSpawning", "false");
                }
                if (i == 2) {
                    // a pig, a cow, a sheep and a chicken around the player, on the surface (not initialized)
                    int[][] at = {{90, 3, 2}, {92, -3, 3}, {91, 2, -4}, {93, -2, -2}};
                    int k = 0;
                    for (int[] a : at) {
                        int bx = net.minecraft.util.math.MathHelper.floor(p.x) + a[1], bz = net.minecraft.util.math.MathHelper.floor(p.z) + a[2];
                        int by = world.getSurfaceHeight(bx, bz);
                        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(a[0], world);
                        float yaw = 45.0F * k++;
                        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, yaw, 0.0F);
                        world.addEntity(m);
                        lines.add("mob i:" + a[0] + " d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                                + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)));
                    }
                }
                // wheat in hand from 80 (the cow and the sheep follow), gone at 140
                if (i == 80) p.inventory.items[0] = new ItemStack(296, 1, 0);
                if (i == 140) p.inventory.items[0] = null;
            }
            if (variant.equals("table") && i == 1) {
                queue(conn, lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
            }
            if (variant.equals("table") && i == 2) {
                // planks and sticks to craft with, and a crafting table 2 blocks east of the player's feet
                p.inventory.items[0] = new ItemStack(5, 8, 0);
                p.inventory.items[1] = new ItemStack(280, 4, 0);
                int tx = net.minecraft.util.math.MathHelper.floor(p.x) + 2, ty = net.minecraft.util.math.MathHelper.floor(p.y), tz = net.minecraft.util.math.MathHelper.floor(p.z);
                world.setBlock(tx, ty, tz, 58);
                tableAt = new int[]{tx, ty, tz};
                lines.add("tableat i:" + tx + " i:" + ty + " i:" + tz);
            }
            if (variant.equals("table")) {
                if (i == 50 || i == 70) queue(conn, lines, i, use(tableAt[0], tableAt[1], tableAt[2], 4, 5, p.inventory.items[0] == null ? 0 : p.inventory.items[0].size, 0, 0.0F, 0.5F, 0.5F));
                // {tick, menu, slot, button, mode}
                int[][] clicks = {
                    {51, 1, 37, 0, 0}, {52, 1, -999, 4, 5}, {52, 1, 1, 5, 5}, {52, 1, 2, 5, 5}, {52, 1, 3, 5, 5}, {52, 1, -999, 6, 5},
                    {53, 1, 37, 0, 0}, {54, 1, 38, 0, 0}, {55, 1, 5, 1, 0}, {56, 1, 8, 1, 0}, {57, 1, 38, 0, 0}, {58, 1, 0, 0, 0},
                    {59, 1, 39, 0, 0}, {60, 1, 37, 0, 1}, {61, 1, 10, 0, 0}, {62, 1, 1, 1, 0}, {63, 1, 10, 0, 0},
                    {72, 2, 10, 0, 0}, {73, 2, 5, 1, 0}, {74, 2, 10, 0, 0}, {80, 2, 10, 0, 0}};
                for (int[] c : clicks) {
                    if (c[0] != i) continue;
                    ItemStack expect = null;
                    if ((c[4] == 0 || c[4] == 1) && c[2] >= 0 && c[2] < p.menu.slots.size()) {
                        ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) p.menu.slots.get(c[2])).getItem();
                        expect = cur == null ? null : cur.copy();
                    }
                    queue(conn, lines, i, clickPacket(c[1], c[2], c[3], ++interaction, c[4], expect));
                }
                if (i == 65) queue(conn, lines, 65, new net.minecraft.network.packet.CloseInventoryMenuPacket(1));
                if (i == 75) {
                    // the table goes away while its menu is open: the server closes the menu
                    world.setBlock(tableAt[0], tableAt[1], tableAt[2], 0);
                    lines.add("tablegone i:75");
                }
            }
            if (variant.equals("chat") && i == 1) {
                // the first player chats (plain, Gson-escaped characters, runs of spaces); the second one, joined at 40,
                // floods 11 messages in one tick and is kicked for spam
                queue(conn, lines, 50, new net.minecraft.network.packet.ChatMessagePacket("hello there"));
                queue(conn, lines, 51, new net.minecraft.network.packet.ChatMessagePacket("a \"quoted\" <tag> & = ' \\ back\\slash é中"));
                queue(conn, lines, 52, new net.minecraft.network.packet.ChatMessagePacket("   spaced    out\t tabs  "));
            }
            if (variant.equals("chat") && i == 41) {
                for (int k = 0; k < 11; k++) {
                    net.minecraft.network.packet.ChatMessagePacket m = new net.minecraft.network.packet.ChatMessagePacket("spam " + k);
                    conn2.incoming.add(new Object[]{60, m});
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    bo.write(m.getId());
                    m.write(new DataOutputStream(bo));
                    lines.add("clientpkt2 i:60 " + ServerProbe.hex(bo.toByteArray()));
                }
            }
            if (scn != null) {
                sc.p = p;
                sc.conn2 = conn2;
                sc.i = i;
                scn.before(sc);
            }
            if ((scn != null && scn.secondPlayer() || variant.equals("two") || variant.equals("dig") || variant.equals("pickup") || variant.equals("place") || variant.equals("chat") || variant.equals("actions") || variant.equals("menu") || variant.equals("tools") || variant.equals("table") || variant.equals("chest") || variant.equals("death") || variant.equals("breakchest") || variant.equals("eat") || variant.equals("furnace") || variant.equals("orbs") || variant.equals("animals") || variant.equals("spawning") || variant.equals("attack") || variant.equals("breed") || variant.equals("shear") || variant.equals("signs")) && i == 40) {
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
            if (scn != null && scn.poolStats()) {
                // (no reflection: the first lookup of a class in the reflection caches takes an identity hash code from the main thread's
                // stream, which shifts the hash of every object made after it - the HashSet orders of the whole run)
                net.minecraft.util.math.Vec3dPool vp = world.getVec3dPool();
                lines.add("vpool i:" + i + " i:" + vp.getSize() + " i:" + vp.getSizeThisTick());
            }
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
            if (variant.equals("spawning")) {
                // NaturalSpawner's chunk HashMap (hash x ^ z: tree bins ordered by identity hashes), as after this tick
                java.lang.reflect.Field nsF = Names.field(ServerWorld.class, "naturalSpawner");
                nsF.setAccessible(true);
                java.lang.reflect.Field mapF = Names.field(net.minecraft.world.NaturalSpawner.class, "mobSpawningChunks");
                mapF.setAccessible(true);
                StringBuilder so = new StringBuilder("spawnorder i:" + i);
                for (Object o : ((java.util.Map<?, ?>) mapF.get(nsF.get(world))).keySet()) {
                    net.minecraft.util.math.ChunkPos c = (net.minecraft.util.math.ChunkPos) o;
                    so.append(" i:").append(c.x).append(" i:").append(c.z).append(" i:").append(System.identityHashCode(c));
                }
                lines.add(so.toString());
            }
            if (scn != null && scn.estates() || variant.equals("orbs") || variant.equals("animals") || variant.equals("spawning") || variant.equals("attack") || variant.equals("breed") || variant.equals("shear") || variant.equals("signs") || variant.startsWith("fly")) {
                // every non-player entity's state after the tick: estate i:tick i:nid d:x y z vx vy vz f:yaw pitch [f:headYaw]
                for (Object o : world.entities) {
                    Entity e = (Entity) o;
                    if (e instanceof ServerPlayerEntity) continue;
                    StringBuilder es = new StringBuilder("estate i:" + i + " i:" + e.networkId);
                    for (double v : new double[]{e.x, e.y, e.z, e.velocityX, e.velocityY, e.velocityZ}) es.append(" d:").append(Long.toHexString(Double.doubleToRawLongBits(v)));
                    es.append(" f:").append(Integer.toHexString(Float.floatToRawIntBits(e.yaw))).append(" f:").append(Integer.toHexString(Float.floatToRawIntBits(e.pitch)));
                    if (e instanceof net.minecraft.entity.living.LivingEntity) {
                        es.append(" f:").append(Integer.toHexString(Float.floatToRawIntBits(((net.minecraft.entity.living.LivingEntity) e).headYaw)));
                        // the entity's own Random (its seed)
                        java.lang.reflect.Field rf = Names.field(Entity.class, "random");
                        rf.setAccessible(true);
                        java.lang.reflect.Field sf = java.util.Random.class.getDeclaredField("seed");
                        sf.setAccessible(true);
                        es.append(" l:").append(((java.util.concurrent.atomic.AtomicLong) sf.get(rf.get(e))).get());
                    }
                    lines.add(es.toString());
                    if (scn == null || scn.enbt()) EnbtProbe.record(lines, "enbt", i, e);
                }
            }
            if (EnbtProbe.pnbt(scn)) {
                // every player's save data hash after the tick (`pnbt`), in the world's entity order
                for (Object o : world.entities) if (o instanceof ServerPlayerEntity) EnbtProbe.recordPlayer(lines, "pnbt", i, (Entity) o);
            }
            lines.add("pstate i:" + i + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.x)) + " d:"
                    + Long.toHexString(Double.doubleToRawLongBits(p.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.z))
                    + " f:" + Integer.toHexString(Float.floatToRawIntBits(p.yaw)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(p.pitch))
                    + " i:" + p.pendingChunks.size()
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.velocityX)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.velocityY))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(p.velocityZ)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(p.fallDistance))
                    + " z:" + (p.onGround ? 1 : 0) + " f:" + Integer.toHexString(Float.floatToRawIntBits(p.getHealth()))
                    + " i:" + ((net.minecraft.entity.living.player.HungerManager) hunger.get(p)).getFoodLevel() + " f:" + Integer.toHexString(Float.floatToRawIntBits(((net.minecraft.entity.living.player.HungerManager) hunger.get(p)).getSaturationLevel()))
                    + " f:" + Integer.toHexString(Float.floatToRawIntBits(((Float) exhaustion.get(hunger.get(p))).floatValue())));
            if (diag) IoDiag.record(world, lines, i);
        }
        if (gate) System.setProperty("oracle.iogate", "open:end"); // the shutdown's saves run as the original's
        // the first player's save data (AlphaWorldStorage.savePlayerData: writeNbtWithoutId; random UUIDs zeroed)
        net.minecraft.nbt.NbtCompound pc = new net.minecraft.nbt.NbtCompound();
        p.writeNbtWithoutId(pc);
        EntityNbtProbe.zeroUuids(pc);
        java.io.ByteArrayOutputStream pb = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(pc, new DataOutputStream(pb));
        lines.add("playernbt " + ServerProbe.hex(pb.toByteArray()));
        return lines;
    }
}
