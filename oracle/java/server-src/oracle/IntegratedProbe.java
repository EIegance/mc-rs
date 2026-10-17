package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.lang.reflect.Field;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.TreeSet;

import net.minecraft.client.Minecraft;
import net.minecraft.client.Session;
import net.minecraft.client.options.GameOptions;
import net.minecraft.entity.Entity;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.network.LocalConnection;
import net.minecraft.network.PacketHandler;
import net.minecraft.network.packet.Packet;
import net.minecraft.server.integrated.IntegratedServer;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.world.WorldData;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.gen.WorldGeneratorType;
import net.minecraft.world.storage.AnvilWorldStorageSource;
import net.minecraft.world.storage.WorldStorage;

/**
 * Suites worldintegrated* (variant words "cheats", "locked", "hard", "load", "lan", "queue"): the ORIGINAL {@code IntegratedServer} (client jar: it is not in
 * the server jar) on a {@code Minecraft} instance made without a constructor ({@code Unsafe.allocateInstance}: gameDir, session and
 * options set by reflection), started the way {@code Minecraft.startGame} does (level.dat from the settings, then
 * {@code new IntegratedServer}, {@code init()}), ticked directly (no run loop thread: one {@code IntegratedServer.tick()} per step)
 * with a recording {@link LocalConnection} as the client, bound through {@code IntegratedConnectionListener.setConnection}: the login
 * happens inside tick 1's connection phase, packets sent by the server are recorded when they are handed over ({@code accept}), and the
 * client's packets are sent between ticks. What the golden holds (the port's test reads the script from it):
 * <pre>
 *   header:  viewdist, worldrandom, circwarm, seedwarm, nextid, trackcap (as the PlayerProbe suites)
 *   rules:   rules i:tick ...   canlogin u:name (u:reason | none)   cmd u:name ...   (the integrated server's flags and registry)
 *   script:  clientpkt i:tick x:bytes   cpause i:doneTicks i:pausedSteps   cstop i:doneTicks i:variant   (what the client did)
 *   per tick (the server ticked): sent / sentx, tickstate, tickorder, estate, pstate
 *   lan:     ping u:metadata u:motd (u:port | none) (LanServerPinger's static helpers), lanpublish i:tick i:mode z:cheats (the Open to LAN
 *            screen's click: {@code publish(mode, cheats)} between ticks), lan i:tick z:published i:pmDefaultMode z:pmAllowCommands z:isOp(other)
 *   files:   leveldat1 i:tick x:bytes (after the pause save), playerdat1, leveldat x:bytes, playerdat x:bytes (after shutdown())
 * </pre>
 */
final class IntegratedProbe {
    private IntegratedProbe() {}

    /** The main thread's identity-hash stream position (informational: the golden is not compared with the dedicated suites'). */
    static long draw;

    public static void main(String[] args) {
        try {
            for (int i = Integer.getInteger("oracle.hashperturb", 0); i > 0; i--) System.identityHashCode(new Object());
            if (System.getProperty("oracle.noalign") == null && !System.getProperty("os.name").startsWith("Windows")) {
                draw = identityDraw(); // as ServerProbe.main (D220): the draw the Windows JDK makes and this one does not
            }
            System.setProperty("oracle.entityClass", Entity.class.getName());
            run(args);
            System.exit(0); // the File IO Thread and the logger's threads are not daemons
        } catch (Throwable t) {
            t.printStackTrace();
            System.exit(1);
        }
    }

    /** Draws one identity hash on this thread and returns its index in the main thread's stream (see {@code ServerProbe.identityDraw}). */
    static long identityDraw() {
        int h = System.identityHashCode(new Object());
        int x = 1422014746, y = 842502087, z = 0x8767, w = 273326509;
        for (long i = 0; i < (1L << 28); i++) {
            int t = x;
            t ^= t << 11;
            x = y;
            y = z;
            z = w;
            w = (w ^ (w >>> 19)) ^ (t ^ (t >>> 8));
            int v = w & 0x7FFFFFFF;
            if ((v == 0 ? 0xBAD : v) == h) return i;
        }
        return -1;
    }

    // ------------------------------------------------------------------------------------------------ the client's end

    /** The client's end of the local connection: records every packet the server hands over, at the server tick it is sent in. */
    static final class Client extends LocalConnection {
        final List<String> lines;
        final IntegratedServer server;
        final Field ticks;
        /** The tick the packets are attributed to while the probe itself acts between ticks (0: the server's current tick). */
        int label;

        Client(net.minecraft.util.Logger logger, List<String> lines, IntegratedServer server) throws Exception {
            super(logger, new PacketHandler() {
                @Override public boolean isServer() { return false; }
            });
            this.lines = lines;
            this.server = server;
            this.ticks = Names.field(net.minecraft.server.MinecraftServer.class, "ticks");
        }

        int serverTicks() {
            try {
                return ticks.getInt(server);
            } catch (IllegalAccessException e) {
                throw new RuntimeException(e);
            }
        }

        @Override public void accept(Packet p) {
            try {
                ByteArrayOutputStream bo = new ByteArrayOutputStream();
                p.write(new DataOutputStream(bo));
                byte[] b = bo.toByteArray();
                long h = 0xcbf29ce484222325L;
                for (byte x : b) h = (h ^ (x & 255)) * 0x100000001b3L;
                int t = label != 0 ? label : serverTicks();
                lines.add("sent i:" + t + " i:" + p.getId() + " i:" + b.length + " l:" + h);
                if (b.length <= 300) lines.add("sentx i:" + t + " i:" + p.getId() + " " + ServerProbe.hex(b));
            } catch (java.io.IOException e) {
                throw new RuntimeException(e);
            }
        }
    }

    /**
     * An IntegratedServer that installs the probe's world listeners (ItemPinner, AttrRecorder) before {@code prepareWorlds()} loads the
     * spawn area: the entities a saved world brings with its chunks are pinned and recorded like the ones made later (the first session
     * of a run generates its world before the listeners exist, and removes its entities).
     */
    static final class ProbeServer extends IntegratedServer {
        final List<String> allLines;
        final int[] tick;
        boolean installed;

        ProbeServer(Minecraft mc, String save, String name, WorldSettings settings, List<String> allLines, int[] tick) {
            super(mc, save, name, settings);
            this.allLines = allLines;
            this.tick = tick;
        }

        @SuppressWarnings("unchecked")
        @Override public void prepareWorlds() {
            try {
                net.minecraft.server.world.ServerWorld[] ws = (net.minecraft.server.world.ServerWorld[]) Names.field(net.minecraft.server.MinecraftServer.class, "worlds").get(this);
                List<Object> listeners = (List<Object>) Names.field(net.minecraft.world.World.class, "eventListeners").get(ws[0]);
                ServerProbe.ItemPinner.serial = 0;
                ServerProbe.ItemPinner.tntSerial = 0;
                listeners.add(new ServerProbe.ItemPinner());
                listeners.add(new PlayerProbe.AttrRecorder(allLines, tick));
                installed = true;
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            super.prepareWorlds();
        }
    }

    /**
     * The "lan" variant's server: {@code IntegratedServer.publish} without its sockets. The original opens a {@code ListenThread} on the
     * port {@code HttpUtil.getLocalPort()} found free and starts a {@code LanServerPinger} that multicasts to 224.0.2.60:4445; neither
     * can be a golden (a random port, the network), so this keeps the rest of the method (the published flag, the player manager's
     * game mode and cheats for the players who join) and answers a fixed port. The command's own text is the original's.
     */
    static final class LanServer extends IntegratedServer {
        LanServer(Minecraft mc, String save, String name, WorldSettings settings) {
            super(mc, save, name, settings);
        }

        @Override public String publish(WorldSettings.GameMode defaultGameMode, boolean allowCommands) {
            try {
                Names.field(IntegratedServer.class, "published").setBoolean(this, true);
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            this.getPlayerManager().setDefaultGameMode(defaultGameMode);
            this.getPlayerManager().setAllowCommands(allowCommands);
            return "25999";
        }
    }

    /** {@code ping}: what the pinger sends and the detector parses, by the original's static helpers. */
    static void ping(List<String> lines) {
        String[] metadata = {
            net.minecraft.server.integrated.LanServerPinger.getMetadata("probe - world", "25999"),
            net.minecraft.server.integrated.LanServerPinger.getMetadata("", ""),
            "[MOTD]a[/MOTD][AD]1[/AD]",
            "[MOTD]a[/MOTD][AD]1[/AD][AD]2[/AD]",
            "[AD]7[/AD][MOTD]a[/MOTD][AD]1[/AD]",
            "[MOTD]a[/MOTD][MOTD]b[/MOTD][AD]1[/AD]",
            "[MOTD]a[/MOTD][AD]1",
            "[MOTD]a[/MOTD]1[/AD]",
            "[MOTD]open",
            "[/MOTD][MOTD]x",
            "[MOTD][/MOTD][AD][/AD]",
            "hello",
        };
        for (String m : metadata) {
            String port = net.minecraft.server.integrated.LanServerPinger.parsePort(m);
            lines.add("ping " + u(m) + " " + u(net.minecraft.server.integrated.LanServerPinger.parseMotd(m)) + " " + (port == null ? "none" : u(port)));
        }
    }

    /** {@code lan}: the published flag and what the player manager keeps for the players who join. */
    static void lanState(List<String> lines, IntegratedServer server, int tick) throws Exception {
        net.minecraft.server.PlayerManager pm = server.getPlayerManager();
        Object mode = Names.field(net.minecraft.server.PlayerManager.class, "defaultGameMode").get(pm);
        lines.add("lan i:" + tick + " z:" + (server.isPublished() ? 1 : 0) + " i:" + (mode == null ? -1 : ((WorldSettings.GameMode) mode).getId())
                + " z:" + (Names.field(net.minecraft.server.PlayerManager.class, "allowCommands").getBoolean(pm) ? 1 : 0) + " z:" + (pm.isOp("other") ? 1 : 0));
    }

    // ------------------------------------------------------------------------------------------------ helpers

    static String u(String s) {
        StringBuilder sb = new StringBuilder("u:");
        for (int i = 0; i < s.length(); i++) sb.append(String.format("%04x", (int) s.charAt(i)));
        return sb.toString();
    }

    static String d(double v) {
        return "d:" + Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return "f:" + Integer.toHexString(Float.floatToRawIntBits(v));
    }

    static byte[] bytes(NbtCompound c) throws java.io.IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        NbtIo.write(c, new DataOutputStream(b));
        return b.toByteArray();
    }

    /** What the client sends: the packet is handed to the server's connection, recorded for the port's test. */
    static void send(Client client, List<String> lines, int tick, Packet pk) throws Exception {
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        bo.write(pk.getId());
        pk.write(new DataOutputStream(bo));
        lines.add("clientpkt i:" + tick + " " + ServerProbe.hex(bo.toByteArray()));
        client.send(pk);
    }

    static Packet moveOnGround() throws Exception {
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        new DataOutputStream(bo).writeBoolean(true);
        Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
        mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        return mv;
    }

    /** level.dat / players/probe.dat as the port reads them: the Data compound without LastPlayed, UUIDs zeroed, modifiers sorted. */
    static String levelDat(File dir) throws Exception {
        NbtCompound root;
        try (InputStream is = new FileInputStream(new File(dir, "level.dat"))) {
            root = NbtIo.readCompressed(is);
        }
        NbtCompound data = root.getCompound("Data");
        data.remove("LastPlayed");
        if (data.contains("Player")) {
            NbtCompound pl = data.getCompound("Player");
            EntityNbtProbe.zeroUuids(pl);
            EnbtProbe.canon(pl);
        }
        return ServerProbe.hex(bytes(data));
    }

    static String playerDat(File dir, String name) throws Exception {
        File f = new File(new File(dir, "players"), name + ".dat");
        if (!f.exists()) return "none";
        NbtCompound c;
        try (InputStream is = new FileInputStream(f)) {
            c = NbtIo.readCompressed(is);
        }
        EntityNbtProbe.zeroUuids(c);
        EnbtProbe.canon(c);
        return ServerProbe.hex(bytes(c));
    }

    /** Calls a no-argument method of IntegratedServer by its named name (init, tick, shutdown and stop are protected in the original jar). */
    static Object call(IntegratedServer server, String named) throws Exception {
        return Names.method(IntegratedServer.class, named).invoke(server);
    }

    /** PlayerManager.viewDistance (a protected field in the original jar). */
    static int viewDistance(IntegratedServer server) throws Exception {
        return Names.field(net.minecraft.server.PlayerManager.class, "viewDistance").getInt(server.getPlayerManager());
    }

    static boolean running(IntegratedServer server) throws Exception {
        return Names.field(net.minecraft.server.MinecraftServer.class, "running").getBoolean(server);
    }

    /** The integrated server's flags and the worlds' difficulty / spawn flags at this moment. */
    static void rules(List<String> lines, IntegratedServer server, int tick) throws Exception {
        net.minecraft.server.PlayerManager pm = server.getPlayerManager();
        StringBuilder sb = new StringBuilder("rules i:" + tick);
        sb.append(" z:").append(server.isDedicated() ? 1 : 0).append(" z:").append(server.isSingleplayer() ? 1 : 0);
        sb.append(" i:").append(viewDistance(server)).append(" i:").append(Names.field(net.minecraft.server.PlayerManager.class, "maxPlayerCount").getInt(pm)).append(" i:").append(server.getOpPermissionLevel());
        sb.append(" z:").append(server.areCommandBlocksEnabled() ? 1 : 0).append(" z:").append(server.isPvpEnabled() ? 1 : 0)
                .append(" z:").append(server.isFlightEnabled() ? 1 : 0);
        sb.append(" i:").append(server.worlds[0].getData().getDefaultGamemode().getId());
        sb.append(" z:").append(pm.isOp("probe") ? 1 : 0).append(" z:").append(pm.isOp("other") ? 1 : 0);
        for (int i = 0; i < 3; i++) {
            ServerWorld w = server.worlds[i];
            sb.append(" i:").append(w.difficulty).append(" z:").append(Names.field(net.minecraft.world.World.class, "spawnMonsters").getBoolean(w) ? 1 : 0)
                    .append(" z:").append(Names.field(net.minecraft.world.World.class, "spawnAnimals").getBoolean(w) ? 1 : 0);
        }
        lines.add(sb.toString());
        for (String n : new String[]{"probe", "PROBE", "other"}) {
            String r = pm.canLogin(new InetSocketAddress("127.0.0.1", 9), n);
            lines.add("canlogin " + u(n) + " " + (r == null ? "none" : u(r)));
        }
    }

    static void commands(List<String> lines, IntegratedServer server) {
        Map<String, ?> cmds = ((net.minecraft.server.command.handler.CommandRegistry) server.getCommandHandler()).getCommands();
        for (String n : new TreeSet<String>(cmds.keySet())) lines.add("cmd " + u(n));
    }

    // ------------------------------------------------------------------------------------------------ the scenario

    /** What the sessions of one run share. */
    static final class Env {
        File work;
        List<String> lines = new ArrayList<String>();
        Minecraft mc;
        boolean locked, hard, load, lan, queue;
    }

    /** A line list whose lines get a prefix (the second session's records: bsent, btickstate ...). */
    static final class Prefixed extends ArrayList<String> {
        final List<String> base;
        final String pre;

        Prefixed(List<String> base, String pre) {
            this.base = base;
            this.pre = pre;
        }

        @Override public boolean add(String s) {
            return base.add(pre + s);
        }
    }

    static void run(String[] args) throws Exception {
        File out = new File(args[0]).getAbsoluteFile();
        String variant = args.length > 1 ? args[1] : "cheats";
        Env e = new Env();
        e.locked = variant.equals("locked");
        e.hard = variant.equals("hard");
        e.load = variant.equals("load");
        e.lan = variant.equals("lan");
        e.queue = variant.equals("queue");
        net.minecraft.stat.Stats.init(); // first statement of MinecraftServer.main (static-init order)
        e.work = new File("").getAbsoluteFile();
        File work = e.work;
        List<String> lines = e.lines;

        sun.misc.Unsafe unsafe;
        {
            Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
            uf.setAccessible(true);
            unsafe = (sun.misc.Unsafe) uf.get(null);
        }
        Minecraft mc = (Minecraft) unsafe.allocateInstance(Minecraft.class);
        Names.field(Minecraft.class, "gameDir").set(mc, work);
        Names.field(Minecraft.class, "session").set(mc, new Session("probe", "token"));
        GameOptions options = (GameOptions) unsafe.allocateInstance(GameOptions.class);
        options.difficulty = 2;
        mc.options = options;
        Names.field(Minecraft.class, "INSTANCE").set(null, mc);
        e.mc = mc;
        lines.add("idraw l:" + draw);
        if (e.lan) ping(lines);
        session(e, "", false);
        if (e.load) {
            // the owner logs in from level.dat's Player compound, not from players/probe.dat: the file goes before the world is opened again
            File pf = new File(new File(new File(new File(work, "saves"), "world"), "players"), "probe.dat");
            lines.add("playerfile z:" + (pf.exists() ? 1 : 0));
            pf.delete();
            session(e, "b", true);
        }
        try (Writer w = new java.io.BufferedWriter(new OutputStreamWriter(new FileOutputStream(out), "UTF-8"))) {
            for (String l : lines) w.write(l + "\n");
        }
    }

    /**
     * One run of an integrated server on the world folder: Minecraft.startGame (level.dat from the settings for a new world, the loaded
     * data's settings for a world that exists), new IntegratedServer, init(), the client's script, and the run loop's finally. The second
     * session of a "load" run opens what the first one saved: its records carry the prefix b.
     */
    static void session(Env env, String pre, boolean second) throws Exception {
        boolean locked = env.locked, hard = env.hard, load = env.load, lan = env.lan, queue = env.queue;
        File work = env.work;
        Minecraft mc = env.mc;
        List<String> allLines = env.lines;
        List<String> lines = new Prefixed(allLines, pre);
        int[] tick = {0};

        // ---- Minecraft.startGame: level.dat from the settings, then the integrated server
        AnvilWorldStorageSource source = new AnvilWorldStorageSource(new File(work, "saves"));
        WorldStorage storage = source.get("world", false);
        WorldData data = storage.loadData();
        WorldSettings settings;
        if (data == null) {
            settings = new WorldSettings(3L, WorldSettings.GameMode.SURVIVAL, true, hard, WorldGeneratorType.DEFAULT);
            if (!locked && !queue) settings.enableCommands();
            data = new WorldData(settings, "world");
            // natural spawning stays out of the scenario (what the other suites' server.properties and standStill do)
            data.getGameRules().set("doMobSpawning", "false");
            storage.saveData(data);
        } else {
            settings = new WorldSettings(data);
        }

        // a loaded world's entities are made in init(): their Randoms are seeded from a counter that starts at 0 in the port's new process
        if (second) {
            ServerProbe.resetEntityRandoms();
            Names.field(Entity.class, "nextNetworkId").setInt(null, 0); // (the port's World starts counting at 0)
        }
        IntegratedServer server = second ? new ProbeServer(mc, "world", "world", settings, allLines, tick)
                : lan ? new LanServer(mc, "world", "world", settings) : new IntegratedServer(mc, "world", "world", settings);
        if (!(Boolean) call(server, "init")) throw new IllegalStateException("integrated server init failed");
        File worldDir = new File(new File(work, "saves"), "world");
        ServerWorld world = server.worlds[0];
        lines.add("viewdist i:" + viewDistance(server));
        if (!second) {
            ServerProbe.generationState(world, lines);
        } else {
            // a loaded world: nothing generated, World.random is the unseeded new Random(): pinned; no entity may have come with the chunks
            ((java.util.Random) Names.field(net.minecraft.world.World.class, "random").get(world)).setSeed(0x1234ABCDL);
            lines.add("worldpin l:" + 0x1234ABCDL);
            lines.add("leveldat0 " + levelDat(new File(new File(work, "saves"), "world")));
            lines.add("loadedents i:" + world.entities.size());
        }

        // ---- the world as the PlayerProbe suites see it (random ticks, the scheduled ticks of generation drained, its entities gone)
        Field lcg = Names.field(net.minecraft.world.World.class, "randomTickLCG");
        lcg.setInt(world, ServerProbe.TICK_LCG);
        Field cool = Names.field(net.minecraft.world.World.class, "ambientSoundCooldown");
        cool.setInt(world, ServerProbe.TICK_SOUND_COOLDOWN);
        Field pending = Names.field(ServerWorld.class, "scheduledTicksInOrder");
        int warm = 0;
        while (((java.util.Set<?>) pending.get(world)).size() > 300 && warm < 3000) {
            world.tick();
            warm++;
        }
        lines.add("circwarm i:" + warm);
        Field seedF = java.util.Random.class.getDeclaredField("seed");
        seedF.setAccessible(true);
        Field wrF = Names.field(net.minecraft.world.World.class, "random");
        lines.add("seedwarm l:" + ((java.util.concurrent.atomic.AtomicLong) seedF.get(wrF.get(world))).get());
        if (!second) {
            for (Object o : new ArrayList<Object>(world.entities)) ((Entity) o).removed = true;
            world.tickEntities(); // the removal pass
        }
        @SuppressWarnings("unchecked")
        List<Object> listeners = (List<Object>) Names.field(net.minecraft.world.World.class, "eventListeners").get(world);
        if (!second) {
            ServerProbe.ItemPinner.serial = 0;
            ServerProbe.ItemPinner.tntSerial = 0;
            listeners.add(new ServerProbe.ItemPinner());
            listeners.add(new PlayerProbe.AttrRecorder(allLines, tick));
        } else if (!((ProbeServer) server).installed) {
            throw new IllegalStateException("prepareWorlds was not overridden");
        }
        ServerProbe.resetEntityRandoms();
        Field kr = Names.field(net.minecraft.server.network.handler.ServerPlayNetworkHandler.class, "random");
        ((java.util.Random) kr.get(null)).setSeed(PlayerProbe.KEEPALIVE_SEED);
        for (int bid : new int[]{23, 54, 61, 62, 146, 154, 158}) {
            net.minecraft.block.Block blk = net.minecraft.block.Block.BY_ID[bid];
            Class<?> c = blk.getClass();
            Field rf = null;
            while (c != null && rf == null) {
                for (Field fl : c.getDeclaredFields()) {
                    if (fl.getType() == java.util.Random.class && !java.lang.reflect.Modifier.isStatic(fl.getModifiers())) rf = fl;
                }
                c = c.getSuperclass();
            }
            rf.setAccessible(true);
            ((java.util.Random) rf.get(blk)).setSeed(6000 + bid);
        }
        lines.add("nextid i:" + Names.field(Entity.class, "nextNetworkId").getInt(null));
        Field hsMap = java.util.HashSet.class.getDeclaredField("map");
        hsMap.setAccessible(true);
        Field hmTable = java.util.HashMap.class.getDeclaredField("table");
        hmTable.setAccessible(true);
        Field entsField = Names.field(net.minecraft.server.EntityMap.class, "entities");
        Object[] tab = (Object[]) hmTable.get(hsMap.get(entsField.get(world.getEntityMap())));
        lines.add("trackcap i:" + (tab == null ? 0 : tab.length));
        rules(lines, server, 0);
        if (!second) commands(lines, server);

        // ---- the client: a recording local connection, logging in at tick 1
        Client client = new Client(server.getLogger(), lines, server);
        server.getConnection().setConnection(client, "probe");
        lines.add("clogin i:0");

        Field ticksF = Names.field(net.minecraft.server.MinecraftServer.class, "ticks");
        Field unloadField = null;
        Field ticking = Names.field(net.minecraft.world.World.class, "tickingChunks");
        Field hunger = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
        Field exhaustion = Names.field(net.minecraft.entity.living.player.HungerManager.class, "exhaustion");
        Field entRandom = Names.field(Entity.class, "random");
        Field randSeed = java.util.Random.class.getDeclaredField("seed");
        randSeed.setAccessible(true);
        boolean gate = System.getProperty("oracle.nogate") == null;
        if (gate) System.setProperty("oracle.iogate", "closed:0");

        ServerPlayerEntity p = null;
        int pauseSteps = 0;       // paused steps still to run
        boolean pausedDone = false;
        boolean finished = false;
        int endTick = hard ? 36 : locked ? 48 : queue ? 8 : load ? (second ? 10 : 16) : lan ? 16 : 62;
        for (int iter = 0; iter < 400 && !finished; iter++) {
            int done = ticksF.getInt(server);
            int t = done + 1;
            tick[0] = t;
            if (p == null && !server.getPlayerManager().players.isEmpty()) p = server.getPlayerManager().players.get(0);
            if (pauseSteps > 0) {
                if (--pauseSteps == 0) {
                    client.setPaused(false);
                }
            } else if (p != null) {
                // what the client sends before server tick t (it logged in at tick 1: its first packets are for tick 2)
                if (t == 2) {
                    // the client's settings, right behind its login (its difficulty option: 2), and the answer to the teleport
                    send(client, lines, t, PlayerProbe.settings("en_US", 0, 0, 2, true));
                    send(client, lines, t, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                } else if (t > 2) {
                    send(client, lines, t, moveOnGround());
                }
                if (load) {
                    // a world that is saved and opened again: what the owner has (game mode, an item) comes back from level.dat's Player tag
                    if (!second) {
                        if (t == 5) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/gamemode 1"));
                        if (t == 7) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/give probe 276 1 0"));
                        if (t == 9) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/defaultgamemode adventure"));
                    } else if (t == 6) {
                        send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/give probe 1 5"));
                    }
                } else if (lan) {
                    // Open to LAN: the /publish command (twice: a second publish keeps the listener), the screen's click with creative and
                    // cheats between the ticks, then /publish again (survival, no cheats)
                    if (t == 5 || t == 6 || t == 12) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/publish"));
                    if (t == 9) {
                        lines.add("lanpublish i:" + t + " i:1 z:1");
                        String port = server.publish(WorldSettings.GameMode.CREATIVE, true);
                        lines.add("lanport i:" + t + " " + u(String.valueOf(port)));
                    }
                } else if (queue) {
                    // the packet queue of a memory connection (`LocalConnection.tick`): 2501 packets are read per tick, and after a kick the rest of the
                    // queue is still handled on the removed player, then `onDisconnect` runs again. Cheats are off: the owner is no operator, so
                    // the eleventh chat message of a tick kicks it ("disconnect.spam").
                    if (t == 4) {
                        // 2600 small steps in one tick: the position after the tick says how many were read (the other 99 are read in tick 5)
                        double x0 = p.x;
                        for (int k = 1; k <= 2600; k++) {
                            send(client, lines, t, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(x0 + 0.001 * k, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                        }
                    }
                    if (t == 8) {
                        lines.add("cstop i:" + done + " i:3");
                        lines.add("queuekick i:" + t);
                        for (int k = 0; k < 11; k++) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("hi"));
                        // behind the kick: a step (the removed player moves, the second save writes it), a chat and a second would-be kick (guarded)
                        send(client, lines, t, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x + 0.5, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                        for (int k = 0; k < 2; k++) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("late"));
                        send(client, lines, t, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x + 1.0, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                    }
                } else if (!hard) {
                    if (t == 5) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/seed"));
                    if (t == 6) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/stop"));
                    if (t == 7) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/give probe 276 1 0"));
                    if (t == 8) send(client, lines, t, PlayerProbe.settings("en_US", 0, 0, 3, true));
                    if (t == 10) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/difficulty 0"));
                    if (t == 12) send(client, lines, t, PlayerProbe.settings("en_US", 0, 0, 1, true));
                    if (t == 14) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/defaultgamemode creative"));
                    // a step far beyond what a player may move in a tick: the owner of the world is not held back ("moved too quickly")
                    // a fall in the first 60 ticks: ServerPlayerEntity.takeDamage lets it through only on a dedicated server with pvp on
                    if (t == 20 && !locked) {
                        client.label = t;
                        boolean hurt = p.takeDamage(net.minecraft.entity.damage.DamageSource.FALL, 3.0F);
                        client.label = 0;
                        lines.add("falldamage i:" + t + " z:" + (hurt ? 1 : 0));
                    }
                    if (t == 26) send(client, lines, t, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x + 50.0, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                } else {
                    // a hardcore world: the client's difficulty option does not count, /kill ends the game, and the respawn click deletes the world
                    if (t == 8) send(client, lines, t, PlayerProbe.settings("en_US", 0, 0, 1, true));
                    if (t == 10) send(client, lines, t, new net.minecraft.network.packet.ChatMessagePacket("/kill"));
                    if (t == 14) send(client, lines, t, new net.minecraft.network.packet.ClientStatusPacket(1));
                }
                if (locked && t == endTick) {
                    // Save and Quit without stopping the server first: the quit packet is handled by this tick (`onDisconnect` ends the server)
                    lines.add("cstop i:" + done + " i:1");
                    send(client, lines, t, new net.minecraft.network.packet.DisconnectPacket("disconnect.quitting"));
                    client.stop();
                }
                if (!hard && !locked && !load && !lan && !queue && done == 40 && !pausedDone) {
                    // the game menu opens: the client pauses the connection, the server saves once and stops ticking for 3 steps
                    pausedDone = true;
                    pauseSteps = 3;
                    client.setPaused(true);
                    lines.add("cpause i:" + done + " i:" + pauseSteps);
                }
            }
            if (gate) PlayerProbe.drainIo();
            call(server, "tick");
            int after = ticksF.getInt(server);
            if (pausedDone && pauseSteps == 3 && after == done) {
                // (the first paused step: the pause save happened inside it)
                lines.add("leveldat1 i:" + done + " " + levelDat(worldDir));
                lines.add("playerdat1 i:" + done + " " + playerDat(worldDir, "probe"));
                rules(lines, server, done);
            }
            if (after != done) {
                Field wr = wrF;
                WorldData wd = world.getData();
                lines.add("tickstate i:" + t + " l:" + wd.getTime() + " l:" + ((java.util.concurrent.atomic.AtomicLong) seedF.get(wr.get(world))).get()
                        + " i:" + ((java.util.Set<?>) pending.get(world)).size() + " i:" + lcg.getInt(world));
                StringBuilder sb = new StringBuilder("tickorder i:" + t);
                for (Object o : (java.util.Set<?>) ticking.get(world)) {
                    net.minecraft.util.math.ChunkPos c = (net.minecraft.util.math.ChunkPos) o;
                    sb.append(" i:").append(c.x).append(" i:").append(c.z).append(" i:").append(System.identityHashCode(c));
                }
                lines.add(sb.toString());
                for (Object o : world.entities) {
                    Entity e = (Entity) o;
                    if (e instanceof ServerPlayerEntity) continue;
                    StringBuilder es = new StringBuilder("estate i:" + t + " i:" + e.networkId);
                    for (double v : new double[]{e.x, e.y, e.z, e.velocityX, e.velocityY, e.velocityZ}) es.append(' ').append(d(v));
                    es.append(' ').append(f(e.yaw)).append(' ').append(f(e.pitch));
                    if (e instanceof net.minecraft.entity.living.LivingEntity) {
                        es.append(' ').append(f(((net.minecraft.entity.living.LivingEntity) e).headYaw));
                        es.append(" l:").append(((java.util.concurrent.atomic.AtomicLong) randSeed.get(entRandom.get(e))).get());
                    }
                    lines.add(es.toString());
                }
                if (p != null) {
                    net.minecraft.entity.living.player.HungerManager hm = (net.minecraft.entity.living.player.HungerManager) hunger.get(p);
                    lines.add("pstate i:" + t + " " + d(p.x) + " " + d(p.y) + " " + d(p.z) + " " + f(p.yaw) + " " + f(p.pitch) + " i:" + p.pendingChunks.size()
                            + " " + d(p.velocityX) + " " + d(p.velocityY) + " " + d(p.velocityZ) + " " + f(p.fallDistance) + " z:" + (p.onGround ? 1 : 0)
                            + " " + f(p.getHealth()) + " i:" + hm.getFoodLevel() + " " + f(hm.getSaturationLevel()) + " " + f(((Float) exhaustion.get(hm)).floatValue()));
                }
                if (load && p != null && (t == 2 || t == endTick)) {
                    // the player's save data (what the next save writes): the whole compound, UUIDs zeroed
                    NbtCompound pc = new NbtCompound();
                    p.writeNbtWithoutId(pc);
                    EntityNbtProbe.zeroUuids(pc);
                    EnbtProbe.canon(pc);
                    lines.add("psave i:" + t + " " + ServerProbe.hex(bytes(pc)));
                }
                if (t == 8 || t == 9 || t == 10 || t == 11 || t == 12 || t == 13 || t == 14) rules(lines, server, t);
                if (lan && t >= 4 && t <= 15) lanState(lines, server, t);
            }
            // the end of the script
            if (hard) {
                if (t == 14 && after == t) {
                    lines.add("cstop i:" + after + " i:2");
                    lines.add("worlddeleted z:" + (worldDir.exists() ? 0 : 1) + " z:" + (running(server) ? 0 : 1));
                    finished = true;
                }
            } else if (locked || queue) {
                if (after == endTick && done != after) {
                    // (the quit packet of the tick was handled: `onDisconnect` of the owner ended the server)
                    lines.add("stopped z:" + (running(server) ? 0 : 1));
                    finished = true;
                }
            } else if (after == endTick && done != after) {
                // Minecraft.setWorld(null): the quit packet, the connection stops, the server is told to stop (no tick handles the packet)
                lines.add("cstop i:" + after + " i:0");
                send(client, lines, after + 1, new net.minecraft.network.packet.DisconnectPacket("disconnect.quitting"));
                client.stop();
                call(server, "stop");
                finished = true;
            }
        }
        // (the shutdown's saves: ChunkIo.waitUntilFinished opens the gate once everything is registered)
        // MinecraftServer.run's finally
        call(server, "shutdown");
        if (worldDir.exists()) {
            lines.add("leveldat " + levelDat(worldDir));
            lines.add("playerdat " + playerDat(worldDir, "probe"));
        }
        rules(lines, server, ticksF.getInt(server));
    }
}
