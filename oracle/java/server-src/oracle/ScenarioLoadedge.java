package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "loadedge" (T3, suites worldviewdist3 / 5 / 6 / 8 with {@code view-distance} N): the edge of the loaded area. In 1.6.4 every
 * read of a block (a map painting, a pathfinder's {@code ChunkCache}, fluid flow, fire, an explosion) goes through
 * {@code ServerChunkCache.getChunk}, which loads or generates a chunk that is not there ({@code forceLoad}); the ticked ring
 * ({@code setActivePlayerChunksAndCheckLight}, 7 chunks) and the viewed ring ({@code view-distance}) are only what is kept.
 * The operator (console {@code op probe}) walks / {@code /tp}s between sites far from the spawn and from each other. No second player.
 * (a) Maps of scale 0 to 4 held on a platform at chunk offsets (0,0), (15,0), (0,15), (15,15); (b) eight mobs 40 to 112 blocks east of
 * the player on natural ground, the player walking east towards them, then {@code /tp}ing away (they unload with their chunks);
 * (c) a flat plot in the chunk 7 east of the player (the ticked ring's edge) with saplings, fire, lava, water, sand, TNT, leaves, a
 * piston and a hopper at its eastern border row; (e) rain and two lightning bolts at the plot.
 *
 * <p>Records on top of the stage scenarios': {@code lchunks i:tick i:n (i:cx i:cz){n}} (the overworld's loaded chunks in the order of
 * {@code ServerChunkCache.chunks}, at the start of iteration {@code tick}, when it differs from the last record), {@code lmap i:tick
 * i:id i:scale i:cx i:cz} (a map made as {@code EmptyMapItem} does, with a scale; the stack is {@code give}n), {@code lmob i:tick i:kind
 * d:x d:y d:z f:yaw} (a mob added, not initialized), {@code lload i:tick i:cx i:cz} (a chunk the probe reads, which loads it).
 */
final class ScenarioLoadedge extends CmdBase {
    boolean secondPlayer() {
        return false;
    }

    java.lang.reflect.Field chunksField;
    String lastChunks = "";
    int ox, oz;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    /** Loaded chunks in list order, as a record, when it changed. */
    void chunkList(Ctx c) throws Exception {
        if (chunksField == null) {
            chunksField = Names.field(net.minecraft.server.world.chunk.ServerChunkCache.class, "chunks");
            chunksField.setAccessible(true);
        }
        java.util.List<?> l = (java.util.List<?>) chunksField.get(c.world.chunkCache);
        StringBuilder sb = new StringBuilder();
        for (Object o : l) {
            net.minecraft.world.chunk.WorldChunk ch = (net.minecraft.world.chunk.WorldChunk) o;
            sb.append(" i:").append(ch.chunkX).append(" i:").append(ch.chunkZ);
        }
        String now = l.size() + sb.toString();
        if (!now.equals(lastChunks)) {
            lastChunks = now;
            c.lines.add("lchunks i:" + c.i + " i:" + now);
        }
    }

    void putAt(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:2");
    }

    void put3(Ctx c, int x, int y, int z, int id) {
        c.world.setBlockWithMetadata(x, y, z, id, 0, 3);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:0 i:3");
    }

    /** A stone platform 5 x 5 at y 149 under (x, z), the air above it cleared 3 high. */
    void platform(Ctx c, int x, int z) {
        for (int dx = -2; dx <= 2; dx++) {
            for (int dz = -2; dz <= 2; dz++) {
                putAt(c, x + dx, 149, z + dz, 1, 0);
                for (int dy = 150; dy <= 152; dy++) putAt(c, x + dx, dy, z + dz, 0, 0);
            }
        }
    }

    /** {@code /tp probe} to block (x, z) standing on the platform made one tick before. */
    void tp(Ctx c, int tick, int x, int z) throws Exception {
        if (c.i == tick - 1) platform(c, x, z);
        chat(c, tick, "/tp probe " + x + ".5 150 " + z + ".5");
    }

    /** A filled map of a scale around the player, in a slot (made as the empty map does: the data of the current dimension). */
    void makeMap(Ctx c, int slot, int scale) {
        int id = c.world.getSavedDataCount("map");
        String name = "map_" + id;
        net.minecraft.world.map.SavedMapData d = new net.minecraft.world.map.SavedMapData(name);
        d.scale = (byte) scale;
        int size = 128 * (1 << scale);
        d.centerX = (int) (Math.round(c.p.x / size) * size);
        d.centerZ = (int) (Math.round(c.p.z / size) * size);
        d.dimension = (byte) c.world.dimension.id;
        d.markDirty();
        c.world.setSavedData(name, d);
        c.lines.add("lmap i:" + c.i + " i:" + id + " i:" + scale + " i:" + d.centerX + " i:" + d.centerZ);
        give(c, slot, 358, 1, id);
    }

    /** Chunk (x, z) (block coordinates) loaded as {@code getChunk} does, recorded as {@code lload i:tick i:cx i:cz}. */
    void touch(Ctx c, int x, int z) {
        c.world.getChunk(x, z);
        c.lines.add("lload i:" + c.i + " i:" + (x >> 4) + " i:" + (z >> 4));
    }

    /** A mob added where the ground is (not initialized): {@code lmob i:tick i:kind d:x d:y d:z f:yaw}. */
    void mobOn(Ctx c, int kind, int x, int z) {
        touch(c, x, z);
        int y = c.world.getSurfaceHeight(x, z);
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x + 0.5, y, z + 0.5, 90.0F, 0.0F);
        boolean added = c.world.addEntity(m);
        c.lines.add("lmob i:" + c.i + " i:" + kind + " d:" + D157.d(x + 0.5) + " d:" + D157.d((double) y) + " d:" + D157.d(z + 0.5) + " f:" + D157.f(90.0F));
        if (!added) throw new IllegalStateException("mob not added at " + x + "," + z);
    }

    void bolt(Ctx c, double x, double y, double z) {
        c.world.addGlobalEntity(new net.minecraft.entity.global.LightningBoltEntity(c.world, x, y, z));
        c.lines.add("wbolt i:" + c.i + " d:" + D157.d(x) + " d:" + D157.d(y) + " d:" + D157.d(z));
    }

    /** The walk east, 0.4 a tick, facing east (yaw -90): the packet takes the place of standStill's. */
    boolean walkEast(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x + 0.4, c.p.y, c.p.y + 1.62, c.p.z, -90.0F, c.p.pitch, true));
        return true;
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        boolean walk = (i >= 285 && i <= 345) || (i >= 360 && i <= 440);
        if (walk) {
            if (i % 5 == 0 && i <= 345) PotionUtil.setHealth(c, 20.0F);
            walkEast(c);
        } else {
            standStill(c);
        }
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 3003);
            c.lines.add("viewdist i:" + c.server.getPlayerManager().getChunkViewDistance());
        }
        chunkList(c);
        D167.hashes(c, hashed);
        if (i == 2) {
            ox = ((MathHelper.floor(c.p.x) + 2000) >> 4) << 4;
            oz = ((MathHelper.floor(c.p.z) + 2000) >> 4) << 4;
        }
        console(c, 3, "op probe");
        mapsOverworld(c);
        mobsEdge(c);
        plotEdge(c);
    }

    // ---- (a) maps of every scale held at chunk offsets 0 / 15 of both axes
    void mapsOverworld(Ctx c) throws Exception {
        int i = c.i;
        int[][] spots = {{0, 0}, {15, 0}, {0, 15}, {15, 15}};
        for (int s = 0; s < 4; s++) {
            // spot 0: all five scales, 19 ticks each (a full cycle of the 16 column phases); the others scale 0 and 4
            int t0 = s == 0 ? 6 : 106 + (s - 1) * 60;
            int x = ox + 400 * s + spots[s][0], z = oz + spots[s][1];
            tp(c, t0, x, z);
            int n = s == 0 ? 5 : 2;
            if (i == t0 + 3) {
                for (int k = 0; k < n; k++) makeMap(c, k, s == 0 ? k : k * 4);
            }
            for (int k = 0; k < n; k++) {
                if (i == t0 + 5 + 19 * k) selectSlot(c, k);
            }
        }
    }

    // ---- (b) mobs 40 to 112 blocks east of the player, which then walks towards them; (d) the mobs unload with their chunks
    void mobsEdge(Ctx c) throws Exception {
        int i = c.i;
        int mx = ox + 1200, mz = oz + 800;
        if (i == 277) {
            touch(c, mx, mz);
            int h = c.world.getSurfaceHeight(mx, mz);
            chat(c, i, "/tp probe " + mx + ".5 " + h + " " + mz + ".5");
        }
        if (i == 281) {
            mobOn(c, 54, mx + 60, mz);
            mobOn(c, 51, mx + 70, mz + 12);
            mobOn(c, 52, mx + 80, mz - 12);
            mobOn(c, 50, mx + 90, mz + 6);
            mobOn(c, 120, mx + 75, mz + 24);
            mobOn(c, 95, mx + 85, mz - 24);
            mobOn(c, 92, mx + 100, mz);
            mobOn(c, 93, mx + 40, mz - 10);
        }
    }

    // ---- (c) a flat plot in the chunk 7 east of the player (the ring's edge): saplings, fire, lava, water, sand, TNT, leaves, a piston,
    // a hopper; the player walks east along a strip; (e) rain and a lightning bolt at the plot's border
    void plotEdge(Ctx c) throws Exception {
        int i = c.i;
        int cx = ox + 1600, cz = oz + 1600;
        int plotX = ((cx >> 4) + 7) << 4;
        int plotZ = (cz >> 4) << 4;
        if (i == 349) {
            // the strip the player walks on: 3 wide, 53 long, y 149 stone, air above
            for (int x = cx - 2; x <= cx + 50; x++) {
                for (int z = cz - 1; z <= cz + 1; z++) {
                    putAt(c, x, 149, z, 1, 0);
                    for (int y = 150; y <= 153; y++) putAt(c, x, y, z, 0, 0);
                }
            }
            chat(c, i, "/tp probe " + cx + ".5 150 " + cz + ".5");
        }
        if (i == 353) {
            for (int dx = 0; dx < 16; dx++) {
                for (int dz = 0; dz < 16; dz++) {
                    int x = plotX + dx, z = plotZ + dz;
                    putAt(c, x, 149, z, 1, 0);
                    putAt(c, x, 150, z, 3, 0);
                    for (int y = 151; y <= 154; y++) putAt(c, x, y, z, 0, 0);
                }
            }
        }
        if (i == 354) {
            for (int dx = 0; dx < 16; dx++) {
                for (int dz = 0; dz < 7; dz++) putAt(c, plotX + dx, 151, plotZ + dz, 6, 0);
            }
        }
        if (i == 356) {
            // flags 3: the blocks tell their neighbours (fluids and sand schedule their ticks)
            put3(c, plotX + 15, 151, plotZ + 7, 11);
            put3(c, plotX + 8, 151, plotZ + 7, 11);
            put3(c, plotX + 15, 151, plotZ + 8, 9);
            put3(c, plotX + 3, 151, plotZ + 8, 9);
            put3(c, plotX + 15, 153, plotZ + 9, 12);
            put3(c, plotX + 14, 153, plotZ + 9, 12);
            put3(c, plotX + 13, 153, plotZ + 9, 13);
            put3(c, plotX + 15, 150, plotZ + 10, 87);
            put3(c, plotX + 14, 150, plotZ + 10, 87);
            put3(c, plotX + 13, 151, plotZ + 10, 5);
            put3(c, plotX + 15, 151, plotZ + 10, 51);
            put3(c, plotX + 14, 151, plotZ + 10, 51);
            put3(c, plotX + 13, 152, plotZ + 10, 51);
            for (int k = 13; k <= 15; k++) put3(c, plotX + k, 151, plotZ + 11, 46);
            put3(c, plotX + 12, 151, plotZ + 11, 51);
            put3(c, plotX + 15, 151, plotZ + 12, 18);
            put3(c, plotX + 15, 152, plotZ + 12, 18);
            put3(c, plotX + 14, 151, plotZ + 12, 18);
            for (int k = 13; k <= 15; k++) put3(c, plotX + k, 151, plotZ + 13, 1);
            c.world.setBlockWithMetadata(plotX + 12, 151, plotZ + 13, 33, 5, 3);
            c.lines.add("putlate i:356 i:" + (plotX + 12) + " i:151 i:" + (plotZ + 13) + " i:33 i:5 i:3");
            c.world.setBlockWithMetadata(plotX + 15, 151, plotZ + 15, 154, 5, 3);
            c.lines.add("putlate i:356 i:" + (plotX + 15) + " i:151 i:" + (plotZ + 15) + " i:154 i:5 i:3");
            net.minecraft.item.ItemStack s = new net.minecraft.item.ItemStack(4, 32, 0);
            ((net.minecraft.inventory.Inventory) c.world.getBlockEntity(plotX + 15, 151, plotZ + 15)).setItem(0, s);
            c.lines.add("cset i:356 i:" + (plotX + 15) + " i:151 i:" + (plotZ + 15) + " i:0 i:4 i:32 i:0 i:0");
        }
        // the piston is powered
        if (i == 362) put3(c, plotX + 12, 151, plotZ + 14, 152);
        // (e) rain, and bolts at the plot's border
        if (i == 395) {
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:395 i:1 i:100000");
        }
        if (i == 400) bolt(c, plotX + 15.5, 151.0, plotZ + 15.5);
        if (i == 410) bolt(c, plotX + 15.5, 151.0, plotZ + 4.5);
        if (i == 441) chat(c, i, "/tp probe " + (cx + 3000) + " 200 " + cz);
    }
}
