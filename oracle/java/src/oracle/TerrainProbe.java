package oracle;

import java.io.IOException;
import java.io.Writer;
import java.lang.reflect.Field;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Random;

import net.minecraft.util.math.BlockPos;
import net.minecraft.world.World;
import net.minecraft.world.WorldData;
import net.minecraft.world.biome.Biome;
import net.minecraft.world.biome.source.BiomeSource;
import net.minecraft.world.chunk.ChunkSource;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.dimension.Dimension;
import net.minecraft.world.dimension.OverworldDimension;
import net.minecraft.world.gen.Generator;
import net.minecraft.world.gen.WorldGeneratorType;
import net.minecraft.world.gen.chunk.OverworldChunkGenerator;

/**
 * Golden data for biomes and overworld terrain (suites biomesrc, terrain).
 *
 * The generator needs a World only for getSeed(), getBiomeSource() and getBiome(x, z). A World is allocated
 * without running its constructor (no storage, no threads) and given exactly those: WorldData.seed, a dimension
 * whose biomeSource is a real BiomeSource, and a chunk source with no loaded chunks (during generation the chunk
 * being generated is never loaded, so World.getBiome always falls through to the biome source - same as the game).
 */
final class TerrainProbe {

    private final Writer out;

    TerrainProbe(Writer out) {
        this.out = out;
    }

    private void rec(String op, String... values) throws IOException {
        out.write(op);
        for (String v : values) {
            out.write(' ');
            out.write(v);
        }
        out.write('\n');
    }

    static final WorldGeneratorType[] TYPES = {WorldGeneratorType.DEFAULT, WorldGeneratorType.LARGE_BIOMES,
            WorldGeneratorType.DEFAULT_1_1};

    // ------------------------------------------------------------------ fake world

    private static sun.misc.Unsafe unsafe() throws Exception {
        Field f = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        f.setAccessible(true);
        return (sun.misc.Unsafe) f.get(null);
    }

    private static void set(Object o, Class<?> owner, String name, Object v) throws Exception {
        Field f = owner.getDeclaredField(name);
        f.setAccessible(true);
        f.set(o, v);
    }

    static World world(long seed, WorldGeneratorType type) throws Exception {
        // Initialize Block before Item, as the game does (Item first breaks the Block/Item/Stats static-init cycle).
        Class.forName("net.minecraft.block.Block");
        sun.misc.Unsafe u = unsafe();
        World w = (World) u.allocateInstance(net.minecraft.server.world.ServerWorld.class);
        WorldData data = (WorldData) u.allocateInstance(WorldData.class);
        set(data, WorldData.class, "seed", seed);
        Dimension dim = (Dimension) u.allocateInstance(OverworldDimension.class);
        dim.biomeSource = new BiomeSource(seed, type);
        ChunkSource none = (ChunkSource) Proxy.newProxyInstance(ChunkSource.class.getClassLoader(),
                new Class<?>[] {ChunkSource.class}, (proxy, m, args) -> {
                    Class<?> r = m.getReturnType();
                    if (r == boolean.class) return false;
                    if (r == int.class) return 0;
                    if (r == String.class) return "none";
                    if (r == void.class) return null;
                    throw new IllegalStateException("fake world: unexpected ChunkSource." + m.getName());
                });
        set(w, World.class, "data", data);
        set(w, World.class, "dimension", dim);
        set(w, World.class, "chunkSource", none);
        set(w, World.class, "eventListeners", new ArrayList<Object>()); // populateHeightMap notifies listeners
        return w;
    }

    static String bytes(byte[] b) {
        return NbtProbe.x(b);
    }

    // ------------------------------------------------------------------ biomes

    /**
     * biome <id> <name utf16> <baseHeight> <heightVariation> <temperature> <downfall> <surface> <subsurface>
     *       <snowy> <rainy> <scaledTemperature> <scaledDownfall> <humid>
     * temps/downfalls <seed> <type> <x> <z> <sx> <sz> out <float...>
     * noisebiomes/biomes <seed> <type> <x> <z> <sx> <sz> <useCache> out <id...>
     * within <seed> <type> <x> <z> <range> <list> <result>
     * find <seed> <type> <x> <z> <range> <list> <randomSeed> <found> <x> <z> <random.nextLong() afterwards>
     */
    void biomeSource() throws Exception {
        for (int id = 0; id < 256; id++) {
            Biome b = Biome.BY_ID[id];
            if (b == null) continue;
            rec("biome", Probe.i(id), NbtProbe.u(b.name), Probe.f(b.baseHeight), Probe.f(b.heightVariation),
                    Probe.f(b.temperature), Probe.f(b.downfall), Probe.i(b.surfaceBlock), Probe.i(b.subsurfaceBlock),
                    Probe.z(b.isSnowy()), Probe.z(b.isRainy()), Probe.i(b.getScaledTemperature()),
                    Probe.i(b.getScaledDownfall()), Probe.z(b.isHumid()));
        }
        List<List<Biome>> lists = new ArrayList<List<Biome>>();
        lists.add(new BiomeSource().getBiomesForSpawnPoint());
        lists.add(Arrays.asList(Biome.PLAINS, Biome.DESERT));
        lists.add(Arrays.asList(Biome.DESERT, Biome.FOREST, Biome.EXTREME_HILLS, Biome.SWAMPLAND, Biome.TAIGA,
                Biome.ICE_PLAINS, Biome.ICE_MOUNTAINS, Biome.DESERT_HILLS, Biome.FOREST_HILLS, Biome.EXTREME_HILLS_EDGE,
                Biome.JUNGLE, Biome.JUNGLE_HILLS));
        lists.add(Arrays.asList(Biome.OCEAN));
        Random g = new Random(20L);
        for (int s = 0; s < 8; s++) {
            long seed = s == 0 ? 0L : g.nextLong();
            for (int t = 0; t < TYPES.length; t++) {
                BiomeSource src = new BiomeSource(seed, TYPES[t]);
                for (int q = 0; q < 4; q++) {
                    int range = q < 2 ? 3000 : 29000000;
                    int x = g.nextInt(2 * range) - range, z = g.nextInt(2 * range) - range;
                    int sx = 1 + g.nextInt(24), sz = 1 + g.nextInt(24);
                    StringBuilder sb = new StringBuilder();
                    for (float v : src.getTemperatures(null, x, z, sx, sz)) sb.append(' ').append(Probe.f(v));
                    rec("temps", Probe.l(seed), Probe.i(t), Probe.i(x), Probe.i(z), Probe.i(sx), Probe.i(sz), "out" + sb);
                    sb = new StringBuilder();
                    for (float v : src.getDownfalls(null, x, z, sx, sz)) sb.append(' ').append(Probe.f(v));
                    rec("downfalls", Probe.l(seed), Probe.i(t), Probe.i(x), Probe.i(z), Probe.i(sx), Probe.i(sz), "out" + sb);
                    sb = new StringBuilder();
                    for (Biome b : src.getNoiseBiomes(null, x >> 2, z >> 2, sx, sz)) sb.append(' ').append(Probe.i(b.id));
                    rec("noisebiomes", Probe.l(seed), Probe.i(t), Probe.i(x >> 2), Probe.i(z >> 2), Probe.i(sx), Probe.i(sz),
                            Probe.z(false), "out" + sb);
                    // 16x16 chunk-aligned with the cache, and an unaligned area without.
                    int cx = x & ~15, cz = z & ~15;
                    sb = new StringBuilder();
                    for (Biome b : src.getBiomes(null, cx, cz, 16, 16)) sb.append(' ').append(Probe.i(b.id));
                    rec("biomes", Probe.l(seed), Probe.i(t), Probe.i(cx), Probe.i(cz), Probe.i(16), Probe.i(16),
                            Probe.z(true), "out" + sb);
                    sb = new StringBuilder();
                    for (Biome b : src.getBiomes(null, x, z, sx, sz, false)) sb.append(' ').append(Probe.i(b.id));
                    rec("biomes", Probe.l(seed), Probe.i(t), Probe.i(x), Probe.i(z), Probe.i(sx), Probe.i(sz),
                            Probe.z(false), "out" + sb);
                    // getBiome(x, z) through the cache.
                    rec("biome1", Probe.l(seed), Probe.i(t), Probe.i(x), Probe.i(z), Probe.i(src.getBiome(x, z).id));
                    for (int li = 0; li < lists.size(); li++) {
                        int r = new int[] {0, 1, 16, 64, 256}[g.nextInt(5)];
                        rec("within", Probe.l(seed), Probe.i(t), Probe.i(x), Probe.i(z), Probe.i(r), Probe.i(li),
                                Probe.z(src.isBiomeWithin(x, z, r, lists.get(li))));
                        long rs = g.nextLong();
                        Random rnd = new Random(rs);
                        BlockPos p = src.findBiome(x, z, r, lists.get(li), rnd);
                        rec("find", Probe.l(seed), Probe.i(t), Probe.i(x), Probe.i(z), Probe.i(r), Probe.i(li),
                                Probe.l(rs), Probe.z(p != null), Probe.i(p == null ? 0 : p.x),
                                Probe.i(p == null ? 0 : p.z), Probe.l(rnd.nextLong()));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ terrain

    /**
     * chunk <seed> <type> <cx> <cz> <hash terrain> <hash +surface> <hash +caves> <hash +ravines> <biomes x:>
     * chunkfull <seed> <type> <cx> <cz> <blocks x: (32768, index x<<11 | z<<7 | y)>
     * Hashes are java.util.Arrays.hashCode(byte[]). The stages replay OverworldChunkGenerator.getChunk exactly; each
     * chunk is also generated by the real getChunk on a fresh generator and compared block by block (the capture
     * fails if they differ), so the staged replay is proven equal to the game's own method.
     */
    void terrain() throws Exception {
        Random g = new Random(21L);
        int full = 0;
        for (int s = 0; s < 7; s++) {
            long seed = s == 0 ? 0L : s == 1 ? 1L : g.nextLong();
            for (int t = 0; t < TYPES.length; t++) {
                World w = world(seed, TYPES[t]);
                OverworldChunkGenerator gen = new OverworldChunkGenerator(w, seed, false);
                OverworldChunkGenerator real = new OverworldChunkGenerator(w, seed, false);
                for (int q = 0; q < 10; q++) {
                    int range = q < 3 ? 4 : q < 8 ? 2000 : 1870000;
                    int cx = g.nextInt(2 * range) - range, cz = g.nextInt(2 * range) - range;
                    byte[] blocks = chunk(w, gen, real, seed, t, cx, cz);
                    if (q == 0 || q == 4 || q == 9) {
                        rec("chunkfull", Probe.l(seed), Probe.i(t), Probe.i(cx), Probe.i(cz), bytes(blocks));
                        full++;
                    }
                }
            }
        }
        if (full == 0) throw new IllegalStateException("no full chunks");
    }

    private Field randomF, caveF, ravineF, biomesF;

    /** Generates one chunk by the staged replay, checks it against the real getChunk, records a "chunk" line. */
    private byte[] chunk(World w, OverworldChunkGenerator gen, OverworldChunkGenerator real, long seed, int t, int cx,
            int cz) throws Exception {
        if (randomF == null) {
            randomF = OverworldChunkGenerator.class.getDeclaredField("random");
            caveF = OverworldChunkGenerator.class.getDeclaredField("cave");
            ravineF = OverworldChunkGenerator.class.getDeclaredField("ravine");
            biomesF = OverworldChunkGenerator.class.getDeclaredField("biomes");
            for (Field f : new Field[] {randomF, caveF, ravineF, biomesF}) f.setAccessible(true);
        }
        // replay of getChunk
        ((Random) randomF.get(gen)).setSeed(cx * 341873128712L + cz * 132897987541L);
        byte[] blocks = new byte[32768];
        gen.buildTerrain(cx, cz, blocks);
        int h0 = Arrays.hashCode(blocks);
        Biome[] biomes = w.getBiomeSource().getBiomes((Biome[]) biomesF.get(gen), cx * 16, cz * 16, 16, 16);
        biomesF.set(gen, biomes);
        gen.buildSurfaces(cx, cz, blocks, biomes);
        int h1 = Arrays.hashCode(blocks);
        ((Generator) caveF.get(gen)).place(gen, w, cx, cz, blocks);
        int h2 = Arrays.hashCode(blocks);
        ((Generator) ravineF.get(gen)).place(gen, w, cx, cz, blocks);
        int h3 = Arrays.hashCode(blocks);
        byte[] ids = new byte[256];
        for (int k = 0; k < 256; k++) ids[k] = (byte) biomes[k].id;
        // the game's own method must agree
        WorldChunk c = real.getChunk(cx, cz);
        for (int k = 0; k < 32768; k++) {
            int id = c.getBlockAt(k >> 11, k & 127, (k >> 7) & 15);
            if (id != (blocks[k] & 0xff)) {
                throw new IllegalStateException("staged replay differs from getChunk at " + cx + "," + cz + " index " + k);
            }
        }
        if (!Arrays.equals(c.getBiomes(), ids)) throw new IllegalStateException("biomes differ");
        rec("chunk", Probe.l(seed), Probe.i(t), Probe.i(cx), Probe.i(cz), Probe.i(h0), Probe.i(h1),
                Probe.i(h2), Probe.i(h3), bytes(ids));
        return blocks;
    }

    /**
     * terrainbiomes: for each overworld biome id, a chunk whose centre column has that biome (found by random search
     * with the biome source), so every biome's surface rules are exercised. Same "chunk" record format.
     */
    void terrainBiomes() throws Exception {
        Random g = new Random(22L);
        for (int s = 0; s < 3; s++) {
            long seed = g.nextLong();
            for (int t = 0; t < TYPES.length; t++) {
                World w = world(seed, TYPES[t]);
                OverworldChunkGenerator gen = new OverworldChunkGenerator(w, seed, false);
                OverworldChunkGenerator real = new OverworldChunkGenerator(w, seed, false);
                for (int id = 0; id <= 22; id++) {
                    if (id == 8 || id == 9) continue;
                    for (int tries = 0; tries < 20000; tries++) {
                        int range = tries < 10000 ? 3000 : 100000;
                        int cx = g.nextInt(2 * range) - range, cz = g.nextInt(2 * range) - range;
                        if (w.getBiomeSource().getBiomes(null, cx * 16 + 8, cz * 16 + 8, 1, 1, false)[0].id == id) {
                            chunk(w, gen, real, seed, t, cx, cz);
                            break;
                        }
                    }
                }
            }
        }
    }
}
