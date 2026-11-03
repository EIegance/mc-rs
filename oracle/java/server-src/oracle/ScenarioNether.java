package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.MathHelper;

/**
 * Base of the Nether scenarios of D158 (ghasts, magma cubes, blazes, fortress spawning, entities through portals): the
 * {@link ScenarioPortal} journey (an obsidian frame lit with flint and steel at tick 5, the walk into it, the arrival after
 * about 98 ticks), then the client stands for 16 ticks after the arrival, walks 3 blocks away from the portal (12 ticks) and
 * stands for the rest of the run. Subclass hooks: {@link #netherPrep} (tick 60, edits to the Nether before the arrival: boxes
 * of blocks as {@code nfill}), {@link #netherTick} (every tick from the arrival on: {@code since} is the ticks since the
 * arrival; the helpers {@link #nspawn}, {@link #nheld}, {@link #nsetb} record what they do).
 *
 * <p>Records: as ScenarioPortal ({@code netherrandom}, {@code ntickstate}, {@code ntickorder}, {@code nunloadq},
 * {@code nestate}, {@code clientpkt}, {@code setb}, {@code nfill}), plus {@code nmob i:tick i:kind d:x d:y d:z f:yaw i:init
 * i:size} (a mob made in the Nether; init 1: {@code initialize(null)} was called; size: a slime's size or -1),
 * {@code nheld i:tick i:slot i:id i:count i:damage} (a stack given to the player), {@code nsetb i:tick x y z id meta flags}
 * (a block set in the Nether).
 */
class ScenarioNether extends ScenarioPortal {
    ScenarioNether() {
        spawnPig = false;
    }

    /** The client's view (NaN: the server's): a scenario that turns the client sets these. */
    float lookYaw = Float.NaN, lookPitch = Float.NaN;

    /** The client's packet of this tick: it walks (dx, dz) from where the server has it, looking where {@code lookYaw} /
     * {@code lookPitch} say. */
    void stepLook(Ctx c, double dx, double dz, boolean ground) throws Exception {
        float yaw = Float.isNaN(lookYaw) ? c.p.yaw : lookYaw;
        float pitch = Float.isNaN(lookPitch) ? c.p.pitch : lookPitch;
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x + dx, c.p.y, c.p.y + 1.62, c.p.z + dz, yaw, pitch, ground));
    }

    /** Turns the client towards the middle of an entity. */
    void lookAt(Ctx c, net.minecraft.entity.Entity e) {
        double dx = e.x - c.p.x, dy = (e.y + e.height / 2.0F) - (c.p.y + 1.62), dz = e.z - c.p.z;
        lookYaw = (float) (-Math.atan2(dx, dz) * 180.0 / Math.PI);
        lookPitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
    }

    /** The Nether spawner's chunk map is recorded after every tick ({@code nspawnorder i:tick (i:x i:z i:identityHash)*}, as for
     * "nightspawn"): a subclass whose Nether spawns mobs sets this. */
    boolean recordSpawnOrder = false;

    void spawnOrder(Ctx c, int tick) throws Exception {
        java.lang.reflect.Field nsF = Names.field(net.minecraft.server.world.ServerWorld.class, "naturalSpawner");
        nsF.setAccessible(true);
        java.lang.reflect.Field mapF = Names.field(net.minecraft.world.NaturalSpawner.class, "mobSpawningChunks");
        mapF.setAccessible(true);
        StringBuilder so = new StringBuilder("nspawnorder i:" + tick);
        for (Object o : ((java.util.Map<?, ?>) mapF.get(nsF.get(c.server.worlds[1]))).keySet()) {
            net.minecraft.util.math.ChunkPos cp = (net.minecraft.util.math.ChunkPos) o;
            so.append(" i:").append(cp.x).append(" i:").append(cp.z).append(" i:").append(System.identityHashCode(cp));
        }
        c.lines.add(so.toString());
    }

    /** The gamerule doMobSpawning set (all worlds share it), recorded as {@code ngamerule i:tick z:value}. */
    void mobSpawning(Ctx c, boolean on) {
        c.world.getGameRules().set("doMobSpawning", on ? "true" : "false");
        c.lines.add("ngamerule i:" + c.i + " z:" + (on ? 1 : 0));
    }

    int dumpMobId = -1, dumpMobFrom = 0, dumpMobTo = 0;

    void dumpMob(Ctx c, int t) throws Exception {
        if (dumpMobId < 0 || t < dumpMobFrom || t > dumpMobTo) return;
        for (Object o : c.server.worlds[1].entities) {
            net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
            if (e.networkId != dumpMobId) continue;
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) e;
            net.minecraft.entity.ai.pathing.PathNavigation nav = m.getNavigation();
            java.lang.reflect.Field pf = Names.field(net.minecraft.entity.ai.pathing.PathNavigation.class, "path");
            pf.setAccessible(true);
            Object path = pf.get(nav);
            StringBuilder sb = new StringBuilder("nnav i:" + t + " i:" + dumpMobId);
            if (path == null) {
                sb.append(" i:-1");
            } else {
                java.lang.reflect.Field nf = Names.field(net.minecraft.entity.ai.pathing.Path.class, "nodes");
                java.lang.reflect.Field cf = Names.field(net.minecraft.entity.ai.pathing.Path.class, "currentIndex");
                java.lang.reflect.Field lf = Names.field(net.minecraft.entity.ai.pathing.Path.class, "length");
                nf.setAccessible(true);
                cf.setAccessible(true);
                lf.setAccessible(true);
                sb.append(" i:").append(cf.getInt(path)).append(" i:").append(lf.getInt(path));
                for (net.minecraft.entity.ai.pathing.PathNode n : (net.minecraft.entity.ai.pathing.PathNode[]) nf.get(path)) sb.append(" i:").append(n.x).append(" i:").append(n.y).append(" i:").append(n.z);
            }
            net.minecraft.entity.ai.control.MovementControl mc = m.getMovementControl();
            for (String fn : new String[]{"x", "y", "z", "speed"}) {
                java.lang.reflect.Field f = Names.field(net.minecraft.entity.ai.control.MovementControl.class, fn);
                f.setAccessible(true);
                sb.append(" d:").append(d(f.getDouble(mc)));
            }
            java.lang.reflect.Field mvf = Names.field(net.minecraft.entity.ai.control.MovementControl.class, "moving");
            mvf.setAccessible(true);
            sb.append(" i:").append(mvf.getBoolean(mc) ? 1 : 0);
            sb.append(" f:").append(f(m.yaw)).append(" d:").append(d(m.x)).append(" d:").append(d(m.z)).append(" i:").append(m.onGround ? 1 : 0);
            c.lines.add(sb.toString());
        }
    }

    /** Ticks after which the Nether's pending scheduled ticks are dumped, in their order (a debugging record). */
    int[] dumpTicks = {};

    void dumpPending(Ctx c, int tick) throws Exception {
        java.lang.reflect.Field pf = Names.field(ServerWorld.class, "scheduledTicksInOrder");
        pf.setAccessible(true);
        Class<?> st = net.minecraft.server.world.ScheduledTick.class;
        java.lang.reflect.Field fx = Names.field(st, "x"), fy = Names.field(st, "y"), fz = Names.field(st, "z"), fb = Names.field(st, "block"), ft = Names.field(st, "time"), fp = Names.field(st, "priority");
        StringBuilder sb = new StringBuilder("npending i:" + tick);
        for (Object o : (java.util.Set<?>) pf.get(c.server.worlds[1])) {
            sb.append(" i:").append(fx.getInt(o)).append(" i:").append(fy.getInt(o)).append(" i:").append(fz.getInt(o)).append(" i:").append(fb.getInt(o)).append(" l:").append(ft.getLong(o)).append(" i:").append(fp.getInt(o));
        }
        c.lines.add(sb.toString());
    }

    /** Ticks after which the Nether's blocks, metadata and block light around the player are dumped ({@code ndump}, as in
     * ScenarioPortal), {@code dumpRadius} chunks each way (a debugging record). */
    int[] dumpBlocks = {};
    int dumpRadius = 2;

    int dumpCx = Integer.MIN_VALUE, dumpCz = 0;

    void dumpAround(Ctx c, int t) {
        ServerWorld nw = c.server.worlds[1];
        int pcx = MathHelper.floor(c.p.x) >> 4, pcz = MathHelper.floor(c.p.z) >> 4;
        if (dumpCx != Integer.MIN_VALUE) {
            pcx = dumpCx;
            pcz = dumpCz;
        }
        for (int cx = pcx - dumpRadius; cx <= pcx + dumpRadius; cx++)
            for (int cz = pcz - dumpRadius; cz <= pcz + dumpRadius; cz++) {
                StringBuilder b = new StringBuilder(), m = new StringBuilder(), l = new StringBuilder();
                for (int x = 0; x < 16; x++)
                    for (int z = 0; z < 16; z++)
                        for (int y = 0; y < 128; y++) {
                            int wx = cx * 16 + x, wz = cz * 16 + z;
                            int id = nw.getBlock(wx, y, wz) & 255;
                            b.append(Character.forDigit(id >> 4, 16)).append(Character.forDigit(id & 15, 16));
                            m.append(Character.forDigit(nw.getBlockMetadata(wx, y, wz) & 15, 16));
                            l.append(Character.forDigit(nw.getLight(net.minecraft.world.LightType.BLOCK, wx, y, wz) & 15, 16));
                        }
                c.lines.add("ndump i:" + t + " i:" + cx + " i:" + cz + " x:" + b + " x:" + m + " x:" + l);
            }
    }

    /** Ticks of walking away from the portal (0.25 a tick) from 16 ticks after the arrival (subclass hook). */
    int walkTicks = 12;

    /** The offset from the player, {@code ahead} blocks away from the portal and {@code side} blocks to the side. */
    double offX(double ahead, double side) {
        double fx = Math.signum(awayX), fz = Math.signum(awayZ);
        return fx * ahead + Math.abs(fz) * side;
    }

    double offZ(double ahead, double side) {
        double fx = Math.signum(awayX), fz = Math.signum(awayZ);
        return fz * ahead + Math.abs(fx) * side;
    }

    /** Records what is added to the Nether ({@code nadd i:tick i:networkId}), in order: the Nether's own list. */
    static final class NetherAdds implements net.minecraft.world.WorldEventListener {
        final java.util.List<String> lines;
        final int[] tick;

        NetherAdds(java.util.List<String> lines, int[] tick) {
            this.lines = lines;
            this.tick = tick;
        }

        @Override public void notifyEntityAdded(net.minecraft.entity.Entity e) {
            lines.add("nadd i:" + tick[0] + " i:" + e.networkId);
        }
        @Override public void notifyBlockChanged(int x, int y, int z) {}
        @Override public void notifyLightChanged(int x, int y, int z) {}
        @Override public void notifyRegionChanged(int a, int b, int c, int d, int e, int f) {}
        @Override public void playSound(String n, double x, double y, double z, float v, float p) {}
        @Override public void playSound(net.minecraft.entity.living.player.PlayerEntity s, String n, double x, double y, double z, float v, float p) {}
        @Override public void addParticle(String t, double x, double y, double z, double a, double b, double c) {}
        @Override public void notifyEntityRemoved(net.minecraft.entity.Entity e) {}
        @Override public void playRecordMusic(String r, int x, int y, int z) {}
        @Override public void doGlobalEvent(int t, int x, int y, int z, int d) {}
        @Override public void doEvent(net.minecraft.entity.living.player.PlayerEntity s, int t, int x, int y, int z, int d) {}
        @Override public void updateBlockMiningProgress(int id, int x, int y, int z, int p) {}
    }

    /** Called every tick from the arrival on (not on the arrival tick itself), before the client's packet of the tick. */
    void netherTick(Ctx c, int since) throws Exception {
    }

    /** A mob of an entity id made in the Nether, recorded as {@code nmob}; returns its network id. */
    int nspawn(Ctx c, int kind, double x, double y, double z, float yaw, boolean init, int size) throws Exception {
        ServerWorld nw = c.server.worlds[1];
        net.minecraft.entity.Entity e = net.minecraft.entity.Entities.create(kind, nw);
        if (size >= 0) {
            java.lang.reflect.Method setSize = Names.method(net.minecraft.entity.living.mob.monster.SlimeEntity.class, "setSize", int.class);
            setSize.setAccessible(true);
            setSize.invoke(e, size);
        }
        e.setPositionAndAngles(x, y, z, yaw, 0.0F);
        if (init) ((net.minecraft.entity.living.mob.MobEntity) e).initialize(null);
        nw.addEntity(e);
        c.lines.add("nmob i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " i:" + (init ? 1 : 0) + " i:" + size);
        return e.networkId;
    }

    /** A stack put into a hotbar slot of the player, recorded as {@code nheld}. */
    void nheld(Ctx c, int slot, int id, int count, int damage) {
        c.p.inventory.items[slot] = new ItemStack(id, count, damage);
        c.lines.add("nheld i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage);
    }

    /** A block set in the Nether (flags 3), recorded as {@code nsetb}. */
    void nsetb(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.server.worlds[1].setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("nsetb i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    /** The entity with a network id in the Nether, or null. */
    net.minecraft.entity.Entity nentity(Ctx c, int networkId) {
        for (Object o : c.server.worlds[1].entities) {
            if (((net.minecraft.entity.Entity) o).networkId == networkId) return (net.minecraft.entity.Entity) o;
        }
        return null;
    }

    void before(Ctx c) throws Exception {
        // ChunkIo.waitUntilFinished() opens the probe's IO gate (PlayerProbe.drainIo) and leaves it open for the tick: the File IO
        // Thread then writes the queued saves while the server thread works, and the identity-hash order of the ticking set depends
        // on the machine's load (see ScenarioBoatride.before). The gate is closed again after the tick's setup, as ScenarioDims.before does.
        String gate = System.getProperty("oracle.iogate");
        beforeInner(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
    }

    void beforeInner(Ctx c) throws Exception {
        int i = c.i;
        // (see ScenarioPortal.before: the File IO thread's queue is emptied before every tick; the call stays for the
        // kept goldens' identity-hash stream - it loads ChunkIo on this thread at tick 1)
        net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE.waitUntilFinished();
        if (i == 1) {
            ServerWorld nw = c.server.worlds[1];
            fRandom = Names.field(net.minecraft.world.World.class, "random");
            fRandom.setAccessible(true);
            fSeed = java.util.Random.class.getDeclaredField("seed");
            fSeed.setAccessible(true);
            fPending = Names.field(ServerWorld.class, "scheduledTicksInOrder");
            fPending.setAccessible(true);
            fLcg = Names.field(net.minecraft.world.World.class, "randomTickLCG");
            fLcg.setAccessible(true);
            fTicking = Names.field(net.minecraft.world.World.class, "tickingChunks");
            fTicking.setAccessible(true);
            ((java.util.Random) fRandom.get(nw)).setSeed(77L);
            c.lines.add("netherrandom l:77");
            fLcg.setInt(nw, ServerProbe.TICK_LCG);
            java.lang.reflect.Field cool = Names.field(net.minecraft.world.World.class, "ambientSoundCooldown");
            cool.setAccessible(true);
            cool.setInt(nw, ServerProbe.TICK_SOUND_COOLDOWN);
            @SuppressWarnings("unchecked")
            java.util.List<Object> listeners = (java.util.List<Object>) Names.field(net.minecraft.world.World.class, "eventListeners").get(nw);
            listeners.add(new ServerProbe.ItemPinner());
            listeners.add(new PlayerProbe.AttrRecorder(c.lines, c.conn.tick));
            listeners.add(new NetherAdds(c.lines, c.conn.tick));
            try {
                java.lang.reflect.Field itemRandom = Names.field(net.minecraft.item.Item.class, "random");
                itemRandom.setAccessible(true);
                itemRandom.set(null, new java.util.Random(145));
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            c.lines.add("itemrandom l:145");
        } else {
            recordNether(c, i - 1);
            if (recordSpawnOrder) spawnOrder(c, i - 1);
            for (int d : dumpTicks) if (d == i - 1) dumpPending(c, i - 1);
            dumpMob(c, i - 1);
            for (int d : dumpBlocks) if (d == i - 1) dumpAround(c, i - 1);
        }
        if (i == 1) {
            standStill(c);
            return;
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            cx = px;
            cz = pz + 3;
            fill(c, cx - 4, py - 3, cz - 3, cx + 5, py + 8, cz + 3, 0);
            fill(c, cx - 4, py - 3, cz - 3, cx + 5, py - 1, cz + 3, 1);
            fill(c, cx, py - 1, cz, cx + 1, py - 1, cz, 49);
            fill(c, cx - 1, py, cz, cx - 1, py + 2, cz, 49);
            fill(c, cx + 2, py, cz, cx + 2, py + 2, cz, 49);
            fill(c, cx, py + 3, cz, cx + 1, py + 3, cz, 49);
            c.p.inventory.items[0] = new ItemStack(259, 1, 0);
            c.lines.add("held i:2 i:259 i:1 i:0");
            c.p.inventory.items[1] = new ItemStack(276, 1, 0);
        }
        if (i == 5) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(cx, py - 1, cz, 1, 259, 1, 0, 0.5F, 1.0F, 0.5F));
        if (i == 60) netherPrep(c, MathHelper.floor(c.p.x / 8.0), MathHelper.floor(c.p.z / 8.0));
        int dim = c.p.dimension;
        if (dim != lastDim) {
            lastDim = dim;
            phaseStart = i;
            if (dim == -1) {
                arrival = i;
                phase = 1;
            } else {
                phase = 6;
            }
            step(c, 0, 0, false);
            return;
        }
        double dx = 0, dz = 0;
        if (phase == 0) {
            if (i >= 8 && i < 20) dz = 0.25;
        } else if (phase >= 1 && phase <= 3) {
            int since = i - arrival;
            if (since == 8) computeAway(c);
            if (since >= 16 && since < 16 + walkTicks) {
                dx = awayX;
                dz = awayZ;
            }
            netherTick(c, since);
        }
        stepLook(c, dx, dz, true);
    }
}
