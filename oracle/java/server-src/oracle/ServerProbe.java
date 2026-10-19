package oracle;

import java.io.BufferedWriter;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.util.Arrays;
import java.util.zip.GZIPInputStream;

import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.server.dedicated.DedicatedServer;
import net.minecraft.world.chunk.storage.RegionFile;

/**
 * Whole-world oracle (suite world*): runs the ORIGINAL dedicated server (named server jar) in-process in the current
 * directory (prepared by oracle.py with a server.properties: offline mode, loopback, port 0), calls init() - which
 * loads/creates the world and generates + populates the 625-chunk spawn area exactly as on a real first start - and
 * then shutdown() (save + flush). The tick loop is never entered, so no random ticks, liquid flow or mob AI run.
 *
 * Output (one file): every chunk in world/region as
 *   worldchunk <cx> <cz> <x: NbtIo.write of the chunk root, Level.Entities replaced by an empty list>
 * Entities are masked entirely: mob species during population come from World.random, which is unseeded (and
 * entity UUIDs are random), so they are not deterministic in the original either.
 *   leveldat <x: level.dat Data compound with LastPlayed removed>
 */
public final class ServerProbe {
    private static final String[] MOB2_ENTITY = {"lastX", "lastY", "lastZ", "lastYaw", "lastPitch", "fallDistance", "walkDistance",
            "distanceMoved", "onFireTimer", "ticks", "inWater", "collidingHorizontally", "collidingVertically", "colliding", "invulnerableTimer"};
    private static final String[] MOB2_LIVING = {"prevHealth", "damagedTimer", "damagedTime", "damagedSwingDir", "deathTicks",
            "attackTimer", "lastAttackAnimationProgress", "attackAnimationProgress", "lastWalkAnimationSpeed", "walkAnimationSpeed",
            "walkAnimationProgress", "lastTilt", "tilt", "lastBodyYaw", "lastHeadYaw", "dead", "farFromPlayerTicks", "lastWalkProgress",
            "walkProgress", "totalWalkDistance", "lastTotalWalkDistance", "lastDamageTaken", "jumping", "sidewaysSpeed", "forwardSpeed",
            "rotationSpeed", "speed", "jumpingCooldown", "absorption"};


    /** A streaming suite's golden file (-Doracle.stream), written as the probe goes, or null. */
    static Writer streamOut;

    /** The golden file's writer: UTF-8, gzip-framed when the name ends in ".gz". */
    static Writer openGolden(File out) throws IOException {
        java.io.OutputStream os = new FileOutputStream(out);
        if (out.getName().endsWith(".gz")) os = new java.util.zip.GZIPOutputStream(os, 1 << 16);
        return new BufferedWriter(new OutputStreamWriter(os, "UTF-8"), 1 << 16);
    }

    /**
     * A streaming suite: the records so far are written and dropped (PlayerProbe, before each tick). JDK classes only:
     * a class loaded from the probe jar would draw identity hashes on this thread (ZipFile's WeakHashMap of streams),
     * and the goldens record those.
     */
    static void flushLines(java.util.List<String> lines) throws IOException {
        if (streamOut == null) return;
        for (int i = 0; i < lines.size(); i++) streamOut.write(lines.get(i) + "\n");
        lines.clear();
    }

    /**
     * D220: the main thread's identity-hash stream. HotSpot 8 (-XX:hashCode=5) draws identity hashes from a per-thread
     * xorshift; the main thread's state is seeded by the VM's first os::random() (1422014746 on every platform) and
     * advanced by every draw. The goldens record these hashes (tickorder, attrhash, ...) and depend on them (tree-bin
     * orders), and the JDK draws a platform-dependent number of them on this thread: the Linux JDK one fewer than the
     * Windows JDK before the world is generated. A Linux capture with one extra draw at the start of main is
     * byte-identical to the Windows golden (worldbowench, worldcreativeplace, worldcmds4, worldfixes, worldplaceextra,
     * worldthrowarc), so the probe makes that draw off Windows: the Windows stream stays the reference and the
     * existing Windows goldens stay valid. The draw also checks the stream position, so a JDK whose start-up draws a
     * different number fails loudly instead of capturing silently different goldens. Allocation and identityHashCode
     * only (no class load, no reflection); -Doracle.noalign: the platform's own stream.
     */
    static final long LINUX_MAIN_DRAW = 111L;

    /** Draws one identity hash on this thread and returns its index in the main thread's stream. */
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
        throw new IllegalStateException("identity-hash stream not recognised (HotSpot 8, -XX:hashCode=5, main thread expected)");
    }

    public static void main(String[] args) {
        try {
            // -Doracle.hashperturb=N (diagnosis): N extra identity hashes drawn first, as another platform's JDK might
            for (int i = Integer.getInteger("oracle.hashperturb", 0); i > 0; i--) System.identityHashCode(new Object());
            if (System.getProperty("oracle.noalign") == null && !System.getProperty("os.name").startsWith("Windows")) {
                long at = identityDraw(); // D220: the draw the Windows JDK makes and this one does not
                if (at != LINUX_MAIN_DRAW)
                    throw new IllegalStateException("D220: the main thread's identity-hash stream is at draw " + at + ", expected " + LINUX_MAIN_DRAW
                            + " (a different JDK build?): captures would differ from the Windows goldens; see docs/DECISIONS.md D220");
            }
            // for the oracle's java.util.Random (boot class path, D69): which constructor's new Random() is an entity's
            System.setProperty("oracle.entityClass", net.minecraft.entity.Entity.class.getName());
            run(args);
        } catch (Throwable t) {
            t.printStackTrace();
            System.exit(1); // the server's non-daemon threads would otherwise keep the JVM alive
        }
    }

    private static void run(String[] args) throws Exception {
        File out = new File(args[0]).getAbsoluteFile();
        net.minecraft.stat.Stats.init(); // first statement of MinecraftServer.main (static-init order)
        DedicatedServer server = new DedicatedServer(new File("."));
        // init() is protected in the original (MinecraftServer.run calls it)
        if (!(Boolean) Names.method(DedicatedServer.class, "init").invoke(server)) throw new IllegalStateException("server init failed");
        if (args.length > 1 && (args[1].equals("light") || args[1].equals("features") || args[1].equals("veins") || args[1].equals("structures") || args[1].equals("shapes") || args[1].equals("nether") || args[1].equals("recipes"))) {
            try (Writer w = new BufferedWriter(new OutputStreamWriter(new FileOutputStream(out), "UTF-8"))) {
                if (args[1].equals("light")) new LightProbe(w, server.worlds[0]).run();
                else if (args[1].equals("structures")) new StructureProbe(w, server.worlds[0]).run();
                else if (args[1].equals("shapes")) new ShapeProbe(w, server.worlds[0]).run();
                else if (args[1].equals("nether")) new NetherProbe(w, server.worlds[1]).run();
                else if (args[1].equals("recipes")) new RecipeProbe(w, server.worlds[0]).run();
                else if (args[1].equals("veins")) new VeinProbe(w, server.worlds[0]).run();
                else new FeatureProbe(w, server.worlds[0]).run();
            }
            System.exit(0); // no save: the edits are only recorded
        }
        // -Doracle.stream (suites with "stream"): the records go to the file tick by tick (flushLines), not kept until
        // the end; a golden named *.gz is gzip-framed. The bytes (decompressed) are the same either way.
        if (System.getProperty("oracle.stream") != null) streamOut = openGolden(out);
        java.util.List<String> tickLines = new java.util.ArrayList<String>();
        generationState(server.worlds[0], tickLines);
        if (args.length > 2 && args[1].equals("ticks"))
            tickLines.addAll(runTicks(server, server.worlds[0], Integer.parseInt(args[2]), args.length > 3 && args[3].equals("fire"),
                    args.length > 3 && (args[3].equals("player") || args[3].equals("plants")), args.length > 3 && args[3].equals("plants"),
                    args.length > 4 ? args[4] : (args.length > 3 && (args[3].equals("entities") || args[3].equals("tnt") || args[3].equals("firetnt") || args[3].equals("pistons") || args[3].equals("circuits") || args[3].equals("furnaces") || args[3].equals("hoppers") || args[3].equals("dispensers") || args[3].equals("bats") || args[3].equals("chickens") || args[3].equals("animals") || args[3].equals("zombies") || args[3].equals("monsters") || args[3].equals("redstone") || args[3].equals("spiders") || args[3].equals("hazards") || args[3].equals("squids")) ? args[3] : "")));
        if (args.length > 2 && args[1].equals("entitynbt"))
            tickLines.addAll(EntityNbtProbe.run(server.worlds[0], Integer.parseInt(args[2])));
        if (args.length > 2 && args[1].equals("players")) {
            flushLines(tickLines);
            tickLines.addAll(PlayerProbe.run(server, server.worlds[0], Integer.parseInt(args[2]), args.length > 3 ? args[3] : ""));
        }
        boolean endWorld = args.length > 1 && args[1].equals("endworld");
        if (endWorld) {
            // Mode "endworld" (suite worldend): raw chunks from a fresh TheEndChunkGenerator (endraw), then the End's
            // World.random (unseeded in vanilla: the End's population draws it) pinned and chunks -8..8 x (outer) / z
            // loaded through the chunk cache; saved and dumped as endchunk records.
            net.minecraft.server.world.ServerWorld ew = server.worlds[2];
            net.minecraft.world.gen.chunk.TheEndChunkGenerator gen = new net.minecraft.world.gen.chunk.TheEndChunkGenerator(ew, ew.getSeed());
            int[][] raw = {{0, 0}, {1, 0}, {0, -1}, {-3, 2}, {5, 5}, {-6, -7}, {12, 3}, {40, -40}, {-200, 31}, {3000, 3000}};
            StringBuilder hx = new StringBuilder();
            for (int[] c : raw) {
                net.minecraft.world.chunk.WorldChunk ch = gen.getChunk(c[0], c[1]);
                hx.setLength(0);
                for (int x = 0; x < 16; x++)
                    for (int z = 0; z < 16; z++)
                        for (int y = 0; y < 128; y++) {
                            int b = ch.getBlockAt(x, y, z) & 255;
                            hx.append(Character.forDigit(b >> 4, 16)).append(Character.forDigit(b & 15, 16));
                        }
                tickLines.add("endraw i:" + c[0] + " i:" + c[1] + " x:" + hx);
            }
            java.lang.reflect.Field erf = Names.field(net.minecraft.world.World.class, "random");
            erf.setAccessible(true);
            ((java.util.Random) erf.get(ew)).setSeed(78L);
            tickLines.add("endrandom l:78");
            for (int cx = -8; cx <= 8; cx++)
                for (int cz = -8; cz <= 8; cz++) ew.getChunkAt(cx, cz);
        }
        boolean netherWorld = args.length > 1 && args[1].equals("netherworld");
        if (netherWorld) {
            // Mode "netherworld" (suite worldnetherpop): the Nether's World.random (unseeded in vanilla: fire placed by
            // population draws it) pinned, then chunks -10..10 x (outer) / z loaded in order through the chunk cache
            // (each load can populate it and its neighbours); saved and dumped as netherchunk records.
            net.minecraft.server.world.ServerWorld nw = server.worlds[1];
            java.lang.reflect.Field nrf = Names.field(net.minecraft.world.World.class, "random");
            nrf.setAccessible(true);
            ((java.util.Random) nrf.get(nw)).setSeed(77L);
            tickLines.add("netherrandom l:77");
            for (int cx = -10; cx <= 10; cx++)
                for (int cz = -10; cz <= 10; cz++) nw.getChunkAt(cx, cz);
        }
        if (args.length > 2 && args[1].equals("popworld")) PopOrderProbe.load(server.worlds[0], args[2], tickLines); // chunk load order
        server.shutdown();
        try (Writer w = streamOut != null ? streamOut : openGolden(out)) {
            for (String l : tickLines) w.write(l + "\n");
            if (netherWorld || endWorld) {
                File[] nregions = new File(netherWorld ? "world/DIM-1/region" : "world/DIM1/region").listFiles();
                Arrays.sort(nregions);
                for (File f : nregions) {
                    String[] p = f.getName().split("\\.");
                    if (p.length != 4 || !p[3].equals("mca")) continue;
                    int rx = Integer.parseInt(p[1]), rz = Integer.parseInt(p[2]);
                    RegionFile r = new RegionFile(f);
                    for (int z = 0; z < 32; z++)
                        for (int x = 0; x < 32; x++) {
                            DataInputStream in = r.getChunkInputStream(x, z);
                            if (in == null) continue;
                            NbtCompound root = NbtIo.read(in);
                            in.close();
                            root.getCompound("Level").put("Entities", new NbtList());
                            w.write((netherWorld ? "netherchunk" : "endchunk") + " i:" + (rx * 32 + x) + " i:" + (rz * 32 + z) + " " + hex(bytes(root)) + "\n");
                        }
                    r.close();
                }
            }
            File[] regions = netherWorld || endWorld ? new File[0] : new File("world/region").listFiles();
            Arrays.sort(regions);
            for (File f : regions) {
                String[] p = f.getName().split("\\.");
                if (p.length != 4 || !p[3].equals("mca")) continue;
                int rx = Integer.parseInt(p[1]), rz = Integer.parseInt(p[2]);
                RegionFile r = new RegionFile(f);
                for (int z = 0; z < 32; z++) {
                    for (int x = 0; x < 32; x++) {
                        DataInputStream in = r.getChunkInputStream(x, z);
                        if (in == null) continue;
                        NbtCompound root = NbtIo.read(in);
                        in.close();
                        root.getCompound("Level").put("Entities", new NbtList());
                        w.write("worldchunk i:" + (rx * 32 + x) + " i:" + (rz * 32 + z) + " " + hex(bytes(root)) + "\n");
                    }
                }
                r.close();
            }
            NbtCompound level;
            try (DataInputStream in = new DataInputStream(new GZIPInputStream(new FileInputStream("world/level.dat")))) {
                level = NbtIo.read(in);
            }
            level.getCompound("Data").remove("LastPlayed");
            w.write("leveldat " + hex(bytes(level)) + "\n");
        }
        System.exit(0); // the server's console/network threads are not daemons
    }

    /**
     * Mode "ticks" (suite worldticks*): World.random keeps its state from generation (reproduced by the port since
     * D47: structure start checks reseed it, population spawning draws it), then ServerWorld.tick() runs n times on
     * this thread - no
     * players, no entity ticking (MinecraftServer.tickWorlds would call tickEntities separately). After each tick:
     *   tickstate i:<n> l:<time> l:<World.random internal seed> i:<rainTime> i:<thunderTime> z:<raining>
     *             z:<thundering> i:<ambientDarkness> i:<pending scheduled ticks>
     * Then the world is saved and dumped as usual (worldchunk / leveldat).
     */
    static java.util.List<String> runTicks(DedicatedServer server, net.minecraft.server.world.ServerWorld world, int n, boolean fire,
            boolean player, boolean plants, String variant) throws Exception {
        java.lang.reflect.Field rf = Names.field(net.minecraft.world.World.class, "random");
        rf.setAccessible(true);
        java.util.Random random = (java.util.Random) rf.get(world);
        java.lang.reflect.Field lcg = Names.field(net.minecraft.world.World.class, "randomTickLCG");
        lcg.setAccessible(true);
        // the random-tick LCG starts from an unseeded new Random().nextInt() in vanilla: give it a known value (it only
        // advances with players, but it is recorded every tick)
        lcg.setInt(world, TICK_LCG);
        if (player) {
            // random ticks around a player: the cave-sound cooldown (unseeded in vanilla) gets a known value, and a
            // player (never ticked, not tracked) stands on the top block at the spawn point
            java.lang.reflect.Field cool = Names.field(net.minecraft.world.World.class, "ambientSoundCooldown");
            cool.setAccessible(true);
            cool.setInt(world, TICK_SOUND_COOLDOWN);
            int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
            int sy = 255;
            while (sy > 0 && world.getBlock(sx, sy - 1, sz) == 0) sy--;
            net.minecraft.server.entity.living.player.ServerPlayerEntity p = new net.minecraft.server.entity.living.player.ServerPlayerEntity(
                    server, world, "probe", new net.minecraft.server.ServerPlayerInteractionManager(world));
            p.setPosition(sx + 0.5, sy, sz + 0.5);
            world.players.add(p);
        }
        if (plants) {
            plant(world);
            setups(world);
        }
        // variants (after the world's construction, as a running server would see them: the rain gradient stays 0
        // and ramps up): "night" - time of day 13000; "rain" - raining for 20000 ticks, no thunder for 20000
        if (variant.equals("night")) world.getData().setTimeOfDay(13000L);
        if (variant.equals("thunder")) {
            world.getData().setRaining(true);
            world.getData().setRainTime(20000);
            world.getData().setThundering(true);
            world.getData().setThunderTime(20000);
        }
        if (variant.equals("rain")) {
            world.getData().setRaining(true);
            world.getData().setRainTime(20000);
            world.getData().setThundering(false);
            world.getData().setThunderTime(20000);
        }
        if (fire) {
            // 60 fires within 48 blocks of spawn, each in the first air above its column's top block (setBlock:
            // FireBlock.onAdded runs, drawing World.random for its first tick)
            java.util.Random r = new java.util.Random(99);
            int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
            for (int k = 0; k < 60; k++) {
                int x = sx - 48 + r.nextInt(96), z = sz - 48 + r.nextInt(96);
                int y = 255;
                while (y > 0 && world.getBlock(x, y - 1, z) == 0) y--;
                if (world.getBlock(x, y, z) == 0) world.setBlock(x, y, z, net.minecraft.block.Block.FIRE.id);
            }
        }
        java.util.List<String> warmLines = new java.util.ArrayList<String>();
        if (variant.equals("rails") || variant.equals("pistons") || variant.equals("firetnt")) {
            // the scheduled ticks generation left (hundreds of thousands, at most 1000 per tick) would delay everything
            // scheduled after: run the world until fewer than 300 are pending first (recorded as `circwarm`)
            java.lang.reflect.Field pf = Names.field(net.minecraft.server.world.ServerWorld.class, "scheduledTicksInOrder");
            pf.setAccessible(true);
            int warm = 0;
            java.lang.reflect.Field wseed = java.util.Random.class.getDeclaredField("seed");
            wseed.setAccessible(true);
            java.lang.reflect.Field wlcg = Names.field(net.minecraft.world.World.class, "randomTickLCG");
            wlcg.setAccessible(true);
            while (((java.util.Set<?>) pf.get(world)).size() > 300 && warm < 3000) {
                world.tick();
                warm++;
                if (player) {
                    java.lang.reflect.Field tk = Names.field(net.minecraft.world.World.class, "tickingChunks");
                    tk.setAccessible(true);
                    StringBuilder sb = new StringBuilder("warmorder i:" + warm);
                    for (Object o : (java.util.Set<?>) tk.get(world)) {
                        net.minecraft.util.math.ChunkPos c = (net.minecraft.util.math.ChunkPos) o;
                        sb.append(" i:").append(c.x).append(" i:").append(c.z).append(" i:").append(System.identityHashCode(c));
                    }
                    warmLines.add(sb.toString());
                }
                warmLines.add("warmstate i:" + warm + " l:" + ((java.util.concurrent.atomic.AtomicLong) wseed.get(rf2(world))).get()
                        + " i:" + wlcg.getInt(world) + " i:" + ((java.util.Set<?>) pf.get(world)).size());
            }
            warmLines.add("circwarm i:" + warm);
        }
        if (variant.equals("rails")) railSetups(world);
        java.lang.reflect.Field seedField = java.util.Random.class.getDeclaredField("seed");
        seedField.setAccessible(true);
        java.lang.reflect.Field dark = Names.field(net.minecraft.world.World.class, "ambientDarkness");
        dark.setAccessible(true);
        java.lang.reflect.Field pending = Names.field(net.minecraft.server.world.ServerWorld.class, "scheduledTicksInOrder");
        pending.setAccessible(true);
        java.lang.reflect.Field ticking = Names.field(net.minecraft.world.World.class, "tickingChunks");
        ticking.setAccessible(true);
        java.util.List<String> lines = new java.util.ArrayList<String>(warmLines);
        boolean fireTnt = variant.equals("firetnt");
        boolean tnt = variant.equals("tnt") || fireTnt;
        boolean rails = variant.equals("rails");
        boolean pistons = variant.equals("pistons");
        boolean furnaces = variant.equals("furnaces");
        boolean hoppers = variant.equals("hoppers");
        boolean dispensers = variant.equals("dispensers");
        boolean bats = variant.equals("bats");
        boolean animals = variant.equals("animals");
        boolean zombies = variant.equals("zombies");
        boolean monsters = variant.equals("monsters");
        boolean chickens = variant.equals("chickens") || animals || zombies || monsters || variant.equals("spiders") || variant.equals("hazards") || variant.equals("squids");
        boolean redstone = variant.equals("redstone");
        boolean spiders = variant.equals("spiders");
        boolean hazards = variant.equals("hazards");
        boolean squids = variant.equals("squids");
        boolean circuits = variant.equals("circuits") || furnaces || hoppers || dispensers || bats || chickens || redstone;
        if (circuits) {
            // the scheduled ticks generation left (hundreds of thousands, at most 1000 per tick) would delay every
            // circuit by hundreds of ticks: run the world until fewer than 300 are pending, then set up
            int warm = 0;
            while (((java.util.Set<?>) pending.get(world)).size() > 300 && warm < 3000) {
                world.tick();
                warm++;
            }
            lines.add("circwarm i:" + warm);
            if (furnaces) furnaceSetups(world, lines);
            else if (hoppers) hopperSetups(world, lines);
            else if (dispensers) {
                dispenserSetups(world, lines);
                boneMealSetups(world, lines);
            }
            else if (bats) batSetups(world, lines);
            else if (animals) animalSetups(world, lines);
            else if (zombies) zombieSetups(world, lines);
            else if (monsters) monsterSetups(world, lines);
            else if (redstone) redstoneSetups(world, lines);
            else if (spiders) spiderSetups(world, lines);
            else if (hazards) hazardSetups(world, lines);
            else if (squids) squidSetups(world, lines);
            else if (chickens) chickenSetups(world, lines);
            else circuitSetups(world, lines);
        }
        boolean entities = variant.equals("entities") || tnt || pistons || furnaces || hoppers || dispensers || bats || chickens || redstone;
        if (entities) {
            // every entity from generation is removed first (animal AI, villagers and minecarts would tick with their
            // own unseeded Randoms): only the entities the ticks make remain - falling blocks
            // (the flag directly: remove() of a chest minecart would drop its contents as new entities)
            for (Object o : new java.util.ArrayList<Object>(world.entities)) ((net.minecraft.entity.Entity) o).removed = true;
            // eventListeners and Entity.random are protected in the original
            @SuppressWarnings("unchecked")
            java.util.List<Object> listeners = (java.util.List<Object>) Names.field(net.minecraft.world.World.class, "eventListeners").get(world);
            listeners.add(new ItemPinner());
            resetEntityRandoms();
            if (pistons) {
                pistonSetups(world);
            } else if (fireTnt) {
                fireTntSetups(world);
            } else if (tnt) {
                tntSetups(world);
            } else if (furnaces || hoppers || dispensers || bats || chickens || redstone) {
                // set up (and recorded) before the entity part, with the circuits; the hoppers' item entities now
                if (hoppers) hopperItems(world, lines);
                for (int[] c : chickenSpawns) if (c[0] == 0) spawnChicken(world, c);
                for (int[] b : batSpawns) {
                    net.minecraft.entity.living.mob.ambient.BatEntity e = new net.minecraft.entity.living.mob.ambient.BatEntity(world);
                    e.setPosition(b[0] + 0.5, b[1] + 0.1, b[2] + 0.5);
                    world.addEntity(e);
                }
                for (int[] t : dispenserTargets) {
                    net.minecraft.entity.PrimedTntEntity e = new net.minecraft.entity.PrimedTntEntity(world, t[0] + 0.5, t[1], t[2] + 0.5, null);
                    e.fuseTimer = t[3];
                    world.addEntity(e);
                }
            } else {
                fallSetups(world);
                itemSetups(world);
            }
        }
        // the leaves variant: the item drops' entity Randoms and Math.random() (their velocities) counted from the player
        if (variant.equals("leaves")) {
            resetEntityRandoms();
            lines.add(ScenarioLeaves.tickLine(world, 0));
            lines.addAll(ScenarioLeaves.itemLines(world));
        }
        for (int i = 1; i <= n; i++) {
            if (pistons || rails) applyTimedActions(world, i);
            if (circuits) for (int[] a : circuitActs) if (a[0] == i) world.setBlockWithMetadata(a[1], a[2], a[3], a[4], a[5], 3);
            if (circuits) for (int[] a : circuitItems) if (a[0] == i) setItemNow(world, a[1], a[2], a[3], a[4], a[5], a[6], a.length > 7 ? a[7] : 0);
            if (circuits) for (int[] a : circuitEntities) if (a[0] == i) dropItem(world, a);
            if (redstone) for (int[] a : circuitUses) if (a[0] == i) useBlock(world, a[1], a[2], a[3]);
            if (chickens) for (int[] c : chickenSpawns) if (c[0] == i) spawnChicken(world, c);
            world.tick();
            if (variant.equals("leaves")) {
                lines.add(ScenarioLeaves.tickLine(world, i));
                if (mathRandom() != null) lines.add("mathrandom i:" + i + " l:" + ((java.util.concurrent.atomic.AtomicLong) seedField.get(mathRandom())).get());
            }
            if (circuits) lines.add("circhash i:" + i + " l:" + circuitHash(world));
            if (circuits) {
                // per-area hashes every tick (to locate a divergence)
                java.util.List<int[]> all = new java.util.ArrayList<int[]>(circuitAreas);
                for (int ai = 0; ai < all.size(); ai++) {
                    int[] a = all.get(ai);
                    circuitAreas.clear();
                    circuitAreas.add(a);
                    long ah = circuitHash(world);
                    lines.add("circareahash i:" + i + " i:" + a[0] + " i:" + a[1] + " l:" + ah);
                    if (redstone) {
                        // the area's cells whenever its hash changes (to show what vanilla has at a divergence)
                        if (lastAreaHash == null) lastAreaHash = new long[all.size()];
                        if (i == 1 || lastAreaHash[ai] != ah) {
                            StringBuilder sb = new StringBuilder("circareadump i:" + i + " i:" + a[0] + " i:" + a[1]);
                            for (int x = a[0] - 1; x <= a[0] + 8; x++)
                                for (int z = a[1] - 1; z <= a[1] + 8; z++)
                                    for (int y = 199; y <= 202; y++) {
                                        int bid = world.getBlock(x, y, z);
                                        if (bid != 0 && bid != 1) {
                                            int extra = -1;
                                            if (bid == 149 || bid == 150) extra = ((net.minecraft.block.entity.ComparatorBlockEntity) world.getBlockEntity(x, y, z)).getOutputSignal();
                                            if (bid == 25) extra = ((net.minecraft.block.entity.NoteBlockBlockEntity) world.getBlockEntity(x, y, z)).powered ? 1 : 0;
                                            sb.append(" i:").append(x).append(" i:").append(y).append(" i:").append(z).append(" i:").append(bid).append(" i:").append(world.getBlockMetadata(x, y, z)).append(" i:").append(extra);
                                        }
                                    }
                            lines.add(sb.toString());
                        }
                        lastAreaHash[ai] = ah;
                    }
                }
                circuitAreas.clear();
                circuitAreas.addAll(all);
            }
            // lightning bolts added this tick (global entities; never ticked here): listed, then dropped
            if (!entities) {
                for (Object o : world.globalEntities) {
                    net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
                    lines.add("lightning i:" + i + " i:" + MathHelper_floor(e.x) + " i:" + MathHelper_floor(e.y) + " i:" + MathHelper_floor(e.z));
                }
                world.globalEntities.clear();
            }
            if (entities) {
                world.tickEntities();
                if (entityRandoms() >= 0) lines.add("entrandoms i:" + i + " l:" + entityRandoms());
                if (mathRandom() != null) {
                    lines.add("mathrandom i:" + i + " l:" + ((java.util.concurrent.atomic.AtomicLong) seedField.get(mathRandom())).get());
                }
                lines.addAll(entityState(world, i));
                if (pistons || redstone) lines.add(pistonState(world, i));
                if (redstone) {
                    // the pending scheduled ticks in tree order (to locate a divergence in their count)
                    StringBuilder sb = new StringBuilder("pendinglist i:" + i);
                    for (Object o : (java.util.Set<?>) pending.get(world)) {
                        net.minecraft.server.world.ScheduledTick st = (net.minecraft.server.world.ScheduledTick) o;
                        sb.append(" i:").append(st.x).append(" i:").append(st.y).append(" i:").append(st.z).append(" i:").append(st.block).append(" l:").append(st.time);
                    }
                    lines.add(sb.toString());
                }
                if (i == 1190 && !tnt && !pistons && !furnaces && !hoppers && !dispensers && !bats && !chickens && !redstone) lateSand(world);
            }
            net.minecraft.world.WorldData d = world.getData();
            long state = ((java.util.concurrent.atomic.AtomicLong) seedField.get(random)).get();
            lines.add("tickstate i:" + i + " l:" + d.getTime() + " l:" + state + " i:" + d.getRainTime() + " i:" + d.getThunderTime()
                    + " z:" + (d.isRaining() ? 1 : 0) + " z:" + (d.isThundering() ? 1 : 0) + " i:" + dark.getInt(world)
                    + " i:" + ((java.util.Set<?>) pending.get(world)).size() + " i:" + lcg.getInt(world));
            if (player) {
                // the ticking-chunk HashSet in its iteration order, with each ChunkPos's identity hash (its order among
                // equal hashes in tree bins comes from System.identityHashCode - the port takes these values)
                StringBuilder sb = new StringBuilder("tickorder i:" + i);
                for (Object o : (java.util.Set<?>) ticking.get(world)) {
                    net.minecraft.util.math.ChunkPos c = (net.minecraft.util.math.ChunkPos) o;
                    sb.append(" i:").append(c.x).append(" i:").append(c.z).append(" i:").append(System.identityHashCode(c));
                }
                lines.add(sb.toString());
            }
        }
        if (variant.equals("leaves")) lines.addAll(ScenarioLeaves.itemLines(world));
        return lines;
    }

    /**
     * Option "plants" (with the player): 600 seeded plantings within 40 blocks of spawn, each on its column's top
     * block, with setBlockWithMetadata flags 3. Per planting, Random(77) draws dx, dz, kind (nextInt(10)) and then:
     * 0-5 a sapling (type nextInt(4), already flagged to grow if nextBoolean) on grass or dirt; 6-7 a stem (melon if
     * nextBoolean, metadata 4 + nextInt(4), wet farmland if nextBoolean) on farmland put in place of the top block; 8 nether
     * wart (metadata nextInt(4)) on soul sand put in place of the top block; 9 a 2x2 of jungle saplings (flagged if
     * nextBoolean): each of the four spots that is air at the first column's height gets dirt below and a sapling.
     * The Rust test mirrors this exactly.
     */
    static void plant(net.minecraft.world.World world) {
        java.util.Random r = new java.util.Random(77);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 0; k < 600; k++) {
            int x = sx - 40 + r.nextInt(81), z = sz - 40 + r.nextInt(81);
            int kind = r.nextInt(10);
            int y = top(world, x, z);
            int below = world.getBlock(x, y - 1, z);
            if (kind <= 5) {
                int type = r.nextInt(4);
                boolean grown = r.nextBoolean();
                if (below == 2 || below == 3) world.setBlockWithMetadata(x, y, z, 6, type | (grown ? 8 : 0), 3);
            } else if (kind <= 7) {
                boolean melon = r.nextBoolean();
                int meta = 4 + r.nextInt(4);
                boolean wet = r.nextBoolean();
                if (y > 1) {
                    world.setBlockWithMetadata(x, y - 1, z, 60, wet ? 7 : 0, 3);
                    world.setBlockWithMetadata(x, y, z, melon ? 105 : 104, meta, 3);
                }
            } else if (kind == 8) {
                int meta = r.nextInt(4);
                if (y > 1) {
                    world.setBlockWithMetadata(x, y - 1, z, 88, 0, 3);
                    world.setBlockWithMetadata(x, y, z, 115, meta, 3);
                }
            } else {
                boolean grown = r.nextBoolean();
                if (y > 1)
                    for (int a = 0; a < 2; a++)
                        for (int b = 0; b < 2; b++)
                            if (world.getBlock(x + a, y, z + b) == 0) {
                                world.setBlockWithMetadata(x + a, y - 1, z + b, 3, 0, 3);
                                world.setBlockWithMetadata(x + a, y, z + b, 6, 3 | (grown ? 8 : 0), 3);
                            }
            }
        }
    }

    /**
     * The targeted set-ups after the plantings (Random(78), 200 of them, each at a column within 40 blocks of spawn;
     * y = the first air above the top block; every set is setBlockWithMetadata flags 3), kind = nextInt(7):
     * 0 a 3x3 farmland patch (wet if nextBoolean per cell, air above) with ripe stems of one kind (melon if
     *   nextBoolean) in pattern nextInt(4): centre + east, centre + south, centre + east + south, centre + north-east;
     * 1 a ripe stem on farmland with, on each side, soil [farmland, dirt, grass, sand][nextInt(4)] under air;
     * 2 a stem (melon if nextBoolean, metadata nextInt(8)) on dirt - it cannot survive;
     * 3 nether wart (metadata nextInt(4)) on dirt - it cannot survive;
     * 4 a sapling (type nextInt(4), flagged if nextBoolean) on sand - it cannot survive;
     * 5 a 3x3 of jungle saplings on dirt: all flagged, or (if nextBoolean) only the centre flagged and the +x+z corner
     *   left out, so the centre's 2x2 search finds (0,-1) and (-1,0) but not (0,0);
     * 6 a flagged spruce sapling on grass with its 8 neighbours on grass holding
     *   [tall grass (1), dandelion, rose, oak sapling][nextInt(4)].
     */
    static void setups(net.minecraft.world.World world) {
        java.util.Random r = new java.util.Random(78);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        int[] soils = {60, 3, 2, 12};
        int[] plantIds = {31, 37, 38, 6};
        int[] plantMeta = {1, 0, 0, 0};
        for (int k = 0; k < 200; k++) {
            int x = sx - 40 + r.nextInt(81), z = sz - 40 + r.nextInt(81);
            int kind = r.nextInt(7);
            int y = top(world, x, z);
            if (y < 2 || y > 250) continue;
            if (kind == 0) {
                int stem = r.nextBoolean() ? 105 : 104;
                int pattern = r.nextInt(4);
                for (int a = -1; a <= 1; a++)
                    for (int b = -1; b <= 1; b++) {
                        boolean wet = r.nextBoolean();
                        world.setBlockWithMetadata(x + a, y, z + b, 0, 0, 3);
                        world.setBlockWithMetadata(x + a, y - 1, z + b, 60, wet ? 7 : 0, 3);
                    }
                world.setBlockWithMetadata(x, y, z, stem, 7, 3);
                if (pattern == 0 || pattern == 2) world.setBlockWithMetadata(x + 1, y, z, stem, 7, 3);
                if (pattern == 1 || pattern == 2) world.setBlockWithMetadata(x, y, z + 1, stem, 7, 3);
                if (pattern == 3) world.setBlockWithMetadata(x + 1, y, z - 1, stem, 7, 3);
            } else if (kind == 1) {
                int stem = r.nextBoolean() ? 105 : 104;
                int[][] sides = {{-1, 0}, {1, 0}, {0, -1}, {0, 1}};
                for (int[] d : sides) {
                    int soil = soils[r.nextInt(4)];
                    world.setBlockWithMetadata(x + d[0], y, z + d[1], 0, 0, 3);
                    world.setBlockWithMetadata(x + d[0], y - 1, z + d[1], soil, 0, 3);
                }
                world.setBlockWithMetadata(x, y - 1, z, 60, 7, 3);
                world.setBlockWithMetadata(x, y, z, stem, 7, 3);
            } else if (kind == 2) {
                int stem = r.nextBoolean() ? 105 : 104;
                int meta = r.nextInt(8);
                world.setBlockWithMetadata(x, y - 1, z, 3, 0, 3);
                world.setBlockWithMetadata(x, y, z, stem, meta, 3);
            } else if (kind == 3) {
                int meta = r.nextInt(4);
                world.setBlockWithMetadata(x, y - 1, z, 3, 0, 3);
                world.setBlockWithMetadata(x, y, z, 115, meta, 3);
            } else if (kind == 4) {
                int type = r.nextInt(4);
                boolean grown = r.nextBoolean();
                world.setBlockWithMetadata(x, y - 1, z, 12, 0, 3);
                world.setBlockWithMetadata(x, y, z, 6, type | (grown ? 8 : 0), 3);
            } else if (kind == 5) {
                boolean corner = r.nextBoolean();
                for (int a = 0; a < 3; a++)
                    for (int b = 0; b < 3; b++) {
                        world.setBlockWithMetadata(x + a, y, z + b, 0, 0, 3);
                        world.setBlockWithMetadata(x + a, y - 1, z + b, 3, 0, 3);
                        if (corner && a == 2 && b == 2) continue;
                        boolean flagged = !corner || (a == 1 && b == 1);
                        world.setBlockWithMetadata(x + a, y, z + b, 6, 3 | (flagged ? 8 : 0), 3);
                    }
            } else {
                for (int a = -1; a <= 1; a++)
                    for (int b = -1; b <= 1; b++) {
                        int p = (a == 0 && b == 0) ? -1 : r.nextInt(4);
                        world.setBlockWithMetadata(x + a, y, z + b, 0, 0, 3);
                        world.setBlockWithMetadata(x + a, y - 1, z + b, 2, 0, 3);
                        if (p >= 0) world.setBlockWithMetadata(x + a, y, z + b, plantIds[p], plantMeta[p], 3);
                    }
                world.setBlockWithMetadata(x, y, z, 6, 1 | 8, 3);
            }
        }
    }

    /**
     * Falling-block targets for the "entities" option (Random(79), 160 set-ups within 40 blocks of spawn; y = the first
     * air above the column's top block; every set is setBlockWithMetadata flags 3): a target at y, kind nextInt(10):
     * 0 a fence (and, if nextBoolean, a second one at +x); 1 a snow layer of metadata nextInt(8); 2 a stone slab, top
     * half if nextBoolean; 3 a cobweb at y + 1; 4 white carpet; 5 soul sand; 6 farmland; 7 a torch; 8 a water source;
     * 9 water with a lily pad above; 10-12 a fence with stone / a pumpkin / a fence gate (metadata nextInt(8)) at +x;
     * 13 a cactus; 14 sand at y + 3 with carpet on it (it falls; the carpet breaks). Then (all kinds) sand or gravel
     * (nextBoolean) at y + 3 + nextInt(6): its onAdded schedules the tick that makes it fall.
     */
    static void fallSetups(net.minecraft.world.World world) {
        java.util.Random r = new java.util.Random(79);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 0; k < 160; k++) {
            int x = sx - 40 + r.nextInt(81), z = sz - 40 + r.nextInt(81);
            int kind = r.nextInt(15);
            int y = top(world, x, z);
            if (y < 2 || y > 240) continue;
            int t = y;
            if (kind == 0) {
                world.setBlockWithMetadata(x, y, z, 85, 0, 3);
                if (r.nextBoolean()) world.setBlockWithMetadata(x + 1, y, z, 85, 0, 3);
            } else if (kind == 1) {
                world.setBlockWithMetadata(x, y, z, 78, r.nextInt(8), 3);
            } else if (kind == 2) {
                world.setBlockWithMetadata(x, y, z, 44, r.nextBoolean() ? 8 : 0, 3);
            } else if (kind == 3) {
                world.setBlockWithMetadata(x, y + 1, z, 30, 0, 3);
                t = y + 1;
            } else if (kind == 4) {
                world.setBlockWithMetadata(x, y, z, 171, 0, 3);
            } else if (kind == 5) {
                world.setBlockWithMetadata(x, y, z, 88, 0, 3);
            } else if (kind == 6) {
                world.setBlockWithMetadata(x, y, z, 60, 0, 3);
            } else if (kind == 7) {
                world.setBlockWithMetadata(x, y, z, 50, 0, 3);
            } else if (kind == 8) {
                world.setBlockWithMetadata(x, y, z, 9, 0, 3);
            } else if (kind == 9) {
                world.setBlockWithMetadata(x, y, z, 9, 0, 3);
                world.setBlockWithMetadata(x, y + 1, z, 111, 0, 3);
                t = y + 1;
            } else if (kind <= 12) {
                world.setBlockWithMetadata(x, y, z, 85, 0, 3);
                if (kind == 10) world.setBlockWithMetadata(x + 1, y, z, 1, 0, 3);
                else if (kind == 11) world.setBlockWithMetadata(x + 1, y, z, 86, 0, 3);
                else world.setBlockWithMetadata(x + 1, y, z, 107, r.nextInt(8), 3);
            } else if (kind == 13) {
                world.setBlockWithMetadata(x, y, z, 81, 0, 3);
            } else {
                world.setBlockWithMetadata(x, y + 3, z, 12, 0, 3);
                world.setBlockWithMetadata(x, y + 4, z, 171, 0, 3);
                t = y + 4;
            }
            int block = r.nextBoolean() ? 12 : 13;
            world.setBlockWithMetadata(x, t + 3 + r.nextInt(6), z, block, 0, 3);
        }
    }

    /**
     * Option "tnt" (with the entity ticks): 40 explosion sites (Random(83)) within 40 blocks of spawn, at y = the first
     * air above the column's top block; a primed TNT entity at (x + 0.5, y, z + 0.5) (fuse 80; its motion pinned by
     * ItemPinner), kind nextInt(6): 0 alone; 1 a TNT block at x + 2 (set off by the blast, random fuse); 2 three
     * cobblestone items around it; 3 sand at y + 4 above it; 4 a second TNT entity at z + 1; 5 a block of redstone at
     * z + 3 and a TNT block at z + 4 (powered when placed: it ignites at once, fuse 80); 6 (kind = nextInt(7)) blocks
     * between the TNT and cobblestone items to ray trace through: stairs (metadata nextInt(8)) at x + 1 with a wall at
     * x + 2 and cake (metadata nextInt(6)) above the stairs, items at x + 3.5 (y + 0.5 and y + 1.2); stairs
     * (nextInt(8)) at z - 1 with an infested block (metadata nextInt(3)) at z - 2 and a redstone lamp above the stairs,
     * an item at z - 3.5; 7 (kind = nextInt(8)) a shaped block at x + 1 - type nextInt(3): stairs (metadata nextInt(8)),
     * cake (nextInt(6)) or two walls (z and z + 1) - with six items of different kinds (stone, planks, dirt, sand, gravel,
     * cobblestone: no merging) at x + 2.2 + 0.4 * (j % 3), z + 0.5 + 0.45 * (j - 2.5), whose blast densities differ
     * with the shape. Blocks are set with flags 3.
     */
    static void tntSetups(net.minecraft.world.World world) {
        java.util.Random r = new java.util.Random(83);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 0; k < 40; k++) {
            int x = sx - 40 + r.nextInt(81), z = sz - 40 + r.nextInt(81);
            int kind = r.nextInt(8);
            int y = top(world, x, z);
            if (y < 2 || y > 240) continue;
            world.addEntity(new net.minecraft.entity.PrimedTntEntity(world, x + 0.5, y, z + 0.5, null));
            if (kind == 7) {
                int type = r.nextInt(3);
                if (type == 0) world.setBlockWithMetadata(x + 1, y, z, 53, r.nextInt(8), 3);
                else if (type == 1) world.setBlockWithMetadata(x + 1, y, z, 92, r.nextInt(6), 3);
                else {
                    world.setBlockWithMetadata(x + 1, y, z, 139, 0, 3);
                    world.setBlockWithMetadata(x + 1, y, z + 1, 139, 0, 3);
                }
                int[] ids = {1, 5, 3, 12, 13, 4};
                for (int j = 0; j < 6; j++) item(world, x + 2.2 + 0.4 * (j % 3), y + 0.5, z + 0.5 + 0.45 * (j - 2.5), ids[j], 1, 0);
            } else if (kind == 6) {
                world.setBlockWithMetadata(x + 1, y, z, 53, r.nextInt(8), 3);
                world.setBlockWithMetadata(x + 2, y, z, 139, 0, 3);
                world.setBlockWithMetadata(x + 1, y + 1, z, 92, r.nextInt(6), 3);
                item(world, x + 3.5, y + 0.5, z + 0.5, 4, 1, 0);
                item(world, x + 3.5, y + 1.2, z + 0.5, 4, 2, 0);
                world.setBlockWithMetadata(x, y, z - 1, 53, r.nextInt(8), 3);
                world.setBlockWithMetadata(x, y, z - 2, 97, r.nextInt(3), 3);
                world.setBlockWithMetadata(x, y + 1, z - 1, 123, 0, 3);
                item(world, x + 0.5, y + 0.5, z - 3.5, 4, 3, 0);
            } else if (kind == 1) world.setBlockWithMetadata(x + 2, y, z, 46, 0, 3);
            else if (kind == 2) {
                item(world, x + 1.5, y + 0.5, z + 0.5, 4, 1, 0);
                item(world, x - 0.5, y + 0.5, z + 0.5, 4, 2, 0);
                item(world, x + 0.5, y + 0.5, z + 2.5, 4, 3, 0);
            } else if (kind == 3) world.setBlockWithMetadata(x, y + 4, z, 12, 0, 3);
            else if (kind == 4) world.addEntity(new net.minecraft.entity.PrimedTntEntity(world, x + 0.5, y, z + 1.5, null));
            else if (kind == 5) {
                world.setBlockWithMetadata(x, y, z + 3, 152, 0, 3);
                world.setBlockWithMetadata(x, y, z + 4, 46, 0, 3);
            }
        }
    }

    /**
     * Option "firetnt" (with the entity ticks; the TNT state lines as for "tnt"): 48 sites (Random(85)) within 40 blocks
     * of spawn at y = the first air above the column's top block, kind nextInt(5), all blocks set with flags 3, TNT
     * first and the fire (FireBlock.onAdded: first tick in 30 + nextInt(10)) last: 0 TNT at x + 1; 1 TNT at x + 1 and
     * x + 1, y + 1 with planks at x - 1; 2 TNT at x - 1 and x + 1; 3 three TNT stacked above the fire; 4 a row of four
     * TNT at x + 1 .. x + 4. Fire burns TNT (burn chance 100 of 300): TntBlock.onBroken(1) primes it, fuse 80.
     */
    static void fireTntSetups(net.minecraft.world.World world) {
        java.util.Random r = new java.util.Random(85);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 0; k < 48; k++) {
            int x = sx - 40 + r.nextInt(81), z = sz - 40 + r.nextInt(81);
            int kind = r.nextInt(8);
            int y = top(world, x, z);
            if (y < 2 || y > 240) continue;
            if (kind == 7) {
                // as kind 5 with a third row: lapis / gold / iron / diamond / emerald / coal blocks, bricks, netherrack, soul sand,
                // nether bricks and fence, end stone, hardened clay (plain and stained), nether quartz ore, quartz blocks, stairs
                world.setBlockWithMetadata(x + 1, y, z, 46, 0, 3);
                int[][] row = {{22, 0}, {41, 0}, {42, 0}, {45, 0}, {57, 0}, {87, 0}, {88, 0}, {112, 0}, {121, 0}, {133, 0},
                        {172, 0}, {173, 0}, {159, 3}, {155, 0}, {155, 3}, {155, 1}, {153, 0}, {113, 0}, {114, 0}, {156, 0}};
                for (int i = 0; i < row.length; i++)
                    world.setBlockWithMetadata(x - 2 + i % 6, y + i / 6 - 1, z + 1 + (i % 2), row[i][0], row[i][1], 3);
            } else if (kind == 6) {
                // as kind 5 with the second row: spawner, iron bars, glass pane, melon, pumpkin, jack o'lantern, huge mushrooms,
                // mycelium, farmland, stone bricks, hay, sponge
                world.setBlockWithMetadata(x + 1, y, z, 46, 0, 3);
                int[][] row = {{52, 0}, {101, 0}, {102, 0}, {103, 0}, {86, 0}, {91, 0}, {99, 14}, {100, 14}, {110, 0}, {60, 0},
                        {98, 2}, {170, 0}, {19, 0}};
                for (int i = 0; i < row.length; i++)
                    world.setBlockWithMetadata(x - 2 + i % 6, y + i / 6 - 1, z + 1 + (i % 2), row[i][0], row[i][1], 3);
            } else if (kind == 5) {
                // TNT at x + 1 and a row of drop-rule targets at z + 1 .. z + 2: ores, sandstone, planks, slabs, wool, ...
                world.setBlockWithMetadata(x + 1, y, z, 46, 0, 3);
                int[][] row = {{21, 0}, {16, 0}, {56, 0}, {73, 0}, {74, 0}, {15, 0}, {14, 0}, {129, 0},
                        {24, 1}, {24, 2}, {5, 1}, {5, 3}, {44, 3}, {43, 2}, {126, 1}, {35, 11}, {47, 0}, {89, 0}, {20, 0}, {53, 0}};
                for (int i = 0; i < row.length; i++)
                    world.setBlockWithMetadata(x - 2 + i % 6, y + i / 6 - 1, z + 1 + (i % 2), row[i][0], row[i][1], 3);
            } else if (kind == 0) world.setBlockWithMetadata(x + 1, y, z, 46, 0, 3);
            else if (kind == 1) {
                world.setBlockWithMetadata(x + 1, y, z, 46, 0, 3);
                world.setBlockWithMetadata(x + 1, y + 1, z, 46, 0, 3);
                world.setBlockWithMetadata(x - 1, y, z, 5, 0, 3);
            } else if (kind == 2) {
                world.setBlockWithMetadata(x - 1, y, z, 46, 0, 3);
                world.setBlockWithMetadata(x + 1, y, z, 46, 0, 3);
            } else if (kind == 3) {
                for (int d = 1; d <= 3; d++) world.setBlockWithMetadata(x, y + d, z, 46, 0, 3);
            } else {
                for (int d = 1; d <= 4; d++) world.setBlockWithMetadata(x + d, y, z, 46, 0, 3);
            }
            world.setBlockWithMetadata(x, y, z, 51, 0, 3);
        }
    }

    /**
     * Option "rails" (after "player"; arguments `ticks n player rails`): 40 rail lines (Random(87)) within 40 blocks of
     * spawn. Per line: x, z (81 each), axis nextInt(2) (0 along x, 1 along z), length 4 + nextInt(12), nextInt(3) (0 flat, 1 rising towards +x / +z one block every 3 cells, 2 falling), nextInt(3) == 0 (a pure line: all powered rails, metadata 0 - the per-cell draws are still made), then per cell the kind nextInt(8) (0-3 and 7 powered rail, 4 rail, 5 activator rail,
     * 6 detector rail) and nextInt(4) (0: metadata 8 on powered / activator / detector rails, else 0); the power
     * nextInt(3) (0 none, 1 a redstone block beside cell nextInt(length), 2 one past the last cell), the power change nextInt(3)
     * (0 never, 1 before tick 3, 2 before tick 8) and nextBoolean (power returns 5 ticks later; else the middle cell is removed 1 tick later for change 2, the stone under it 2 ticks later for change 1). The line is at y = the
     * first air above the column's top block; every cell gets cobblestone below it (flags 3) and is set with flags 3 in order.
     * The power block is set last. The block changes use the piston machines' action list.
     */
    static void railSetups(net.minecraft.world.World world) {
        java.util.Random r = new java.util.Random(87);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        int[] kinds = {27, 27, 27, 27, 66, 157, 28, 27};
        for (int k = 0; k < 40; k++) {
            int x = sx - 40 + r.nextInt(81), z = sz - 40 + r.nextInt(81);
            int axis = r.nextInt(2);
            int len = 4 + r.nextInt(12);
            int slope = r.nextInt(3);
            boolean pure = r.nextInt(3) == 0;
            int[] type = new int[len], meta = new int[len];
            for (int i = 0; i < len; i++) {
                type[i] = kinds[r.nextInt(8)];
                int pb = r.nextInt(4);
                meta[i] = pb == 0 && type[i] != 66 ? 8 : 0;
                if (pure) {
                    type[i] = 27;
                    meta[i] = 0;
                }
            }
            int power = r.nextInt(3);
            int side = power == 1 ? r.nextInt(len) : 0;
            int change = r.nextInt(3);
            boolean back = r.nextBoolean();
            int y = top(world, x, z);
            if (y < 3 || y > 200) continue;
            int px = 0, py = 0, pz = 0, mx = 0, my = 0, mz = 0;
            for (int i = 0; i < len; i++) {
                int cx = axis == 0 ? x + i : x, cz = axis == 0 ? z : z + i;
                int cy = y + (slope == 1 ? i / 3 : slope == 2 ? (len - 1 - i) / 3 : 0);
                if (i == len / 2) {
                    mx = cx;
                    my = cy;
                    mz = cz;
                }
                world.setBlockWithMetadata(cx, cy - 1, cz, 4, 0, 3);
                world.setBlockWithMetadata(cx, cy, cz, type[i], meta[i], 3);
                if (power == 1 && i == side) {
                    px = axis == 0 ? cx : cx + 1;
                    pz = axis == 0 ? cz + 1 : cz;
                    py = cy;
                }
                if (power == 2 && i == len - 1) {
                    px = axis == 0 ? cx + 1 : cx;
                    pz = axis == 0 ? cz : cz + 1;
                    py = cy;
                }
            }
            if (power != 0) {
                world.setBlockWithMetadata(px, py, pz, 152, 0, 3);
                if (change != 0) {
                    int t = change == 1 ? 3 : 8;
                    timedActions.add(new int[]{t, px, py, pz, 0});
                    if (back) timedActions.add(new int[]{t + 5, px, py, pz, 152});
                    else if (change == 2) timedActions.add(new int[]{t + 1, mx, my, mz, 0});
                    else timedActions.add(new int[]{t + 2, mx, my - 1, mz, 0});
                }
            }
        }
    }

    /** Timed block changes of the circuit areas: {tick, x, y, z, block, metadata}, set (flags 3) before that tick runs. */
    static final java.util.List<int[]> circuitActs = new java.util.ArrayList<int[]>();
    /** The circuit areas' corners (x, z). */
    static final java.util.List<int[]> circuitAreas = new java.util.ArrayList<int[]>();

    /**
     * Option "circuits" (`ticks n circuits`, no player, no entity ticks): 60 random redstone areas (Random(88)) on
     * stone platforms at y 199, 8 x 8 cells at y 200 (and a second layer at y 201 above stone cells), spaced 11 apart
     * (10 columns, from spawn - 60 / spawn - 40). Everything placed is written to the golden (the Rust test replays the records, nothing is
     * mirrored): circarea x z; circset x y z id meta (flags 3, in order; the platform first: stone at y 199 over
     * x - 1 .. x + 12, z - 1 .. z + 12); circact tick x y z id meta (8 per area, before that tick; every 6th area also a repeater clock); and after every tick
     * circhash tick l:hash (blocks and metadata over the areas, y 199..202). Cells: air, wire, stone, repeaters (any
     * metadata), lit / unlit redstone torches on the floor, redstone blocks, lamps, levers; the second layer wire,
     * torches, repeaters and stone.
     */
    static Object rf2(net.minecraft.world.World world) throws Exception {
        java.lang.reflect.Field f = Names.field(net.minecraft.world.World.class, "random");
        f.setAccessible(true);
        return f.get(world);
    }

    static void circuitSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(88);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        final int N = 8;
        for (int k = 0; k < 108; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            circuitAreas.add(new int[]{ax, az});
            lines.add("circarea i:" + ax + " i:" + az + " i:" + N);
            for (int x = ax - 1; x <= ax + N; x++)
                for (int z = az - 1; z <= az + N; z++) set(world, lines, x, 199, z, 1, 0);
            if (k >= 60) {
                comparatorArea(world, lines, r, ax, az);
                continue;
            }
            int[][] l1 = new int[N * N][];
            for (int dx = 0; dx < N; dx++)
                for (int dz = 0; dz < N; dz++) {
                    int p = r.nextInt(100);
                    int id = 0, meta = 0;
                    if (p < 20) id = 0;
                    else if (p < 48) id = 55;
                    else if (p < 66) id = 1;
                    else if (p < 74) { id = 93; meta = r.nextInt(16); }
                    else if (p < 82) { id = 76; meta = r.nextBoolean() ? 5 : 0; }
                    else if (p < 85) { id = 75; meta = r.nextBoolean() ? 5 : 0; }
                    else if (p < 88) id = 152;
                    else if (p < 92) id = 123;
                    else if (p < 96) { id = 69; meta = (r.nextBoolean() ? 5 : 6) | (r.nextBoolean() ? 8 : 0); }
                    else id = 0;
                    l1[dx * N + dz] = new int[]{id, meta};
                    if (id != 0) set(world, lines, ax + dx, 200, az + dz, id, meta);
                }
            for (int dx = 0; dx < N; dx++)
                for (int dz = 0; dz < N; dz++) {
                    if (l1[dx * N + dz][0] != 1) continue;
                    int p = r.nextInt(100);
                    int id = 0, meta = 0;
                    if (p < 40) id = 55;
                    else if (p < 55) { id = 76; meta = 5; }
                    else if (p < 65) { id = 93; meta = r.nextInt(16); }
                    else if (p < 75) id = 1;
                    if (id != 0) set(world, lines, ax + dx, 201, az + dz, id, meta);
                }
            if (k % 6 == 0) {
                // a repeater clock: a 4 x 4 ring of corner wires and pairs of repeaters (random delays) passing a pulse
                // clockwise, lit by a redstone block placed beside a corner at tick 2 and removed at tick 4
                int ox = ax + 2, oz = az + 2;
                for (int dx = 0; dx < 4; dx++)
                    for (int dz = 0; dz < 4; dz++) {
                        set(world, lines, ox + dx, 201, oz + dz, 0, 0);
                        set(world, lines, ox + dx, 200, oz + dz, 0, 0);
                    }
                int[][] ring = {{0, 0, 55, 0}, {1, 0, 93, 1}, {2, 0, 93, 1}, {3, 0, 55, 0}, {3, 1, 93, 2}, {3, 2, 93, 2}, {3, 3, 55, 0},
                        {2, 3, 93, 3}, {1, 3, 93, 3}, {0, 3, 55, 0}, {0, 2, 93, 0}, {0, 1, 93, 0}};
                for (int[] c : ring) set(world, lines, ox + c[0], 200, oz + c[1], c[2], c[2] == 93 ? c[3] | (r.nextInt(4) << 2) : 0);
                circuitActs.add(new int[]{2, ox - 1, 200, oz, 152, 0});
                lines.add("circact i:2 i:" + (ox - 1) + " i:200 i:" + oz + " i:152 i:0");
                circuitActs.add(new int[]{4, ox - 1, 200, oz, 0, 0});
                lines.add("circact i:4 i:" + (ox - 1) + " i:200 i:" + oz + " i:0 i:0");
            }
            if (k % 6 == 1 || k % 6 == 4) {
                // a torch driven fast enough to burn out: a torch on the west face of a stone block S; S is powered by a
                // wire on top of it (k % 6 == 1) or by a repeater beside it (k % 6 == 4), and a redstone block next to
                // the wire / behind the repeater is switched every 2 / 4 ticks (the torch toggles every 2 / 4 ticks;
                // eight lit -> unlit toggles within 60 ticks burn it out)
                int ox = ax + 2, oz = az + 2;
                for (int dx = -1; dx <= 5; dx++)
                    for (int dz = -1; dz <= 3; dz++) {
                        set(world, lines, ox + dx, 201, oz + dz, 0, 0);
                        set(world, lines, ox + dx, 200, oz + dz, 0, 0);
                    }
                set(world, lines, ox + 1, 200, oz + 1, 1, 0);
                set(world, lines, ox, 200, oz + 1, 76, 0);
                int rx, step, until;
                if (k % 6 == 1) {
                    set(world, lines, ox + 1, 201, oz + 1, 55, 0);
                    rx = ox + 2;
                    step = 3;
                    until = 66;
                } else {
                    set(world, lines, ox + 2, 200, oz + 1, 93, 3);
                    rx = ox + 3;
                    step = 3;
                    until = 66;
                }
                int ry = k % 6 == 1 ? 201 : 200;
                for (int t = 2, on = 1; t <= until; t += step, on ^= 1) {
                    circuitActs.add(new int[]{t, rx, ry, oz + 1, on == 1 ? 152 : 0, 0});
                    lines.add("circact i:" + t + " i:" + rx + " i:" + ry + " i:" + (oz + 1) + " i:" + (on == 1 ? 152 : 0) + " i:0");
                }
            }
            if (k % 6 == 2 || k % 6 == 5) {
                // a locked repeater: R (east) with a powered repeater at its side (so it is locked while that is on); the
                // input and the side power are redstone blocks switched at fixed ticks
                int ox = ax + 2, oz = az + 2;
                clear4(world, lines, ox, oz);
                set(world, lines, ox + 1, 200, oz + 1, 93, 1 | (r.nextInt(4) << 2));
                set(world, lines, ox + 1, 200, oz + 2, 93, 0 | (r.nextInt(4) << 2));
                set(world, lines, ox + 2, 200, oz + 1, 55, 0);
                int[][] acts = {{2, ox, oz + 1, 152}, {7, ox, oz + 1, 0}, {10, ox, oz + 1, 152}, {16, ox, oz + 1, 0}, {3, ox + 1, oz + 3, 152}, {14, ox + 1, oz + 3, 0}, {20, ox, oz + 1, 152}, {26, ox, oz + 1, 0}};
                for (int[] a : acts) {
                    circuitActs.add(new int[]{a[0], a[1], 200, a[2], a[3], 0});
                    lines.add("circact i:" + a[0] + " i:" + a[1] + " i:200 i:" + a[2] + " i:" + a[3] + " i:0");
                }
            }
            // (the motif areas get no random changes: they would disturb the motif)
            for (int j = 0; j < (k % 6 == 0 || k % 6 == 3 ? 8 : 0); j++) {
                int t = 1 + r.nextInt(150);
                int x = ax + r.nextInt(N), z = az + r.nextInt(N);
                int what = r.nextInt(3);
                int id = what == 0 ? 152 : what == 1 ? 0 : 1;
                circuitActs.add(new int[]{t, x, 200, z, id, 0});
                lines.add("circact i:" + t + " i:" + x + " i:200 i:" + z + " i:" + id + " i:0");
            }
        }
    }

    /**
     * Option "furnaces" (with the entity ticks; set-ups recorded like "circuits"): 40 areas of 8 x 8 cells (Random(89)) with
     * two furnaces each (x + 5, z + 3 and z + 6; the first with a comparator at x + 4 and a lamp at x + 3), random input
     * (smeltable items, mostly 1..4, sometimes 64), fuel (planks, wooden slab, stick, coal, lava bucket, sapling, blaze rod,
     * coal block, wooden sword, log, or a non-fuel), sometimes a pre-filled output (matching or not, up to a full stack), and
     * two timed slot changes each within 500 ticks.
     */
    static void furnaceSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(89);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        final int N = 8;
        int[] smelt = {15, 14, 56, 12, 319, 363, 4, 337, 82, 81, 17, 129, 392, 87, 16, 73, 21, 153, 349, 365};
        int[] fuels = {5, 126, 280, 263, 327, 6, 369, 173, 268, 17, 4, 35};
        int[] outs = {265, 1, 20, 336, 263, 266};
        for (int k = 0; k < 40; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            circuitAreas.add(new int[]{ax, az});
            lines.add("circarea i:" + ax + " i:" + az + " i:" + N);
            for (int x = ax - 1; x <= ax + N; x++)
                for (int z = az - 1; z <= az + N; z++) set(world, lines, x, 199, z, 1, 0);
            for (int f = 0; f < 2; f++) {
                int fx = ax + 5, fz = az + 3 + 3 * f;
                set(world, lines, fx, 200, fz, 61, 0);
                if (f == 0) {
                    set(world, lines, fx - 1, 200, fz, 149, 3 | (r.nextBoolean() ? 4 : 0));
                    set(world, lines, fx - 2, 200, fz, 123, 0);
                }
                if (r.nextInt(5) != 0) putItem(world, lines, 0, fx, 200, fz, 0, smelt[r.nextInt(smelt.length)], r.nextInt(6) == 0 ? 64 : 1 + r.nextInt(4));
                int fuel = fuels[r.nextInt(fuels.length)];
                if (r.nextInt(6) != 0) putItem(world, lines, 0, fx, 200, fz, 1, fuel, (fuel == 327 || fuel == 268) ? 1 : 1 + r.nextInt(3));
                if (r.nextInt(4) == 0) putItem(world, lines, 0, fx, 200, fz, 2, outs[r.nextInt(outs.length)], r.nextInt(3) == 0 ? 64 : 1 + r.nextInt(30));
                for (int j = 0; j < 2; j++) {
                    int t = 1 + r.nextInt(500);
                    if (r.nextBoolean()) putItem(world, lines, t, fx, 200, fz, 0, smelt[r.nextInt(smelt.length)], 1 + r.nextInt(3));
                    else {
                        int fu = fuels[r.nextInt(fuels.length)];
                        putItem(world, lines, t, fx, 200, fz, 1, fu, (fu == 327 || fu == 268) ? 1 : 1 + r.nextInt(3));
                    }
                }
            }
        }
    }

    /** Sets a dispenser's (or dropper's) own Random, `new Random()` in vanilla, to a recorded seed. */
    static void pinDispenser(net.minecraft.world.World world, java.util.List<String> lines, int x, int y, int z, long seed) {
        try {
            java.lang.reflect.Field f = Names.field(net.minecraft.block.entity.DispenserBlockEntity.class, "random");
            f.setAccessible(true);
            f.set(world.getBlockEntity(x, y, z), new java.util.Random(seed));
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
        lines.add("circpin i:" + x + " i:" + y + " i:" + z + " l:" + seed);
    }

    /**
     * Option "dispensers" (with the entity ticks; set-ups recorded like "circuits"): 40 areas (Random(92)), two blocks
     * each - a dispenser or a dropper, facing 1..5 at random, its own Random pinned (seed 5000 + n) - filled with random
     * items (stone, cobblestone, sand, sticks, coal, logs, planks; dispensers also flint and steel), powered by a redstone
     * block placed and removed at random ticks on the side away from the face. Droppers face a chest, a hopper or air.
     */
    static final java.util.List<int[]> dispenserTargets = new java.util.ArrayList<int[]>();
    static final java.util.List<int[]> batSpawns = new java.util.ArrayList<int[]>();
    static final java.util.List<int[]> chickenSpawns = new java.util.ArrayList<int[]>();

    static void spawnChicken(net.minecraft.world.World world, int[] c) {
        int kind = c.length > 4 ? c[4] : 0;
        net.minecraft.entity.Entity e = kind == 0 ? new net.minecraft.entity.living.mob.passive.animal.ChickenEntity(world)
                : kind == 1 ? new net.minecraft.entity.living.mob.passive.animal.PigEntity(world)
                : kind == 2 ? new net.minecraft.entity.living.mob.passive.animal.CowEntity(world)
                : kind == 3 ? new net.minecraft.entity.living.mob.passive.animal.SheepEntity(world)
                : kind == 4 ? new net.minecraft.entity.living.mob.monster.ZombieEntity(world)
                : kind == 5 ? new net.minecraft.entity.living.mob.monster.SkeletonEntity(world)
                : kind == 7 ? new net.minecraft.entity.living.mob.monster.SpiderEntity(world)
                : kind == 8 ? new net.minecraft.entity.living.mob.water.SquidEntity(world)
                : new net.minecraft.entity.living.mob.monster.CreeperEntity(world);
        e.setPosition(c[1] + 0.5, c[2], c[3] + 0.5);
        world.addEntity(e);
    }

    /**
     * The chicken pens of option "chickens" (Random(97)): 12 pens, a 7 x 7 floor of grass or stone at y 200 inside a
     * 2-high stone wall, with stone blocks, bottom slabs, tall grass, fence posts and a small pool; 2 to 4 chickens
     * each, spawned in waves (ticks 0, 100, 200, 300: wandering stops 100 ticks after a mob's first, D75).
     */
    /**
     * The animal pens of option "animals" (Random(98)): as the chicken pens, one kind per pen (a chicken, a pig and a cow
     * pen, then three sheep pens, twice), more tall grass; 2 to 4 animals each (sheep 4 to 6), in waves (D76).
     */
    static void animalSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(98);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 80; k < 92; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            int kind = k % 6 < 3 ? k % 6 : 3; // half the pens hold sheep (eating grass is rare)
            for (int x = ax; x <= ax + 8; x++)
                for (int z = az; z <= az + 8; z++) {
                    boolean wall = x == ax || x == ax + 8 || z == az || z == az + 8;
                    set(world, lines, x, 199, z, 1, 0);
                    set(world, lines, x, 200, z, wall || r.nextInt(5) == 0 ? 1 : 2, 0);
                    if (wall) {
                        set(world, lines, x, 201, z, 1, 0);
                        set(world, lines, x, 202, z, 1, 0);
                    } else if (r.nextInt(6) == 0) set(world, lines, x, 201, z, 31, 1);
                }
            int obstacles = r.nextInt(5);
            for (int j = 0; j < obstacles; j++) {
                int x = ax + 1 + r.nextInt(7), z = az + 1 + r.nextInt(7);
                int[] ids = {1, 44, 85};
                int id = ids[r.nextInt(3)];
                set(world, lines, x, 201, z, id, 0);
            }
            if (r.nextInt(3) == 0) {
                int x = ax + 1 + r.nextInt(6), z = az + 1 + r.nextInt(6);
                for (int dx = 0; dx < 2; dx++)
                    for (int dz = 0; dz < 2; dz++) {
                        set(world, lines, x + dx, 201, z + dz, 0, 0);
                        set(world, lines, x + dx, 200, z + dz, 9, 0);
                    }
            }
            int n = (kind == 3 ? 4 : 2) + r.nextInt(3);
            for (int j = 0; j < n; j++) {
                int t = 150 * r.nextInt(7);
                int x = ax + 2 + r.nextInt(5), z = az + 2 + r.nextInt(5);
                // a third start in the air: fall damage, deaths (D77)
                int y = 201 + (r.nextInt(3) == 0 ? 3 + r.nextInt(12) : 0);
                chickenSpawns.add(new int[]{t, x, y, z, kind});
                lines.add("circchicken i:" + t + " i:" + x + " i:" + y + " i:" + z + " i:" + kind);
            }
        }
    }

    /**
     * The zombie pens of option "zombies" (Random(99)): 12 walled pens; half roofed (shade), some with a pool, some
     * with a cactus on sand; 2 to 4 zombies each, in waves up to tick 900 - in the sun they burn (D78).
     */
    static void zombieSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(99);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 80; k < 92; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            boolean roof = k % 2 == 0;
            for (int x = ax; x <= ax + 8; x++)
                for (int z = az; z <= az + 8; z++) {
                    boolean wall = x == ax || x == ax + 8 || z == az || z == az + 8;
                    set(world, lines, x, 199, z, 1, 0);
                    set(world, lines, x, 200, z, wall || r.nextInt(5) == 0 ? 1 : 2, 0);
                    if (wall) {
                        set(world, lines, x, 201, z, 1, 0);
                        set(world, lines, x, 202, z, 1, 0);
                        set(world, lines, x, 203, z, 1, 0);
                    }
                    if (roof) set(world, lines, x, 204, z, 1, 0);
                }
            int extra = r.nextInt(3);
            if (extra == 1) {
                int x = ax + 1 + r.nextInt(6), z = az + 1 + r.nextInt(6);
                for (int dx = 0; dx < 2; dx++)
                    for (int dz = 0; dz < 2; dz++) set(world, lines, x + dx, 200, z + dz, 9, 0);
            } else if (extra == 2) {
                int x = ax + 2 + r.nextInt(5), z = az + 2 + r.nextInt(5);
                set(world, lines, x, 200, z, 12, 0);
                set(world, lines, x, 201, z, 81, 0);
            }
            int n = 2 + r.nextInt(3);
            for (int j = 0; j < n; j++) {
                int t = 150 * r.nextInt(7);
                int x = ax + 2 + r.nextInt(5), z = az + 2 + r.nextInt(5);
                chickenSpawns.add(new int[]{t, x, 201, z, 4});
                lines.add("circchicken i:" + t + " i:" + x + " i:201 i:" + z + " i:4");
            }
        }
    }

    /**
     * The monster pens of option "monsters" (Random(100)): 12 walled pens, skeletons and creepers in turn, every other
     * pair roofed, some pools; 2 to 4 each, a third dropped from 3 to 14 blocks up, in waves up to tick 900 (D79).
     */
    static void monsterSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(100);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 80; k < 92; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            int kind = k % 2 == 0 ? 5 : 6;
            boolean roof = (k / 2) % 2 == 0;
            for (int x = ax; x <= ax + 8; x++)
                for (int z = az; z <= az + 8; z++) {
                    boolean wall = x == ax || x == ax + 8 || z == az || z == az + 8;
                    set(world, lines, x, 199, z, 1, 0);
                    set(world, lines, x, 200, z, wall || r.nextInt(5) == 0 ? 1 : 2, 0);
                    if (wall) {
                        for (int y = 201; y <= 203; y++) set(world, lines, x, y, z, 1, 0);
                    }
                    if (roof) set(world, lines, x, 218, z, 1, 0);
                }
            if (r.nextInt(3) == 0) {
                int x = ax + 1 + r.nextInt(6), z = az + 1 + r.nextInt(6);
                for (int dx = 0; dx < 2; dx++)
                    for (int dz = 0; dz < 2; dz++) set(world, lines, x + dx, 200, z + dz, 9, 0);
            }
            int n = 2 + r.nextInt(3);
            for (int j = 0; j < n; j++) {
                int t = 150 * r.nextInt(7);
                int x = ax + 2 + r.nextInt(5), z = az + 2 + r.nextInt(5);
                int y = 201 + (r.nextInt(3) == 0 ? 3 + r.nextInt(12) : 0);
                chickenSpawns.add(new int[]{t, x, y, z, kind});
                lines.add("circchicken i:" + t + " i:" + x + " i:" + y + " i:" + z + " i:" + kind);
            }
        }
    }


    /** Timed block uses (levers, buttons, doors, trapdoors): {tick, x, y, z} - Block.use with no player (D81). */
    static final java.util.List<int[]> circuitUses = new java.util.ArrayList<int[]>();
    static long[] lastAreaHash;

    static void useBlock(net.minecraft.world.World world, int x, int y, int z) {
        int id = world.getBlock(x, y, z);
        if (id > 0) net.minecraft.block.Block.BY_ID[id].use(world, x, y, z, null, 1, 0.5F, 0.5F, 0.5F);
    }

    static void act(java.util.List<String> lines, int t, int x, int y, int z, int id, int meta) {
        circuitActs.add(new int[]{t, x, y, z, id, meta});
        lines.add("circact i:" + t + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    static void use(java.util.List<String> lines, int t, int x, int y, int z) {
        circuitUses.add(new int[]{t, x, y, z});
        lines.add("circuse i:" + t + " i:" + x + " i:" + y + " i:" + z);
    }

    static void drop(java.util.List<String> lines, int t, int x, int y, int z, int id, int count) {
        // an item entity at (x + 0.5, y + 1.25, z + 0.5) before tick t (circuitEntities / dropItem)
        int[] a = {t, x, y, z, id, count};
        circuitEntities.add(a);
        lines.add("circentity i:" + t + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + count);
    }

    /** A pulse on a redstone block at (x, y, z): on before tick t, off before tick t + len (set to air). */
    static void pulse(java.util.List<String> lines, int t, int len, int x, int y, int z) {
        act(lines, t, x, y, z, 152, 0);
        act(lines, t + len, x, y, z, 0, 0);
    }

    /**
     * Option "redstone" (D81; set-ups recorded like "circuits", with the entity ticks and the boot Random): 96 areas of
     * 8 x 8 cells, 16 contraption kinds (k % 16, six variants each by k / 16 and Random(101)), on a stone floor at y 199:
     * 0 quasi-connectivity of a piston (sources beside / into the cell above it, update-based activation by blocks placed
     * beside it later); 1 the same for a dispenser or dropper; 2 a sticky piston given 1, 2, 3, 4 and 10 tick pulses;
     * 3 pulse shaping (pulses of 1..8 ticks through repeaters of delay 1..4 and a torch, into lamps); 4 clocks (a
     * two-repeater loop, a subtracting-comparator loop, a torch-repeater loop that may burn out); 5 a piston pushing a
     * block carrying a wire / torch / lever / repeater / comparator, or a redstone block into a lamp's and another
     * piston's reach; 6 a double piston extender (the second piston powered by quasi-connectivity); 7 an Etho hopper
     * clock; 8 lamps on short pulses; 9 note blocks on stone / sand / glass / planks; 10 TNT ignited by redstone; 11
     * doors, trapdoors and fence gates by redstone and by use; 12 a lever and buttons used, a dispenser shooting arrows
     * into a wooden button; 13 pressure plates with items dropped on them; 14 tripwire with items; 15 daylight sensors.
     */
    static void redstoneSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(101);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        final int N = 8;
        int pins = 0;
        for (int k = 0; k < 96; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            circuitAreas.add(new int[]{ax, az});
            lines.add("circarea i:" + ax + " i:" + az + " i:" + N);
            for (int x = ax - 1; x <= ax + N; x++)
                for (int z = az - 1; z <= az + N; z++) set(world, lines, x, 199, z, 1, 0);
            int kind = k % 16, v = k / 16;
            int ox = ax, oz = az;
            switch (kind) {
                case 0: case 1: {
                    // the machine M at (ox + 3, 200, oz + 3) facing east; the cell above it stays air
                    int mx = ox + 3, mz = oz + 3;
                    boolean sticky = kind == 0 && r.nextBoolean();
                    int id = kind == 0 ? (sticky ? 33 : 29) : (v % 2 == 0 ? 23 : 158);
                    if (kind == 0 && r.nextBoolean()) set(world, lines, mx + 1, 200, mz, 1, 0); // something to push
                    if (kind == 1) set(world, lines, mx + 1, 200, mz, 54, 0); // a chest to drop into
                    set(world, lines, mx, 200, mz, id, 5);
                    if (kind == 1) {
                        lines.add("circmeta i:" + mx + " i:200 i:" + mz + " i:5");
                        world.setBlockMetadata(mx, 200, mz, 5, 2);
                        pinDispenser(world, lines, mx, 200, mz, 6000 + pins++);
                        int[] ids = {4, 262, 332, 1};
                        for (int j = 0; j < 3; j++) putItem(world, lines, 0, mx, 200, mz, r.nextInt(9), ids[r.nextInt(4)], 1 + r.nextInt(8));
                    }
                    int s = v % 4;
                    int px, py, pz; // the power source cell (a redstone block switched)
                    if (s == 0) {
                        // a redstone block beside the cell above M (no update reaches M)
                        px = mx; py = 201; pz = mz - 1;
                    } else if (s == 1) {
                        // a repeater on the block behind M, facing east into the cell above M
                        set(world, lines, mx - 1, 200, mz, 1, 0);
                        set(world, lines, mx - 2, 200, mz, 1, 0);
                        set(world, lines, mx - 1, 201, mz, 93, 1 | (r.nextInt(4) << 2));
                        px = mx - 2; py = 201; pz = mz;
                    } else if (s == 2) {
                        // a wire on the block behind M, pointing east into the cell above M
                        set(world, lines, mx - 1, 200, mz, 1, 0);
                        set(world, lines, mx - 2, 200, mz, 1, 0);
                        set(world, lines, mx - 1, 201, mz, 55, 0);
                        px = mx - 2; py = 201; pz = mz;
                    } else {
                        // a torch on the block behind M (lit unless that block is powered by a repeater)
                        set(world, lines, mx - 1, 200, mz, 1, 0);
                        set(world, lines, mx - 1, 201, mz, 76, 5);
                        set(world, lines, mx - 2, 200, mz, 93, 1);
                        px = mx - 3; py = 200; pz = mz;
                    }
                    int t0 = 2 + r.nextInt(3);
                    act(lines, t0, px, py, pz, 152, 0);
                    // an update beside M (a stone placed north of it) a while later, the source removed, another update
                    act(lines, t0 + 12, mx, 200, mz - 1, 1, 0);
                    act(lines, t0 + 30, px, py, pz, 0, 0);
                    act(lines, t0 + 44, mx, 200, mz - 1, 0, 0);
                    // and once more with the update first, then the power
                    act(lines, t0 + 60, mx, 200, mz + 1, 1, 0);
                    act(lines, t0 + 70, px, py, pz, 152, 0);
                    act(lines, t0 + 90, px, py, pz, 0, 0);
                    act(lines, t0 + 100, mx, 200, mz + 1, 0, 0);
                    break;
                }
                case 2: {
                    int mx = ox + 2, mz = oz + 3;
                    boolean sticky = v < 4;
                    set(world, lines, mx, 200, mz, sticky ? 33 : 29, 5);
                    set(world, lines, mx + 1, 200, mz, 1, 0);
                    if (v % 2 == 1) set(world, lines, mx + 2, 200, mz, 4, 0);
                    int[] lens = {1, 2, 3, 4, 10, 1, 2};
                    int t = 3;
                    for (int len : lens) {
                        pulse(lines, t, len, mx - 1, 200, mz);
                        t += 14 + r.nextInt(6);
                    }
                    break;
                }
                case 3: {
                    // lanes z = oz .. oz + 3: source, wire, repeater (delay 1..4), wire, lamp; lane oz + 5: a torch inverter
                    for (int lane = 0; lane < 4; lane++) {
                        int z = oz + lane;
                        set(world, lines, ox + 1, 200, z, 55, 0);
                        set(world, lines, ox + 2, 200, z, 93, 1 | (lane << 2));
                        set(world, lines, ox + 3, 200, z, 55, 0);
                        set(world, lines, ox + 4, 200, z, 123, 0);
                    }
                    set(world, lines, ox + 1, 200, oz + 5, 55, 0);
                    set(world, lines, ox + 2, 200, oz + 5, 1, 0);
                    set(world, lines, ox + 3, 200, oz + 5, 76, 1);
                    set(world, lines, ox + 4, 200, oz + 5, 55, 0);
                    set(world, lines, ox + 5, 200, oz + 5, 123, 0);
                    int[] lens = {1, 2, 3, 5, 8, 1, 4};
                    int t = 3;
                    for (int len : lens) {
                        for (int lane = 0; lane < 4; lane++) pulse(lines, t, len, ox, 200, oz + lane);
                        pulse(lines, t, len, ox, 200, oz + 5);
                        t += 16 + r.nextInt(8);
                    }
                    break;
                }
                case 4: {
                    // a two-repeater loop (delays d1, d2) started by a short pulse
                    int d1 = v % 2, d2 = (v / 2) % 2;
                    set(world, lines, ox + 1, 200, oz, 55, 0);
                    set(world, lines, ox + 1, 200, oz + 1, 55, 0);
                    set(world, lines, ox + 2, 200, oz, 93, 1 | (d1 << 2));
                    set(world, lines, ox + 2, 200, oz + 1, 93, 3 | (d2 << 2));
                    set(world, lines, ox + 3, 200, oz, 55, 0);
                    set(world, lines, ox + 3, 200, oz + 1, 55, 0);
                    pulse(lines, 3, 1 + (v % 3), ox, 200, oz);
                    // a subtracting comparator feeding its own side
                    set(world, lines, ox, 200, oz + 3, 152, 0);
                    set(world, lines, ox + 1, 200, oz + 3, 149, 1 | 4);
                    set(world, lines, ox + 2, 200, oz + 3, 55, 0);
                    set(world, lines, ox + 2, 200, oz + 4, 55, 0);
                    set(world, lines, ox + 1, 200, oz + 4, 55, 0);
                    // a torch-repeater loop: torch T on the west face of block B (ox + 7, oz + 6); its wire runs west,
                    // north, through a repeater (delay d) east, then south into B (a dead end pointing at it); the two
                    // runs are kept a cell apart. With a short delay the torch burns out.
                    int d = v % 4;
                    set(world, lines, ox + 7, 200, oz + 6, 1, 0);
                    set(world, lines, ox + 6, 200, oz + 6, 76, 2);
                    set(world, lines, ox + 5, 200, oz + 6, 55, 0);
                    set(world, lines, ox + 4, 200, oz + 6, 55, 0);
                    set(world, lines, ox + 4, 200, oz + 5, 55, 0);
                    set(world, lines, ox + 4, 200, oz + 4, 55, 0);
                    set(world, lines, ox + 5, 200, oz + 4, 93, 1 | (d << 2));
                    set(world, lines, ox + 6, 200, oz + 4, 55, 0);
                    set(world, lines, ox + 7, 200, oz + 4, 55, 0);
                    set(world, lines, ox + 7, 200, oz + 5, 55, 0);
                    break;
                }
                case 5: {
                    int mx = ox + 1, mz = oz + 2;
                    set(world, lines, mx, 200, mz, 29, 5);
                    set(world, lines, mx + 1, 200, mz, 1, 0);
                    int[][] tops = {{55, 0}, {76, 5}, {69, 5}, {93, 1}, {149, 1}, {0, 0}};
                    int[] top = tops[v];
                    if (top[0] != 0) set(world, lines, mx + 1, 201, mz, top[0], top[1]);
                    if (v == 5) {
                        // a redstone block pushed next to a lamp and a second piston
                        set(world, lines, mx + 1, 200, mz, 152, 0);
                        set(world, lines, mx + 3, 200, mz, 123, 0);
                        set(world, lines, mx + 2, 200, mz + 1, 29, 3);
                        set(world, lines, mx + 2, 200, mz + 2, 1, 0);
                    }
                    pulse(lines, 2, 30, mx - 1, 200, mz);
                    pulse(lines, 50, 20, mx - 1, 200, mz);
                    break;
                }
                case 6: {
                    // a double piston extender: sticky A pushes sticky B and the stone S; B is powered through the
                    // cell above it (quasi-connectivity, updated by A's moves), A by a redstone block behind it
                    int mx = ox + 1, mz = oz + 3;
                    set(world, lines, mx, 200, mz, 33, 5);
                    set(world, lines, mx + 1, 200, mz, v % 3 == 2 ? 29 : 33, 5);
                    set(world, lines, mx + 2, 200, mz, 1, 0);
                    int[][] seqs = {{2, 10, 20, 30}, {2, 3, 12, 13}, {2, 2, 14, 14}, {2, 4, 6, 8}, {2, 12, 12, 30}, {2, 10, 11, 12}};
                    int[] q = seqs[v];
                    act(lines, q[0], mx - 1, 200, mz, 152, 0);        // A on
                    act(lines, q[1], mx + 1, 201, mz + 1, 152, 0);    // B on (beside the cell above B)
                    act(lines, q[2], mx + 1, 201, mz + 1, 0, 0);      // B off
                    act(lines, q[3], mx - 1, 200, mz, 0, 0);          // A off
                    // again, the other way round
                    act(lines, 60, mx + 1, 201, mz + 1, 152, 0);
                    act(lines, 70, mx - 1, 200, mz, 152, 0);
                    act(lines, 80, mx - 1, 200, mz, 0, 0);
                    act(lines, 90, mx + 1, 201, mz + 1, 0, 0);
                    act(lines, 100, mx + 3, 200, mz, 1, 0);           // an update beside B's row
                    act(lines, 110, mx + 3, 200, mz, 0, 0);
                    break;
                }
                case 7: {
                    // hoppers A (east) and B (west) into each other, comparators reading them, each output wire ending
                    // pointing into the other hopper
                    int ax0 = ox + 2, bz = oz + 2;
                    set(world, lines, ax0, 200, bz, 154, 5);
                    set(world, lines, ax0 + 1, 200, bz, 154, 4);
                    set(world, lines, ax0, 200, bz - 1, 149, 0);
                    int[][] wa = {{ax0, bz - 2}, {ax0 + 1, bz - 2}, {ax0 + 2, bz - 2}, {ax0 + 3, bz - 2}, {ax0 + 3, bz - 1}, {ax0 + 3, bz}, {ax0 + 2, bz}};
                    for (int[] c : wa) set(world, lines, c[0], 200, c[1], 55, 0);
                    set(world, lines, ax0 + 1, 200, bz + 1, 149, 2);
                    int[][] wb = {{ax0 + 1, bz + 2}, {ax0, bz + 2}, {ax0 - 1, bz + 2}, {ax0 - 2, bz + 2}, {ax0 - 2, bz + 1}, {ax0 - 2, bz}, {ax0 - 1, bz}};
                    for (int[] c : wb) set(world, lines, c[0], 200, c[1], 55, 0);
                    int n = 1 + v;
                    putItem(world, lines, 0, ax0, 200, bz, 0, 4, n);
                    break;
                }
                case 8: {
                    // lamps: lane oz: wire -> lamp; lane oz + 2: wire -> stone -> lamp (through a block); lane oz + 4:
                    // a torch under a lamp, the torch's block powered by the wire
                    set(world, lines, ox + 1, 200, oz, 55, 0);
                    set(world, lines, ox + 2, 200, oz, 123, 0);
                    set(world, lines, ox + 1, 200, oz + 2, 55, 0);
                    set(world, lines, ox + 2, 200, oz + 2, 1, 0);
                    set(world, lines, ox + 3, 200, oz + 2, 123, 0);
                    set(world, lines, ox + 1, 200, oz + 4, 55, 0);
                    set(world, lines, ox + 2, 200, oz + 4, 1, 0);
                    set(world, lines, ox + 2, 201, oz + 4, 76, 5);
                    set(world, lines, ox + 2, 202, oz + 4, 123, 0);
                    int[] lens = {1, 2, 3, 6, 1, 1, 2};
                    int t = 3;
                    for (int len : lens) {
                        for (int lane = 0; lane <= 4; lane += 2) pulse(lines, t, len, ox, 200, oz + lane);
                        t += 12 + r.nextInt(4 + v);
                    }
                    break;
                }
                case 9: {
                    int[] bases = {1, 12, 20, 5};
                    for (int j = 0; j < 4; j++) {
                        int z = oz + 2 * j;
                        set(world, lines, ox + 3, 199, z, bases[(j + v) % 4], 0);
                        set(world, lines, ox + 3, 200, z, 25, 0);
                        set(world, lines, ox + 2, 200, z, 55, 0);
                        set(world, lines, ox + 1, 200, z, 55, 0);
                    }
                    int t = 3;
                    for (int j = 0; j < 6; j++) {
                        pulse(lines, t, 1 + r.nextInt(4), ox, 200, oz + 2 * (j % 4));
                        t += 5 + r.nextInt(10);
                    }
                    break;
                }
                case 10: {
                    int tx = ox + 4, tz = oz + 4;
                    set(world, lines, tx, 200, tz, 46, 0);
                    if (v % 2 == 0) {
                        set(world, lines, tx - 1, 200, tz, 55, 0);
                        set(world, lines, tx - 2, 200, tz, 55, 0);
                        act(lines, 4 + v, tx - 3, 200, tz, 152, 0);
                    } else {
                        act(lines, 4 + v, tx - 1, 200, tz, v == 1 ? 152 : 76, v == 1 ? 0 : 5);
                    }
                    break;
                }
                case 11: {
                    // a wooden door (lower / upper) at ox + 2, an iron door at ox + 5, a trapdoor at (ox + 2, 201, oz + 5)
                    // on the block east of it, a fence gate at (ox + 5, 200, oz + 5)
                    set(world, lines, ox + 2, 200, oz + 2, 64, v % 4);
                    set(world, lines, ox + 2, 201, oz + 2, 64, 8 | (v % 2));
                    set(world, lines, ox + 5, 200, oz + 2, 71, (v + 1) % 4);
                    set(world, lines, ox + 5, 201, oz + 2, 71, 8);
                    set(world, lines, ox + 3, 201, oz + 5, 1, 0);
                    set(world, lines, ox + 2, 201, oz + 5, 96, 2 | (v % 2 == 0 ? 8 : 0));
                    set(world, lines, ox + 5, 200, oz + 5, 107, v % 4);
                    int t = 3;
                    pulse(lines, t, 10, ox + 1, 200, oz + 2);          // the wooden door: a redstone block beside the lower half
                    pulse(lines, t + 15, 10, ox + 6, 201, oz + 2);     // the iron door: beside the upper half
                    pulse(lines, t + 30, 10, ox + 1, 201, oz + 5);     // the trapdoor
                    pulse(lines, t + 45, 10, ox + 6, 200, oz + 5);     // the gate
                    // a torch placed and removed beside the wooden door (a signal source neighbour that is not powering)
                    act(lines, t + 60, ox + 3, 200, oz + 2, 76, 5);
                    act(lines, t + 70, ox + 3, 200, oz + 2, 0, 0);
                    use(lines, t + 80, ox + 2, 200 + (v % 2), oz + 2);
                    use(lines, t + 85, ox + 2, 201, oz + 5);
                    use(lines, t + 90, ox + 5, 200, oz + 2);
                    pulse(lines, t + 95, 10, ox + 1, 200, oz + 2);
                    if (v >= 4) act(lines, t + 120, ox + 3, 201, oz + 5, 0, 0); // the trapdoor loses its block
                    break;
                }
                case 12: {
                    // a lever on the floor into a wire and a lamp; a stone button on a block, its lamp beyond; a wooden
                    // button shot at by a dispenser from the east
                    set(world, lines, ox + 1, 200, oz + 1, 69, 5 | (v % 2 == 0 ? 0 : 8));
                    set(world, lines, ox + 2, 200, oz + 1, 55, 0);
                    set(world, lines, ox + 3, 200, oz + 1, 123, 0);
                    set(world, lines, ox + 1, 199, oz, 123, 0); // beside the floor block the lever stands on
                    set(world, lines, ox + 3, 200, oz + 3, 1, 0);
                    set(world, lines, ox + 2, 200, oz + 3, 77, 2);
                    set(world, lines, ox + 4, 200, oz + 3, 123, 0);
                    set(world, lines, ox + 3, 200, oz + 5, 1, 0);
                    set(world, lines, ox + 4, 200, oz + 5, 143, 1);
                    set(world, lines, ox + 2, 200, oz + 5, 123, 0);
                    set(world, lines, ox + 7, 200, oz + 5, 23, 4);
                    lines.add("circmeta i:" + (ox + 7) + " i:200 i:" + (oz + 5) + " i:4");
                    world.setBlockMetadata(ox + 7, 200, oz + 5, 4, 2);
                    pinDispenser(world, lines, ox + 7, 200, oz + 5, 6000 + pins++);
                    putItem(world, lines, 0, ox + 7, 200, oz + 5, 4, 262, 2 + v);
                    use(lines, 3, ox + 1, 200, oz + 1);
                    use(lines, 20 + v, ox + 1, 200, oz + 1);
                    use(lines, 5, ox + 2, 200, oz + 3);
                    use(lines, 15 + v, ox + 2, 200, oz + 3);
                    use(lines, 60, ox + 2, 200, oz + 3);
                    pulse(lines, 8, 3, ox + 7, 201, oz + 5);
                    pulse(lines, 70 + 5 * v, 3, ox + 7, 201, oz + 5);
                    pulse(lines, 160, 3, ox + 7, 201, oz + 5);
                    break;
                }
                case 13: {
                    // plates power the floor block under them too: a lamp beside that block (y 199) shows it
                    int[] plates = {70, 72, 147, 148};
                    for (int j = 0; j < 4; j++) {
                        int x = ox + 2 * j;
                        set(world, lines, x, 200, oz + 2, plates[j]);
                        set(world, lines, x, 200, oz + 3, 55, 0);
                        set(world, lines, x, 200, oz + 4, 123, 0);
                        set(world, lines, x, 199, oz + 1, 123, 0);
                    }
                    int[] counts = {1, 20, 64, 15, 150};
                    for (int j = 0; j < 4; j++) {
                        int x = ox + 2 * j;
                        int t = 2 + r.nextInt(5);
                        drop(lines, t, x, 199, oz + 2, 4, counts[(j + v) % 5]);
                        if (r.nextInt(2) == 0) drop(lines, t + 30 + r.nextInt(40), x, 199, oz + 2, 1, counts[(j + v + 1) % 5]);
                        // the weighted plates get two full stacks later (sums that tell the weights apart)
                        if (j >= 2 && v % 2 == 0) {
                            drop(lines, t + 100, x, 199, oz + 2, 4, 64);
                            drop(lines, t + 101, x, 199, oz + 2, 1, 64);
                        }
                    }
                    break;
                }
                case 14: {
                    // hook A on the block at ox facing east, string ox + 2 .. ox + 5, hook B on the block at ox + 7; lamps
                    // beside the hooks' blocks
                    int z = oz + 3;
                    set(world, lines, ox, 200, z, 1, 0);
                    set(world, lines, ox + 7, 200, z, 1, 0);
                    set(world, lines, ox, 200, z + 1, 123, 0);
                    set(world, lines, ox + 7, 200, z + 1, 123, 0);
                    set(world, lines, ox + 1, 200, z, 131, 3);
                    set(world, lines, ox + 6, 200, z, 131, 1);
                    for (int x = ox + 2; x <= ox + 5; x++) set(world, lines, x, 200, z, 132, 0);
                    drop(lines, 4 + v, ox + 2 + r.nextInt(4), 199, z, 4, 1 + r.nextInt(3));
                    if (v % 2 == 0) drop(lines, 60 + v, ox + 2 + r.nextInt(4), 199, z, 1, 1);
                    if (v >= 4) act(lines, 90, ox + 3, 200, z, 0, 0); // the string cut
                    break;
                }
                case 15: {
                    set(world, lines, ox + 2, 200, oz + 2, 151, 0);
                    set(world, lines, ox + 3, 200, oz + 2, 123, 0);
                    set(world, lines, ox + 2, 200, oz + 3, 149, 2 | (v % 2 == 0 ? 0 : 4));
                    set(world, lines, ox + 2, 200, oz + 4, 55, 0);
                    set(world, lines, ox + 2, 200, oz + 5, 123, 0);
                    if (v >= 3) act(lines, 100, ox + 2, 202, oz + 2, 1, 0); // shaded later
                    break;
                }
            }
        }
    }

    private static void set(net.minecraft.world.World world, java.util.List<String> lines, int x, int y, int z, int id) {
        set(world, lines, x, y, z, id, 0);
    }

    /**
     * The spider pens of option "spiders" (Random(102)): 12 walled pens (walls 3 high, some roofed), cobwebs, a pool,
     * stone blocks to climb; 2 to 5 spiders each in waves up to tick 900, a third dropped from the air (D82).
     */
    static void spiderSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(102);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 80; k < 92; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            boolean roof = k % 3 == 0;
            for (int x = ax; x <= ax + 8; x++)
                for (int z = az; z <= az + 8; z++) {
                    boolean wall = x == ax || x == ax + 8 || z == az || z == az + 8;
                    set(world, lines, x, 199, z, 1, 0);
                    set(world, lines, x, 200, z, wall || r.nextInt(6) == 0 ? 1 : 2, 0);
                    if (wall) for (int y = 201; y <= 203; y++) set(world, lines, x, y, z, 1, 0);
                    if (roof) set(world, lines, x, 218, z, 1, 0);
                }
            int stones = r.nextInt(5);
            for (int j = 0; j < stones; j++) {
                int x = ax + 1 + r.nextInt(7), z = az + 1 + r.nextInt(7);
                set(world, lines, x, 201, z, 1, 0);
                if (r.nextBoolean()) set(world, lines, x, 202, z, 1, 0);
            }
            for (int j = 0; j < 2 + r.nextInt(3); j++) {
                int x = ax + 1 + r.nextInt(7), z = az + 1 + r.nextInt(7);
                set(world, lines, x, 201, z, 30, 0);
            }
            if (r.nextInt(3) == 0) {
                int x = ax + 1 + r.nextInt(6), z = az + 1 + r.nextInt(6);
                for (int dx = 0; dx < 2; dx++)
                    for (int dz = 0; dz < 2; dz++) {
                        set(world, lines, x + dx, 201, z + dz, 0, 0);
                        set(world, lines, x + dx, 200, z + dz, 9, 0);
                    }
            }
            int n = 2 + r.nextInt(4);
            for (int j = 0; j < n; j++) {
                int t = 150 * r.nextInt(7);
                int x = ax + 2 + r.nextInt(5), z = az + 2 + r.nextInt(5);
                int y = 201 + (r.nextInt(3) == 0 ? 3 + r.nextInt(12) : 0);
                chickenSpawns.add(new int[]{t, x, y, z, 7});
                lines.add("circchicken i:" + t + " i:" + x + " i:" + y + " i:" + z + " i:7");
            }
        }
    }

    /**
     * The hazard pens of option "hazards" (Random(103)): 12 walled pens; pens k % 3 == 0 hold a 2 x 2 pool two deep under
     * a stone roof (swimmers cannot surface: they drown), k % 3 == 1 a 2 x 2 lava pool, k % 3 == 2 nothing; 3 to 5 mobs
     * each (chickens, pigs, sheep, zombies, skeletons, spiders), spawned in the pool / lava or in the pen, one below the
     * world (y -70: the void) in every second pen (D82).
     */
    static void hazardSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(103);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        int[] kinds = {0, 1, 3, 4, 5, 7};
        for (int k = 80; k < 92; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            int type = k % 3;
            for (int x = ax; x <= ax + 8; x++)
                for (int z = az; z <= az + 8; z++) {
                    boolean wall = x == ax || x == ax + 8 || z == az || z == az + 8;
                    set(world, lines, x, 199, z, 1, 0);
                    set(world, lines, x, 200, z, wall || r.nextInt(5) == 0 ? 1 : 2, 0);
                    if (wall) for (int y = 201; y <= 203; y++) set(world, lines, x, y, z, 1, 0);
                }
            int px = ax + 3 + r.nextInt(3), pz = az + 3 + r.nextInt(3);
            if (type < 2) {
                for (int dx = 0; dx < 2; dx++)
                    for (int dz = 0; dz < 2; dz++) {
                        set(world, lines, px + dx, 198, pz + dz, 1, 0);
                        set(world, lines, px + dx, 200, pz + dz, 0, 0);
                        set(world, lines, px + dx, 199, pz + dz, 0, 0);
                    }
                for (int dx = 0; dx < 2; dx++)
                    for (int dz = 0; dz < 2; dz++) {
                        if (type == 0) {
                            set(world, lines, px + dx, 199, pz + dz, 9, 0);
                            set(world, lines, px + dx, 200, pz + dz, 9, 0);
                            set(world, lines, px + dx, 201, pz + dz, 1, 0);
                        } else {
                            set(world, lines, px + dx, 200, pz + dz, 11, 0);
                        }
                    }
            }
            int n = 3 + r.nextInt(3);
            for (int j = 0; j < n; j++) {
                int t = 100 * r.nextInt(5);
                int kind = kinds[r.nextInt(kinds.length)];
                int x, y, z;
                if (type < 2 && r.nextInt(3) > 0) {
                    x = px + r.nextInt(2); z = pz + r.nextInt(2);
                    y = type == 0 ? 199 : 201;
                } else {
                    x = ax + 2 + r.nextInt(5); z = az + 2 + r.nextInt(5);
                    y = 201;
                }
                if (j == 0 && k % 2 == 0) y = -70; // the void
                chickenSpawns.add(new int[]{t, x, y, z, kind});
                lines.add("circchicken i:" + t + " i:" + x + " i:" + y + " i:" + z + " i:" + kind);
            }
        }
    }

    /**
     * The squid pens of option "squids" (Random(104)): 12 walled pens, k % 3 == 0 flooded 3 deep, k % 3 == 1 half flooded
     * (the water spreads onto the dry side), k % 3 == 2 dry; 2 to 5 squids each, in waves up to tick 900, some dropped from
     * the air into the pen (D83).
     */
    static void squidSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(104);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 80; k < 92; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            int type = k % 3;
            for (int x = ax; x <= ax + 8; x++)
                for (int z = az; z <= az + 8; z++) {
                    boolean wall = x == ax || x == ax + 8 || z == az || z == az + 8;
                    set(world, lines, x, 199, z, 1, 0);
                    if (wall) for (int y = 200; y <= 204; y++) set(world, lines, x, y, z, 1, 0);
                    else if (type == 0 || type == 1 && x <= ax + 4) for (int y = 200; y <= 202; y++) set(world, lines, x, y, z, 9, 0);
                    else set(world, lines, x, 200, z, r.nextInt(4) == 0 ? 1 : 2, 0);
                }
            int n = 2 + r.nextInt(4);
            for (int j = 0; j < n; j++) {
                int t = 150 * r.nextInt(7);
                int x = ax + 2 + r.nextInt(5), z = az + 2 + r.nextInt(5);
                int y = (type == 2 || r.nextInt(3) == 0) ? 201 + r.nextInt(6) : 200 + r.nextInt(3);
                chickenSpawns.add(new int[]{t, x, y, z, 8});
                lines.add("circchicken i:" + t + " i:" + x + " i:" + y + " i:" + z + " i:8");
            }
        }
    }

    static void chickenSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(97);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 80; k < 92; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            for (int x = ax; x <= ax + 8; x++)
                for (int z = az; z <= az + 8; z++) {
                    boolean wall = x == ax || x == ax + 8 || z == az || z == az + 8;
                    set(world, lines, x, 199, z, 1, 0);
                    set(world, lines, x, 200, z, wall || r.nextInt(5) < 2 ? 1 : 2, 0);
                    if (wall) {
                        set(world, lines, x, 201, z, 1, 0);
                        set(world, lines, x, 202, z, 1, 0);
                    }
                }
            int obstacles = r.nextInt(6);
            for (int j = 0; j < obstacles; j++) {
                int x = ax + 1 + r.nextInt(7), z = az + 1 + r.nextInt(7);
                int kind = r.nextInt(4);
                int[] ids = {1, 44, 31, 85};
                set(world, lines, x, 201, z, ids[kind], kind == 2 ? 1 : 0);
            }
            if (r.nextInt(3) == 0) {
                int x = ax + 1 + r.nextInt(6), z = az + 1 + r.nextInt(6);
                for (int dx = 0; dx < 2; dx++)
                    for (int dz = 0; dz < 2; dz++) set(world, lines, x + dx, 200, z + dz, 9, 0);
            }
            int n = 2 + r.nextInt(3);
            for (int j = 0; j < n; j++) {
                int t = 100 * r.nextInt(4);
                int x = ax + 1 + r.nextInt(7), z = az + 1 + r.nextInt(7);
                chickenSpawns.add(new int[]{t, x, 201, z});
                lines.add("circchicken i:" + t + " i:" + x + " i:201 i:" + z);
            }
        }
    }

    /**
     * The bat boxes of option "bats" (Random(96)): 16 closed stone boxes (7 x 6 x 7 inside, floor at y 200), some with
     * a water floor, some with a hole in the ceiling; 1 to 4 bats each, roosting under the ceiling or in mid-air
     * (spawned with the entities); some ceiling blocks above roosting bats removed for a while (D74).
     */
    static void batSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(96);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 64; k < 80; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            for (int x = ax; x <= ax + 8; x++)
                for (int y = 200; y <= 207; y++)
                    for (int z = az; z <= az + 8; z++)
                        if (x == ax || x == ax + 8 || y == 200 || y == 207 || z == az || z == az + 8) set(world, lines, x, y, z, 1, 0);
            if (r.nextInt(3) == 0)
                for (int x = ax + 1; x <= ax + 7; x++)
                    for (int z = az + 1; z <= az + 7; z++) set(world, lines, x, 201, z, 9, 0);
            if (r.nextInt(2) == 0) set(world, lines, ax + 1 + r.nextInt(7), 207, az + 1 + r.nextInt(7), 0, 0);
            int n = 1 + r.nextInt(4);
            for (int j = 0; j < n; j++) {
                int x = ax + 1 + r.nextInt(7), z = az + 1 + r.nextInt(7);
                boolean roost = r.nextBoolean();
                int y = roost ? 206 : 202 + r.nextInt(3);
                batSpawns.add(new int[]{x, y, z});
                lines.add("circbat i:" + x + " i:" + y + " i:" + z);
                if (roost && r.nextInt(2) == 0) {
                    int t = 20 + r.nextInt(200), t2 = t + 10 + r.nextInt(100);
                    circuitActs.add(new int[]{t, x, 207, z, 0, 0});
                    lines.add("circact i:" + t + " i:" + x + " i:207 i:" + z + " i:0 i:0");
                    circuitActs.add(new int[]{t2, x, 207, z, 1, 0});
                    lines.add("circact i:" + t2 + " i:" + x + " i:207 i:" + z + " i:1 i:0");
                }
            }
        }
    }

    static void dispenserSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(92);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        final int N = 8;
        int[] ids = {1, 4, 12, 280, 263, 17, 5};
        int[] DXS = {0, 0, 0, 0, -1, 1}, DYS = {-1, 1, 0, 0, 0, 0}, DZS = {0, 0, -1, 1, 0, 0};
        int n = 0;
        for (int k = 0; k < 40; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            circuitAreas.add(new int[]{ax, az});
            lines.add("circarea i:" + ax + " i:" + az + " i:" + N);
            for (int x = ax - 1; x <= ax + N; x++)
                for (int z = az - 1; z <= az + N; z++) set(world, lines, x, 199, z, 1, 0);
            for (int b = 0; b < 2; b++) {
                int x = ax + 3, y = 200, z = az + 2 + 4 * b;
                boolean dropper = r.nextBoolean();
                int f = 1 + r.nextInt(5);
                set(world, lines, x, y, z, dropper ? 158 : 23, 0);
                // onAdded chose a facing from the neighbours: set the random one afterwards (setBlockMetadata, flags 2)
                lines.add("circmeta i:" + x + " i:" + y + " i:" + z + " i:" + f);
                world.setBlockMetadata(x, y, z, f, 2);
                pinDispenser(world, lines, x, y, z, 5000 + n++);
                // a water source two blocks in front of some horizontal ones: snowballs splash and slow down (D70)
                if (f >= 2 && r.nextInt(3) == 0) set(world, lines, x + 2 * DXS[f], y, z + 2 * DZS[f], 9, 0);
                // a primed TNT with a long fuse three blocks in front of some horizontal dispensers: arrows bounce off
                // it, snowballs break on it (entity hits, D72); spawned with the entities
                if (!dropper && f >= 2 && r.nextInt(2) == 0) {
                    int[] t = {x + 3 * DXS[f], y, z + 3 * DZS[f], 2000};
                    dispenserTargets.add(t);
                    lines.add("circtnt i:" + t[0] + " i:" + t[1] + " i:" + t[2] + " i:" + t[3]);
                }
                if (dropper) {
                    int t = r.nextInt(3);
                    if (t > 0) set(world, lines, x + DXS[f], y + DYS[f], z + DZS[f], t == 1 ? 54 : 154, 0);
                }
                int slots = 1 + r.nextInt(5);
                for (int j = 0; j < slots; j++) {
                    int id = (!dropper && r.nextInt(6) == 0) ? 259 : ids[r.nextInt(ids.length)];
                    if (r.nextInt(3) == 0) id = 332; // snowballs: thrown by dispensers (D70), dropped by droppers
                    else if (r.nextInt(4) == 0) id = 262; // arrows (D71)
                    putItem(world, lines, 0, x, y, z, r.nextInt(9), id, id == 259 ? 1 : 1 + r.nextInt(16));
                }
                // the power: a redstone block opposite the face, on and off
                int o = f ^ 1;
                int px = x + DXS[o], py = y + DYS[o], pz = z + DZS[o];
                if (py < 200) py = 200; // never into the platform: take a side instead
                if (py == 200 && px == x && pz == z) px = x - 1;
                for (int t = 2 + r.nextInt(10); t < 400; t += 6 + r.nextInt(30)) {
                    circuitActs.add(new int[]{t, px, py, pz, 152, 0});
                    // (the dispenser areas' power)
                    lines.add("circact i:" + t + " i:" + px + " i:" + py + " i:" + pz + " i:152 i:0");
                    int t2 = t + 2 + r.nextInt(8);
                    circuitActs.add(new int[]{t2, px, py, pz, 0, 0});
                    lines.add("circact i:" + t2 + " i:" + px + " i:" + py + " i:" + pz + " i:0 i:0");
                    t = t2;
                }
            }
        }
    }

    /**
     * The bone meal areas of option "dispensers" (Random(94)): 24 dispensers facing east (pinned Random) at a plant -
     * a sapling on dirt, a mushroom on mycelium, a stem or a crop on farmland, cocoa on a jungle log, or a grass block in a
     * 5 x 5 grass field - loaded with bone meal, powered on and off. Item.random (static, unseeded) is pinned first.
     */
    static void boneMealSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        try {
            java.lang.reflect.Field f = Names.field(net.minecraft.item.Item.class, "random");
            f.setAccessible(true);
            f.set(null, new java.util.Random(93)); // protected static in the original
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
        lines.add("circitemrandom l:93");
        java.util.Random r = new java.util.Random(94);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        final int N = 8;
        for (int k = 40; k < 64; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            circuitAreas.add(new int[]{ax, az});
            lines.add("circarea i:" + ax + " i:" + az + " i:" + N);
            for (int x = ax - 1; x <= ax + N; x++)
                for (int z = az - 1; z <= az + N; z++) set(world, lines, x, 199, z, 1, 0);
            int kind = r.nextInt(6);
            int x = ax + 4, y = 200, z = az + 3;
            if (kind == 0) {
                set(world, lines, x, 199, z, 3, 0);
                set(world, lines, x, y, z, 6, r.nextInt(4));
            } else if (kind == 1) {
                set(world, lines, x, 199, z, 110, 0);
                set(world, lines, x, y, z, r.nextBoolean() ? 39 : 40, 0);
            } else if (kind == 2) {
                set(world, lines, x, 199, z, 60, 0);
                set(world, lines, x, y, z, r.nextBoolean() ? 104 : 105, r.nextInt(7));
            } else if (kind == 3) {
                set(world, lines, x, 199, z, 60, 0);
                int[] crops = {59, 141, 142};
                set(world, lines, x, y, z, crops[r.nextInt(3)], r.nextInt(7));
            } else if (kind == 4) {
                set(world, lines, x + 1, y, z, 17, 3);
                set(world, lines, x, y, z, 127, 3 | (r.nextInt(2) << 2));
            } else {
                for (int dx = -2; dx <= 2; dx++)
                    for (int dz = -2; dz <= 2; dz++) set(world, lines, x + 1 + dx, y, z + dz, 2, 0);
                x = x - 1; // the grass block in front of the dispenser is the field's west edge
                set(world, lines, x, y, z, 2, 0);
            }
            int dx0 = x - 1;
            set(world, lines, dx0, y, z, 23, 0);
            lines.add("circmeta i:" + dx0 + " i:" + y + " i:" + z + " i:5");
            world.setBlockMetadata(dx0, y, z, 5, 2);
            pinDispenser(world, lines, dx0, y, z, 6000 + k);
            int slots = 1 + r.nextInt(3);
            for (int j = 0; j < slots; j++) putItem(world, lines, 0, dx0, y, z, r.nextInt(9), 351, 2 + r.nextInt(9), 15);
            int px = dx0 - 1;
            for (int t = 2 + r.nextInt(10); t < 400; t += 6 + r.nextInt(30)) {
                circuitActs.add(new int[]{t, px, y, z, 152, 0});
                lines.add("circact i:" + t + " i:" + px + " i:" + y + " i:" + z + " i:152 i:0");
                int t2 = t + 2 + r.nextInt(8);
                circuitActs.add(new int[]{t2, px, y, z, 0, 0});
                lines.add("circact i:" + t2 + " i:" + px + " i:" + y + " i:" + z + " i:0 i:0");
                t = t2;
            }
        }
    }

    /** Item entities of the hopper areas: {tick, x, y, z, item, count}, spawned at (x + 0.5, y + 1.25, z + 0.5). */
    static final java.util.List<int[]> circuitEntities = new java.util.ArrayList<int[]>();
    /** The hoppers that get item entities dropped on them (from hopperSetups). */
    static final java.util.List<int[]> hopperTops = new java.util.ArrayList<int[]>();

    static void dropItem(net.minecraft.world.World world, int[] a) {
        item(world, a[1] + 0.5, a[2] + 1.25, a[3] + 0.5, a[4], a[5], 0);
    }

    /**
     * Option "hoppers" (with the entity ticks; set-ups recorded like "circuits"): 40 areas (Random(90)), one motif each:
     * 0 chest (y 202) -> hopper (201, facing down) -> chest (200); 1 a furnace fed from above (input) and from the side
     * (fuel), its output pulled by a hopper below (y 199, facing east) into a chest; 2 a row of four hoppers facing east
     * into a chest / dispenser / dropper / hopper, a redstone block switched beside the second; 3 a double chest above a
     * hopper facing west into another hopper facing down. Containers get random items (stone 64, snowballs 16, swords 1,
     * coal, cobblestone, logs, sand) at tick 0 and later; comparators read some of them.
     */
    static void hopperSetups(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(90);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        final int N = 8;
        int[] ids = {1, 332, 276, 263, 4, 17, 12};
        int[] maxc = {64, 16, 1, 64, 64, 64, 64};
        for (int k = 0; k < 40; k++) {
            int ax = sx - 60 + 11 * (k % 10), az = sz - 40 + 11 * (k / 10);
            circuitAreas.add(new int[]{ax, az});
            lines.add("circarea i:" + ax + " i:" + az + " i:" + N);
            for (int x = ax - 1; x <= ax + N; x++)
                for (int z = az - 1; z <= az + N; z++) set(world, lines, x, 199, z, 1, 0);
            int motif = k % 4;
            int ox = ax + 2, oz = az + 3;
            java.util.List<int[]> boxes = new java.util.ArrayList<int[]>();
            if (motif == 0) {
                set(world, lines, ox, 202, oz, 54, 0);
                set(world, lines, ox, 201, oz, 154, 0);
                set(world, lines, ox, 200, oz, 54, 0);
                set(world, lines, ox - 1, 200, oz, 149, 3);
                boxes.add(new int[]{ox, 202, oz, 27});
                boxes.add(new int[]{ox, 200, oz, 27});
            } else if (motif == 1) {
                set(world, lines, ox, 200, oz, 61, 0);
                set(world, lines, ox, 201, oz, 154, 0);
                set(world, lines, ox + 1, 200, oz, 154, 4);
                set(world, lines, ox, 199, oz, 154, 5);
                set(world, lines, ox + 1, 199, oz, 54, 0);
                set(world, lines, ox + 2, 200, oz, 54, 0);
                set(world, lines, ox + 3, 200, oz, 154, 4);
                boxes.add(new int[]{ox, 201, oz, 5});
                boxes.add(new int[]{ox + 2, 200, oz, 27});
                hopperTops.add(new int[]{ox, 201, oz});
            } else if (motif == 2) {
                for (int i = 0; i < 4; i++) set(world, lines, ox + i, 200, oz, 154, 5);
                int[] ends = {54, 23, 158, 154};
                int end = ends[r.nextInt(4)];
                set(world, lines, ox + 4, 200, oz, end, end == 154 ? 0 : 0);
                boxes.add(new int[]{ox, 200, oz, 5});
                hopperTops.add(new int[]{ox, 200, oz});
                hopperTops.add(new int[]{ox + 1, 200, oz}); // switched off at times: items rest in its bowl
                hopperTops.add(new int[]{ox + 2, 200, oz});
                for (int t = 5 + r.nextInt(20); t < 300; t += 20 + r.nextInt(60)) {
                    boolean on = ((t / 7) & 1) == 0;
                    circuitActs.add(new int[]{t, ox + 1, 200, oz + 1, on ? 152 : 0, 0});
                    lines.add("circact i:" + t + " i:" + (ox + 1) + " i:200 i:" + (oz + 1) + " i:" + (on ? 152 : 0) + " i:0");
                }
                set(world, lines, ox + 3, 200, oz - 1, 149, 0);
            } else {
                set(world, lines, ox, 201, oz, 54, 0);
                set(world, lines, ox + 1, 201, oz, 54, 0);
                set(world, lines, ox + 1, 200, oz, 154, 4);
                set(world, lines, ox, 200, oz, 154, 0);
                // a hopper switched off from the start: items dropped on it fall into its bowl and stay
                set(world, lines, ox + 4, 200, oz + 2, 154, 0);
                set(world, lines, ox + 5, 200, oz + 2, 152, 0);
                hopperTops.add(new int[]{ox + 4, 200, oz + 2});
                boxes.add(new int[]{ox, 201, oz, 27});
                boxes.add(new int[]{ox + 1, 201, oz, 27});
            }
            for (int[] b : boxes) {
                int n = 1 + r.nextInt(5);
                for (int j = 0; j < n; j++) {
                    int w = r.nextInt(ids.length);
                    int t = r.nextInt(3) == 0 ? 1 + r.nextInt(200) : 0;
                    putItem(world, lines, t, b[0], b[1], b[2], r.nextInt(b[3]), ids[w], 1 + r.nextInt(Math.min(maxc[w], r.nextBoolean() ? 3 : 64)));
                }
            }
            // the furnace of motif 1: input from above, fuel from the side hopper
            if (motif == 1) {
                putItem(world, lines, 0, ox, 201, oz, r.nextInt(5), 4, 1 + r.nextInt(8));
                putItem(world, lines, 0, ox + 1, 200, oz, r.nextInt(5), 263, 1 + r.nextInt(4));
                // non-fuel the side hopper offers the fuel slot (refused)
                putItem(world, lines, 0, ox + 1, 200, oz, r.nextInt(5), r.nextBoolean() ? 4 : 12, 1 + r.nextInt(4));
                putItem(world, lines, 0, ox + 3, 200, oz, r.nextInt(5), 17, 1 + r.nextInt(4));
            }
        }
    }

    /** The item entities of the hopper areas: dropped onto the recorded hopper tops at tick 0 and later. */
    static void hopperItems(net.minecraft.world.World world, java.util.List<String> lines) {
        java.util.Random r = new java.util.Random(91);
        int[] ids = {1, 332, 276, 263, 4, 17, 12};
        for (int[] h : hopperTops) {
            int n = 1 + r.nextInt(3);
            for (int j = 0; j < n; j++) {
                int t = j == 0 ? 0 : 1 + r.nextInt(150);
                int id = ids[r.nextInt(ids.length)];
                int count = id == 276 ? 1 : 1 + r.nextInt(id == 332 ? 16 : 40);
                int[] a = {t, h[0], h[1], h[2], id, count};
                lines.add("circentity i:" + t + " i:" + h[0] + " i:" + h[1] + " i:" + h[2] + " i:" + id + " i:" + count);
                if (t == 0) dropItem(world, a);
                else circuitEntities.add(a);
            }
        }
    }

    /** The oracle Random's entity counter (D69); -1 without the boot class path. */
    static long entityRandoms() {
        try {
            return java.util.Random.class.getField("oracleEntityRandoms").getLong(null);
        } catch (ReflectiveOperationException e) {
            return -1;
        }
    }

    static final long MATH_SEED = 4242;

    /** The oracle Random behind Math.random() (D73), or null without the boot class path. */
    static java.util.Random mathRandom() {
        try {
            java.lang.reflect.Field f = java.util.Random.class.getField("oracleMath");
            if (f.get(null) == null) Math.random(); // Math makes its Random on first use
            return (java.util.Random) f.get(null);
        } catch (ReflectiveOperationException e) {
            return null;
        }
    }

    static void resetEntityRandoms() {
        java.util.Random m = mathRandom();
        if (m != null) m.setSeed(MATH_SEED);
        try {
            java.util.Random.class.getField("oracleEntityRandoms").setLong(null, 0);
        } catch (ReflectiveOperationException e) {
            // not the oracle Random: nothing to reset
        }
    }

    /** Timed container changes of the comparator areas: {tick, x, y, z, slot, item, count}. */
    static final java.util.List<int[]> circuitItems = new java.util.ArrayList<int[]>();

    private static void putItem(net.minecraft.world.World world, java.util.List<String> lines, int t, int x, int y, int z, int slot, int id, int count) {
        putItem(world, lines, t, x, y, z, slot, id, count, 0);
    }

    private static void putItem(net.minecraft.world.World world, java.util.List<String> lines, int t, int x, int y, int z, int slot, int id, int count, int meta) {
        lines.add("circitem i:" + t + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " i:" + id + " i:" + count + (meta != 0 ? " i:" + meta : ""));
        if (t == 0) setItemNow(world, x, y, z, slot, id, count, meta);
        else circuitItems.add(new int[]{t, x, y, z, slot, id, count, meta});
    }

    static void setItemNow(net.minecraft.world.World world, int x, int y, int z, int slot, int id, int count, int meta) {
        ((net.minecraft.inventory.Inventory) world.getBlockEntity(x, y, z)).setItem(slot, new net.minecraft.item.ItemStack(id, count, meta));
    }

    /**
     * Two comparators facing east (metadata 3, plus random bit 4 = subtract mode and bit 8 = powered; one in five is the
     * powered block) beside a signal source: A reads the source at x + 1 directly, B through a stone block at x + 1; the
     * output wire at x - 1 feeds a lamp at x - 2. A's side input is a wire (z - 1) next to a redstone block switched on and
     * off. Sources: chest, trapped chest, double chest, dispenser, dropper, cauldron (level 0..3), end portal frame (eye or
     * not); containers get items at tick 0 and three timed changes, of stone (64), snowballs (16) or a sword (1).
     */
    static void comparatorArea(net.minecraft.world.World world, java.util.List<String> lines, java.util.Random r, int ax, int az) {
        int ox = ax + 2, oz = az + 1;
        // half the areas feed A's side from a comparator reading a cauldron (equal levels test the >= rule), A reading one too
        boolean cside = r.nextBoolean();
        for (int row = 0; row < 2; row++) {
            int z = row == 0 ? oz : oz + 3;
            int sx = row == 0 ? ox + 3 : ox + 4;
            int kind = r.nextInt(8);
            if (cside && row == 0) kind = 5;
            if (row == 1) set(world, lines, ox + 3, 200, z, 1, 0);
            set(world, lines, ox, 200, z, 123, 0);
            if (r.nextInt(3) == 0) set(world, lines, ox + 1, 200, z, 93, r.nextInt(16)); // a repeater behind: may face another way
            else set(world, lines, ox + 1, 200, z, 55, 0);
            int cm = 3 | (r.nextBoolean() ? 4 : 0) | (r.nextInt(4) == 0 ? 8 : 0);
            set(world, lines, ox + 2, 200, z, r.nextInt(5) == 0 ? 150 : 149, cm);
            int id, meta = 0;
            switch (kind) {
                case 0: id = 54; break;
                case 1: id = 146; break;
                case 2: id = 54; break;
                case 3: id = 23; meta = r.nextInt(6); break;
                case 4: id = 158; meta = r.nextInt(6); break;
                case 5: id = 118; meta = r.nextInt(4); break;
                case 6: id = 120; meta = r.nextInt(8); break;
                default: id = 54; break;
            }
            set(world, lines, sx, 200, z, id, meta);
            if (r.nextInt(4) == 0) set(world, lines, sx, 201, z, 1, 0); // a solid block above the source
            boolean dbl = kind == 2 || kind == 7;
            if (dbl) set(world, lines, sx, 200, z + 1, 54, 0);
            if (id == 54 || id == 146 || id == 23 || id == 158) {
                int slots = (id == 23 || id == 158) ? 9 : 27;
                int[] items = {1, 332, 276};
                int[] maxc = {64, 16, 1};
                for (int j = 0; j < 4; j++) {
                    int t = j == 0 ? 0 : 1 + r.nextInt(60);
                    int w = r.nextInt(3);
                    int cz = z;
                    if (dbl && r.nextBoolean()) cz = z + 1;
                    putItem(world, lines, t, sx, 200, cz, r.nextInt(slots), items[w], 1 + r.nextInt(maxc[w]));
                }
            }
        }
        if (cside) {
            set(world, lines, ox + 2, 200, oz - 1, 149, 2);
            set(world, lines, ox + 2, 200, oz - 2, 118, r.nextInt(4));
            for (int j = 0; j < 6; j++) {
                int t = 1 + r.nextInt(80);
                boolean sideCauldron = r.nextBoolean();
                int lvl = r.nextInt(4);
                int px = sideCauldron ? ox + 2 : ox + 3, pz = sideCauldron ? oz - 2 : oz;
                circuitActs.add(new int[]{t, px, 200, pz, 118, lvl});
                lines.add("circact i:" + t + " i:" + px + " i:200 i:" + pz + " i:118 i:" + lvl);
            }
            return;
        }
        set(world, lines, ox + 2, 200, oz - 1, 55, 0);
        for (int t = 2 + r.nextInt(8); t < 90; t += 6 + r.nextInt(20)) {
            boolean on = ((t / 3) & 1) == 0;
            circuitActs.add(new int[]{t, ox + 2, 200, oz - 2, on ? 152 : 0, 0});
            lines.add("circact i:" + t + " i:" + (ox + 2) + " i:200 i:" + (oz - 2) + " i:" + (on ? 152 : 0) + " i:0");
        }
    }

    private static void clear4(net.minecraft.world.World world, java.util.List<String> lines, int ox, int oz) {
        for (int dx = 0; dx < 4; dx++)
            for (int dz = 0; dz < 4; dz++) {
                set(world, lines, ox + dx, 201, oz + dz, 0, 0);
                set(world, lines, ox + dx, 200, oz + dz, 0, 0);
            }
    }

    private static void set(net.minecraft.world.World world, java.util.List<String> lines, int x, int y, int z, int id, int meta) {
        lines.add("circset i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
        world.setBlockWithMetadata(x, y, z, id, meta, 3);
    }

    static final java.lang.reflect.Field hopperCooldown;
    static {
        try {
            hopperCooldown = Names.field(net.minecraft.block.entity.HopperBlockEntity.class, "transferCooldown");
            hopperCooldown.setAccessible(true);
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    static int cooldownOf(Object hopper) {
        try {
            return hopperCooldown.getInt(hopper);
        } catch (IllegalAccessException e) {
            throw new RuntimeException(e);
        }
    }

    static long circuitHash(net.minecraft.world.World world) {
        long h = 0;
        for (int[] a : circuitAreas)
            for (int x = a[0] - 1; x <= a[0] + 8; x++)
                for (int z = a[1] - 1; z <= a[1] + 8; z++)
                    for (int y = 199; y <= 202; y++) {
                        h = h * 31 + world.getBlock(x, y, z);
                        h = h * 31 + world.getBlockMetadata(x, y, z);
                        int bid = world.getBlock(x, y, z);
                        if (bid == 149 || bid == 150)
                            h = h * 31 + ((net.minecraft.block.entity.ComparatorBlockEntity) world.getBlockEntity(x, y, z)).getOutputSignal();
                        if (bid == 25) {
                            net.minecraft.block.entity.NoteBlockBlockEntity nb = (net.minecraft.block.entity.NoteBlockBlockEntity) world.getBlockEntity(x, y, z);
                            h = h * 31 + (nb.powered ? 1 : 0);
                            h = h * 31 + nb.note;
                        }
                        if (bid == 54 || bid == 146 || bid == 23 || bid == 158 || bid == 154) {
                            net.minecraft.inventory.Inventory inv = (net.minecraft.inventory.Inventory) world.getBlockEntity(x, y, z);
                            if (bid == 154) h = h * 31 + cooldownOf(inv);
                            for (int sl = 0; sl < inv.getSize(); sl++) {
                                net.minecraft.item.ItemStack st = inv.getItem(sl);
                                if (st == null) h = h * 31 - 1;
                                else {
                                    h = h * 31 + st.id;
                                    h = h * 31 + st.size;
                                    h = h * 31 + st.getMetadata();
                                }
                            }
                        }
                        if (bid == 61 || bid == 62) {
                            net.minecraft.block.entity.FurnaceBlockEntity fe = (net.minecraft.block.entity.FurnaceBlockEntity) world.getBlockEntity(x, y, z);
                            h = h * 31 + fe.fuelTime;
                            h = h * 31 + fe.cookTime;
                            for (int sl = 0; sl < 3; sl++) {
                                net.minecraft.item.ItemStack st = fe.getItem(sl);
                                if (st == null) h = h * 31 - 1;
                                else {
                                    h = h * 31 + st.id;
                                    h = h * 31 + st.size;
                                    h = h * 31 + st.getMetadata();
                                }
                            }
                        }
                    }
        return h;
    }

    /** Timed block changes (power of the piston machines and rail lines): {tick, x, y, z, block} - the block set (flags 3) before that tick runs. */
    static final java.util.List<int[]> timedActions = new java.util.ArrayList<int[]>();

    static void applyTimedActions(net.minecraft.world.World world, int tick) {
        for (int[] a : timedActions) if (a[0] == tick) world.setBlockWithMetadata(a[1], a[2], a[3], a[4], 0, 3);
    }

    /**
     * Option "pistons" (with the entity ticks; the item lines as for "entities"): 40 machines (Random(86)) within 40
     * blocks of spawn. Per machine, in this order: x, z (81 each), kind nextInt(8), facing 2 + nextInt(4) (north, south,
     * west, east), the power change nextInt(4) (0 never, 1 before tick 2, 2 before tick 3, 3 before tick 12), whether the
     * power returns 9 ticks later (nextBoolean), and the kind's extras: kind 0 nextInt(2) (an item at the front cell
     * centre), 1 1 + nextInt(5) (pushed blocks), 2 and 6 nextInt(8) (the pushed block), 3 12 + nextInt(2) (stones),
     * 4 and 5 nextInt(4) (the plant / the obstruction), 7 nextInt(2) (up / down) and 1 + nextInt(4) (pushed blocks).
     * The piston P is at y = the first air above the column's top block + 2 (+ 6 facing down); the cells P - D .. P + 15 D
     * (D = the facing) are first cleared (flags 2). The power is a redstone block at P - D (kind 7: at x + 1), set last
     * (flags 3). Pushed blocks are {stone, dirt, cobblestone, planks, glass, wool, log, clay}. Kinds: 0 a piston (and
     * maybe an item); 1 a piston and pushed blocks; 2 a sticky piston and one block; 3 a piston and stones (12 or 13);
     * 4 a piston and a breakable plant {dandelion, rose, tall grass, sapling} on dirt; 5 a piston and an obstruction
     * {obsidian, bedrock, chest, furnace}; 6 a piston, a sticky piston and a block in a row; 7 a vertical piston;
     * 8 a piston, one of {sand, gravel, leaves, snow layer (metadata 3), TNT, cactus, pumpkin} (nextInt(7)) and sand behind it.
     */
    static void pistonSetups(net.minecraft.world.World world) {
        java.util.Random r = new java.util.Random(86);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        int[] DXS = {0, 0, 0, 0, -1, 1}, DYS = {-1, 1, 0, 0, 0, 0}, DZS = {0, 0, -1, 1, 0, 0};
        int[] pushed = {1, 3, 4, 5, 20, 35, 17, 82};
        int[] plants = {37, 38, 31, 6};
        int[] blockers = {49, 7, 54, 61};
        int[] heavy = {12, 13, 18, 78, 46, 81, 86};
        for (int k = 0; k < 40; k++) {
            int x = sx - 40 + r.nextInt(81), z = sz - 40 + r.nextInt(81);
            int kind = r.nextInt(9);
            int f = 2 + r.nextInt(4);
            int unpower = r.nextInt(4);
            boolean repower = r.nextBoolean();
            int extra = 0, extra2 = 0;
            if (kind == 0) extra = r.nextInt(2);
            else if (kind == 1) extra = 1 + r.nextInt(5);
            else if (kind == 2 || kind == 6) extra = r.nextInt(8);
            else if (kind == 3) extra = 12 + r.nextInt(2);
            else if (kind == 4 || kind == 5) extra = r.nextInt(4);
            else if (kind == 8) extra = r.nextInt(7);
            else {
                extra = r.nextInt(2);
                extra2 = 1 + r.nextInt(4);
            }
            int y = top(world, x, z) + 2;
            if (y < 4 || y > 200) continue;
            if (kind == 7) {
                f = extra == 0 ? 1 : 0;
                if (f == 0) y += 6;
            }
            int d = f;
            for (int i = -1; i <= 15; i++) {
                int cx = x + DXS[d] * i, cy = y + DYS[d] * i, cz = z + DZS[d] * i;
                if (cy >= 1 && cy < 255 && world.getBlock(cx, cy, cz) != 0) world.setBlockWithMetadata(cx, cy, cz, 0, 0, 2);
            }
            int px = x - DXS[d], py = y - DYS[d], pz = z - DZS[d];
            if (kind == 7) {
                px = x + 1;
                py = y;
                pz = z;
                if (world.getBlock(px, py, pz) != 0) world.setBlockWithMetadata(px, py, pz, 0, 0, 2);
            }
            int fx = x + DXS[d], fy = y + DYS[d], fz = z + DZS[d];
            if (kind == 2) {
                world.setBlockWithMetadata(x, y, z, 29, f, 3);
                world.setBlockWithMetadata(fx, fy, fz, pushed[extra], 0, 3);
            } else if (kind == 6) {
                world.setBlockWithMetadata(x, y, z, 33, f, 3);
                world.setBlockWithMetadata(fx, fy, fz, 29, f, 3);
                world.setBlockWithMetadata(fx + DXS[d], fy + DYS[d], fz + DZS[d], pushed[extra], 0, 3);
            } else {
                world.setBlockWithMetadata(x, y, z, 33, f, 3);
                if (kind == 0) {
                    if (extra == 1) item(world, fx + 0.5, fy + 0.5, fz + 0.5, 4, 1 + (k % 3), 0);
                } else if (kind == 1 || kind == 3 || kind == 7) {
                    int n = kind == 7 ? extra2 : extra;
                    for (int i = 1; i <= n; i++)
                        world.setBlockWithMetadata(x + DXS[d] * i, y + DYS[d] * i, z + DZS[d] * i, kind == 3 ? 1 : pushed[(extra * 3 + i + k) & 7], 0, 3);
                } else if (kind == 4) {
                    world.setBlockWithMetadata(fx, fy - 1, fz, 3, 0, 3);
                    world.setBlockWithMetadata(fx, fy, fz, plants[extra], plants[extra] == 31 ? 1 : 0, 3);
                } else if (kind == 5) {
                    world.setBlockWithMetadata(fx, fy, fz, blockers[extra], 0, 3);
                } else if (kind == 8) {
                    world.setBlockWithMetadata(fx, fy, fz, heavy[extra], heavy[extra] == 78 ? 3 : 0, 3);
                    world.setBlockWithMetadata(fx + DXS[d], fy + DYS[d], fz + DZS[d], 12, 0, 3);
                }
            }
            world.setBlockWithMetadata(px, py, pz, 152, 0, 3);
            // sticky machines of even index lose their power before tick 2 (the extension is still moving); every 7th
            // (index 3) before tick 1 (the queued extension is cancelled); every 5th that regains power does so in the
            // same tick (the retraction and the extension are both queued)
            if ((kind == 2 || kind == 6) && k % 2 == 0) unpower = 1;
            if (k % 7 == 3) unpower = 4;
            if (unpower != 0) {
                int t = unpower == 1 ? 2 : unpower == 2 ? 3 : unpower == 4 ? 1 : 12;
                timedActions.add(new int[]{t, px, py, pz, 0});
                if (repower) timedActions.add(new int[]{k % 5 == 0 ? t : t + 9, px, py, pz, 152});
            }
        }
    }

    /**
     * Option "pistons", after every tick (and its entity lines):
     *   pistonstate i:<tick> i:<moving block entities in World.blockEntities> l:<hash of each, in list order: position, moved
     *               block and metadata, facing, extending, progress, lastProgress, removed>
     */
    static String pistonState(net.minecraft.server.world.ServerWorld world, int tick) {
        try {
            java.lang.reflect.Field list = Names.field(net.minecraft.world.World.class, "blockEntities");
            list.setAccessible(true);
            java.lang.reflect.Field progress = Names.field(net.minecraft.block.entity.MovingBlockEntity.class, "progress");
            progress.setAccessible(true);
            java.lang.reflect.Field last = Names.field(net.minecraft.block.entity.MovingBlockEntity.class, "lastProgress");
            last.setAccessible(true);
            long h = 0;
            int n = 0;
            for (Object o : (java.util.List<?>) list.get(world)) {
                if (!(o instanceof net.minecraft.block.entity.MovingBlockEntity)) continue;
                net.minecraft.block.entity.MovingBlockEntity m = (net.minecraft.block.entity.MovingBlockEntity) o;
                n++;
                h = h * 31 + m.x;
                h = h * 31 + m.y;
                h = h * 31 + m.z;
                h = h * 31 + m.getMovedBlock();
                h = h * 31 + m.getBlockMetadata();
                h = h * 31 + m.getFacing();
                h = h * 31 + (m.isExtending() ? 1 : 0);
                h = h * 31 + Float.floatToRawIntBits(progress.getFloat(m));
                h = h * 31 + Float.floatToRawIntBits(last.getFloat(m));
                h = h * 31 + (m.isRemoved() ? 1 : 0);
            }
            return "pistonstate i:" + tick + " i:" + n + " l:" + h;
        } catch (ReflectiveOperationException ex) {
            throw new RuntimeException(ex);
        }
    }

    /** Five sand blocks at y 200 placed after tick 1190 (Random(80)): still falling when entities stop ticking. */
    static void lateSand(net.minecraft.world.World world) {
        java.util.Random r = new java.util.Random(80);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 0; k < 5; k++) world.setBlockWithMetadata(sx - 20 + r.nextInt(41), 200, sz - 20 + r.nextInt(41), 12, 0, 3);
    }

    /**
     * Item targets for the "entities" option, after fallSetups (Random(81), 140 set-ups within 40 blocks of spawn; y =
     * the first air above the column's top block; sets are setBlockWithMetadata flags 3; items are added with
     * World.addEntity at the block centre + (0.5, 0.5 + lift, 0.5)), kind = nextInt(8): 0 an item on the ground; 1 flowing
     * water at y and an item in it; 2 flowing lava and an item in it; 3 fire and an item on it; 4 ice under an item
     * lifted by 1; 5 stone at y and an item inside it; 6 two items of the same stack side by side (+0.3 in x); 7 a
     * cactus and an item lifted by 1.2 above it; 8 two stacks of 40 side by side (too many to merge); 9 white and orange
     * wool side by side (metadata differs: no merge) plus a second white one; 10 three stacks in a row (+0.3, +0.6).
     * Items are cobblestone (4), count 1 + nextInt(3), unless stated.
     */
    static void itemSetups(net.minecraft.world.World world) {
        java.util.Random r = new java.util.Random(81);
        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        for (int k = 0; k < 140; k++) {
            int x = sx - 40 + r.nextInt(81), z = sz - 40 + r.nextInt(81);
            int kind = r.nextInt(11);
            int count = 1 + r.nextInt(3);
            int y = top(world, x, z);
            if (y < 2 || y > 240) continue;
            double lift = 0.0;
            if (kind == 1) world.setBlockWithMetadata(x, y, z, 8, 0, 3);
            else if (kind == 2) world.setBlockWithMetadata(x, y, z, 10, 0, 3);
            else if (kind == 3) world.setBlockWithMetadata(x, y, z, 51, 0, 3);
            else if (kind == 4) {
                world.setBlockWithMetadata(x, y - 1, z, 79, 0, 3);
                lift = 1.0;
            } else if (kind == 5) world.setBlockWithMetadata(x, y, z, 1, 0, 3);
            else if (kind == 7) {
                world.setBlockWithMetadata(x, y, z, 81, 0, 3);
                lift = 1.2;
            }
            if (kind == 8) {
                item(world, x + 0.5, y + 0.5, z + 0.5, 4, 40, 0);
                item(world, x + 0.8, y + 0.5, z + 0.5, 4, 40, 0);
            } else if (kind == 9) {
                item(world, x + 0.5, y + 0.5, z + 0.5, 35, count, 0);
                item(world, x + 0.8, y + 0.5, z + 0.5, 35, count, 1);
                item(world, x + 0.5, y + 0.5, z + 0.8, 35, 1, 0);
            } else {
                item(world, x + 0.5, y + 0.5 + lift, z + 0.5, 4, count, 0);
                if (kind == 6 || kind == 10) item(world, x + 0.8, y + 0.5, z + 0.5, 4, count, 0);
                if (kind == 10) item(world, x + 1.1, y + 0.5, z + 0.5, 4, 1, 0);
            }
        }
    }

    static void item(net.minecraft.world.World world, double x, double y, double z, int id, int count, int damage) {
        world.addEntity(new net.minecraft.entity.ItemEntity(world, x, y, z, new net.minecraft.item.ItemStack(id, count, damage)));
    }

    static int MathHelper_floor(double v) {
        int i = (int) v;
        return v < i ? i - 1 : i;
    }

    /** The first air above the column's top block. */
    static int top(net.minecraft.world.World world, int x, int z) {
        int y = 255;
        while (y > 0 && world.getBlock(x, y - 1, z) == 0) y--;
        return y;
    }

    /**
     * The world right after generation (before any tick): World.random's internal state, then the animals that
     * NaturalSpawner.populateChunk added, in World.entities order (spawn order):
     *   worldrandom l:<seed>
     *   worldentity <Entities.getKey> d:<x> d:<y> d:<z> f:<yaw> i:<sheep colour, else -1>
     * (Their UUIDs, attribute modifiers and horse variants come from unseeded Randoms and are not recorded.)
     * Only with structures on: without them nothing reseeds World.random (it starts as new Random()), so the species,
     * colours and its state differ from run to run in vanilla.
     */
    static void generationState(net.minecraft.server.world.ServerWorld world, java.util.List<String> lines) throws Exception {
        if (!world.getData().allowStructures()) return;
        java.lang.reflect.Field rf = Names.field(net.minecraft.world.World.class, "random");
        rf.setAccessible(true);
        java.lang.reflect.Field seedField = java.util.Random.class.getDeclaredField("seed");
        seedField.setAccessible(true);
        long state = ((java.util.concurrent.atomic.AtomicLong) seedField.get(rf.get(world))).get();
        lines.add("worldrandom l:" + state);
        for (Object o : world.entities) {
            if (!(o instanceof net.minecraft.entity.living.mob.passive.VillagerEntity)) continue;
            net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
            lines.add("worldvillager d:" + Long.toHexString(Double.doubleToRawLongBits(e.x))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.z))
                    + " f:" + Integer.toHexString(Float.floatToRawIntBits(e.yaw)) + " i:" + ((net.minecraft.entity.living.mob.passive.VillagerEntity) o).getProfession());
        }
        for (Object o : world.entities) {
            if (!(o instanceof net.minecraft.entity.living.mob.passive.animal.AnimalEntity)) continue;
            net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
            int extra = o instanceof net.minecraft.entity.living.mob.passive.animal.SheepEntity
                    ? ((net.minecraft.entity.living.mob.passive.animal.SheepEntity) o).getColor() : -1;
            lines.add("worldentity " + net.minecraft.entity.Entities.getKey(e) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.x))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.z))
                    + " f:" + Integer.toHexString(Float.floatToRawIntBits(e.yaw)) + " i:" + extra);
        }
    }

    /**
     * Option "entities" (MinecraftServer.tickWorlds: tick() then tickEntities()), after every tick:
     *   entstate i:<tick> i:<falling blocks> l:<hash of each: x, y, z, velocityY bits, fallingTicks, onGround>
     *   entitem i:<tick> i:<item> i:<damage> i:<count>   each item entity added this tick, in order (ItemPinner)
     *   itemstate i:<tick> i:<items> l:<hash of each: position, velocity, age, pickUpDelay, health, id, size, onGround,
     *             onFireTimer, its Random's state>
     */
    static java.util.List<String> entityState(net.minecraft.server.world.ServerWorld world, int tick) {
        java.util.List<String> out = new java.util.ArrayList<String>();
        long h = 0;
        int n = 0;
        for (Object o : world.entities) {
            if (o instanceof net.minecraft.entity.FallingBlockEntity && !((net.minecraft.entity.Entity) o).removed) {
                net.minecraft.entity.FallingBlockEntity f = (net.minecraft.entity.FallingBlockEntity) o;
                n++;
                h = h * 31 + Double.doubleToRawLongBits(f.x);
                h = h * 31 + Double.doubleToRawLongBits(f.y);
                h = h * 31 + Double.doubleToRawLongBits(f.z);
                h = h * 31 + Double.doubleToRawLongBits(f.velocityY);
                h = h * 31 + f.fallingTicks;
                h = h * 31 + (f.onGround ? 1 : 0);
            }
        }
        out.add("entstate i:" + tick + " i:" + n + " l:" + h);
        for (String s : ItemPinner.spawned) out.add("entitem i:" + tick + " " + s);
        ItemPinner.spawned.clear();
        long ih = 0;
        int in = 0;
        try {
            java.lang.reflect.Field health = Names.field(net.minecraft.entity.ItemEntity.class, "health");
            health.setAccessible(true);
            java.lang.reflect.Field rf = Names.field(net.minecraft.entity.Entity.class, "random");
            rf.setAccessible(true);
            java.lang.reflect.Field fire = Names.field(net.minecraft.entity.Entity.class, "onFireTimer");
            fire.setAccessible(true);
            java.lang.reflect.Field seed = java.util.Random.class.getDeclaredField("seed");
            seed.setAccessible(true);
            for (Object o : world.entities) {
                if (o instanceof net.minecraft.entity.ItemEntity && !((net.minecraft.entity.Entity) o).removed) {
                    net.minecraft.entity.ItemEntity e = (net.minecraft.entity.ItemEntity) o;
                    net.minecraft.item.ItemStack s = e.getItem();
                    in++;
                    for (double v : new double[]{e.x, e.y, e.z, e.velocityX, e.velocityY, e.velocityZ})
                        ih = ih * 31 + Double.doubleToRawLongBits(v);
                    ih = ih * 31 + e.age;
                    ih = ih * 31 + e.pickUpDelay;
                    ih = ih * 31 + health.getInt(e);
                    ih = ih * 31 + s.id;
                    ih = ih * 31 + s.size;
                    ih = ih * 31 + (e.onGround ? 1 : 0);
                    ih = ih * 31 + fire.getInt(e);
                    ih = ih * 31 + ((java.util.concurrent.atomic.AtomicLong) seed.get(rf.get(e))).get();
                }
            }
        } catch (ReflectiveOperationException ex) {
            throw new RuntimeException(ex);
        }
        out.add("itemstate i:" + tick + " i:" + in + " l:" + ih);
        // thrown entities (snowballs): position, velocity, yaw, pitch and their own Random (D70)
        long sh = 0;
        int sn = 0;
        try {
            java.lang.reflect.Field rf2 = Names.field(net.minecraft.entity.Entity.class, "random");
            rf2.setAccessible(true);
            java.lang.reflect.Field seed2 = java.util.Random.class.getDeclaredField("seed");
            seed2.setAccessible(true);
            for (Object o : world.entities) {
                if ((o instanceof net.minecraft.entity.projectile.ThrownEntity || o instanceof net.minecraft.entity.projectile.ArrowEntity)
                        && !((net.minecraft.entity.Entity) o).removed) {
                    net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
                    sn++;
                    for (double v : new double[]{e.x, e.y, e.z, e.velocityX, e.velocityY, e.velocityZ})
                        sh = sh * 31 + Double.doubleToRawLongBits(v);
                    sh = sh * 31 + Float.floatToRawIntBits(e.yaw);
                    sh = sh * 31 + Float.floatToRawIntBits(e.pitch);
                    sh = sh * 31 + ((java.util.concurrent.atomic.AtomicLong) seed2.get(rf2.get(e))).get();
                }
            }
        } catch (ReflectiveOperationException ex) {
            throw new RuntimeException(ex);
        }
        out.add("thrownstate i:" + tick + " i:" + sn + " l:" + sh);
        // living entities (bats): position, velocity, yaw, pitch, head and body yaw, health, their Random, ground, roosting (D74)
        long mh = 0;
        int mn = 0;
        try {
            java.lang.reflect.Field rf3 = Names.field(net.minecraft.entity.Entity.class, "random");
            rf3.setAccessible(true);
            java.lang.reflect.Field seed3 = java.util.Random.class.getDeclaredField("seed");
            seed3.setAccessible(true);
            for (Object o : world.entities) {
                if (o instanceof net.minecraft.entity.living.LivingEntity && !((net.minecraft.entity.Entity) o).removed) {
                    net.minecraft.entity.living.LivingEntity e = (net.minecraft.entity.living.LivingEntity) o;
                    mn++;
                    for (double v : new double[]{e.x, e.y, e.z, e.velocityX, e.velocityY, e.velocityZ})
                        mh = mh * 31 + Double.doubleToRawLongBits(v);
                    for (float v : new float[]{e.yaw, e.pitch, e.headYaw, e.bodyYaw, e.getHealth()})
                        mh = mh * 31 + Float.floatToRawIntBits(v);
                    mh = mh * 31 + ((java.util.concurrent.atomic.AtomicLong) seed3.get(rf3.get(e))).get();
                    mh = mh * 31 + (e.onGround ? 1 : 0);
                    // each mob's fields (to locate a divergence)
                    out.add("mobone i:" + tick + " i:" + (mn - 1) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.x))
                            + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.z))
                            + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.velocityX)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.velocityY))
                            + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.velocityZ)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(e.yaw))
                            + " f:" + Integer.toHexString(Float.floatToRawIntBits(e.pitch)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(e.headYaw))
                            + " f:" + Integer.toHexString(Float.floatToRawIntBits(e.bodyYaw)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(e.getHealth()))
                            + " l:" + ((java.util.concurrent.atomic.AtomicLong) seed3.get(rf3.get(e))).get() + " z:" + (e.onGround ? 1 : 0));
                    if (e instanceof net.minecraft.entity.living.mob.ambient.BatEntity)
                        mh = mh * 31 + (((net.minecraft.entity.living.mob.ambient.BatEntity) e).isRoosting() ? 1 : 0);
                }
            }
        } catch (ReflectiveOperationException ex) {
            throw new RuntimeException(ex);
        }
        out.add("mobstate i:" + tick + " i:" + mn + " l:" + mh);
        // the rest of the living entities' tick state (animation, timers, fall / fire, controls), one hash per mob (D85)
        long m2 = 0;
        int m2n = 0;
        try {
            for (Object o : world.entities) {
                if (o instanceof net.minecraft.entity.living.LivingEntity && !((net.minecraft.entity.Entity) o).removed) {
                    long one = 0;
                    for (String[] grp : new String[][]{MOB2_ENTITY, MOB2_LIVING}) {
                        for (String nm : grp) {
                            Class<?> c = grp == MOB2_ENTITY ? net.minecraft.entity.Entity.class : net.minecraft.entity.living.LivingEntity.class;
                            java.lang.reflect.Field f = Names.field(c, nm);
                            Object v = f.get(o);
                            long x = v instanceof Float ? Float.floatToRawIntBits((Float) v)
                                    : v instanceof Double ? Double.doubleToRawLongBits((Double) v)
                                    : v instanceof Boolean ? ((Boolean) v ? 1 : 0)
                                    : ((Number) v).longValue();
                            one = one * 31 + x;
                        }
                    }
                    one = one * 31 + ((net.minecraft.entity.living.LivingEntity) o).getBreath();
                    out.add("mobtwo i:" + tick + " i:" + m2n + " l:" + one);
                    m2 = m2 * 31 + one;
                    m2n++;
                }
            }
        } catch (ReflectiveOperationException ex) {
            throw new RuntimeException(ex);
        }
        out.add("mobstate2 i:" + tick + " i:" + m2n + " l:" + m2);
        long th = 0;
        int tn = 0;
        for (Object o : world.entities) {
            if (o instanceof net.minecraft.entity.PrimedTntEntity && !((net.minecraft.entity.Entity) o).removed) {
                net.minecraft.entity.PrimedTntEntity e = (net.minecraft.entity.PrimedTntEntity) o;
                tn++;
                for (double v : new double[]{e.x, e.y, e.z, e.velocityX, e.velocityY, e.velocityZ})
                    th = th * 31 + Double.doubleToRawLongBits(v);
                th = th * 31 + e.fuseTimer;
                th = th * 31 + (e.onGround ? 1 : 0);
            }
        }
        out.add("tntstate i:" + tick + " i:" + tn + " l:" + th);
        return out;
    }

    /**
     * Pins what vanilla leaves to unseeded randomness when an item entity is added (World.addEntity ->
     * notifyEntityAdded, before its first tick): the k-th item (from 0) gets yaw and x / z velocity from
     * new Random(9000 + k) - yaw = nextFloat() * 360, velocity = (float) (nextDouble() * 0.2F - 0.1F), x then z, as
     * the constructor's Math.random would - and its own Random (Entity.random) is seeded with k. The spawn is listed:
     *   entitem i:<tick> i:<item> i:<damage> i:<count>
     * The port does the same at spawn.
     */
    static final class ItemPinner implements net.minecraft.world.WorldEventListener {
        static final java.util.List<String> spawned = new java.util.ArrayList<String>();
        static int serial;

        static int tntSerial;

        @Override
        public void notifyEntityAdded(net.minecraft.entity.Entity e) {
            if (e instanceof net.minecraft.entity.PrimedTntEntity) {
                // the constructor's Math.random angle: from new Random(7000 + k), sin / cos as StrictMath
                java.util.Random r = new java.util.Random(7000 + tntSerial++);
                float a = (float) (r.nextFloat() * (float) Math.PI * 2.0);
                e.velocityX = -((float) StrictMath.sin(a)) * 0.02F;
                e.velocityZ = -((float) StrictMath.cos(a)) * 0.02F;
                return;
            }
            if (!(e instanceof net.minecraft.entity.ItemEntity)) return;
            int k = serial++;
            java.util.Random r = new java.util.Random(9000 + k);
            e.yaw = r.nextFloat() * 360.0F;
            double vx = (float) (r.nextDouble() * 0.2F - 0.1F);
            double vz = (float) (r.nextDouble() * 0.2F - 0.1F);
            // only the constructor's Math.random velocity is replaced: something that set the velocity before adding (a
            // dispenser) left velocity y other than exactly 0.2F
            if (e.velocityY == (double) 0.2F) {
                e.velocityX = vx;
                e.velocityZ = vz;
            }
            try {
                java.lang.reflect.Field rf = Names.field(net.minecraft.entity.Entity.class, "random");
                rf.setAccessible(true);
                ((java.util.Random) rf.get(e)).setSeed(k);
            } catch (ReflectiveOperationException ex) {
                throw new RuntimeException(ex);
            }
            net.minecraft.item.ItemStack s = ((net.minecraft.entity.ItemEntity) e).getItem();
            spawned.add("i:" + s.id + " i:" + s.getDamage() + " i:" + s.size);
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

    /** World.randomTickLCG and the cave-sound cooldown for the player suites. */
    static final int TICK_LCG = 0x5DEECE6;
    static final int TICK_SOUND_COOLDOWN = 300;

    private static byte[] bytes(NbtCompound c) throws IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        NbtIo.write(c, new DataOutputStream(b));
        return b.toByteArray();
    }

    static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder(2 + b.length * 2).append("x:");
        for (byte v : b) sb.append(Character.forDigit(v >> 4 & 15, 16)).append(Character.forDigit(v & 15, 16));
        return sb.toString();
    }
}
