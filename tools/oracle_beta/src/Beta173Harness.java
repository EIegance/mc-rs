// WG-BETA-0: headless harness around Mojang's REAL Beta 1.7.3 world generator. Compiled against the named jar, remapped back to
// official names by run_harness.py and run against Mojang's original client.jar (the same method as oracle/). Writes goldens:
//   b173-s<seed>-raw.golden    raw OverworldChunkGenerator.getChunk output (terrain + surface + caves, nothing populated)
//   b173-s<seed>-pop.golden    populated chunks (blocks, metadata, heightmap, tile entities) after loading a window in row order
//   b173-s<seed>-light.golden  sky / block light of the same populated chunks
// Format: docs/extensions/worldgen/BETA173.md section 11. Big-endian (java.io.DataOutput). Deterministic: no clock, no unseeded Random
// reaches the output (the harness checks that by running twice, see run_harness.py).
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.util.Arrays;

import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.world.World;
import net.minecraft.world.biome.Biome;
import net.minecraft.world.biome.source.BiomeSource;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.chunk.storage.AlphaChunkStorage;
import net.minecraft.world.dimension.Dimension;
import net.minecraft.world.gen.chunk.OverworldChunkGenerator;
import net.minecraft.world.storage.EmptyWorldStorage;

public class Beta173Harness {
    // dumped window: chunks [DUMP_LO, DUMP_LO + DUMP_N) in x and z (8 x 8 = 64 chunks), around the origin so negative coordinates are covered
    static final int DUMP_LO = -4;
    static final int DUMP_N = 8;
    // loaded window for the populated goldens: one chunk more on every side (a chunk is populated when its +x, +z and +x+z neighbours are
    // loaded, and a populate touches the chunks x..x+1, z..z+1), loaded x outer, z inner, ascending
    static final int LOAD_LO = DUMP_LO - 1;
    static final int LOAD_N = DUMP_N + 2;

    static Biome[] biomeList() {
        return new Biome[]{Biome.RAINFOREST, Biome.SWAMPLAND, Biome.SEASONAL_FOREST, Biome.FOREST, Biome.SAVANNA, Biome.SHRUBLAND,
                Biome.TAIGA, Biome.DESERT, Biome.PLAINS, Biome.ICE_DESERT, Biome.TUNDRA};
    }

    static int biomeIndex(Biome b) {
        Biome[] l = biomeList();
        for (int i = 0; i < l.length; i++) {
            if (l[i] == b) {
                return i;
            }
        }
        throw new IllegalStateException("unexpected biome " + b.name);
    }

    static World newWorld(long seed) {
        return new World(new EmptyWorldStorage(), "b173", Dimension.fromId(0), seed);
    }

    public static void main(String[] args) throws Exception {
        File out = new File(args[0]);
        out.mkdirs();
        for (int i = 1; i < args.length; i++) {
            long seed = Long.parseLong(args[i]);
            raw(out, seed);
            populated(out, seed);
        }
    }

    // ---- raw ----------------------------------------------------------------------------------------------------------------------

    static void raw(File out, long seed) throws Exception {
        World world = newWorld(seed);
        OverworldChunkGenerator gen = new OverworldChunkGenerator(world, seed);
        DataOutputStream o = open(new File(out, "b173-s" + seed + "-raw.golden"));
        o.writeBytes("B173RAW1");
        o.writeLong(seed);
        o.writeInt(DUMP_LO);
        o.writeInt(DUMP_LO);
        o.writeInt(DUMP_N);
        o.writeInt(DUMP_N);
        byte[][] first = new byte[DUMP_N * DUMP_N][];
        int n = 0;
        for (int cx = DUMP_LO; cx < DUMP_LO + DUMP_N; cx++) {
            for (int cz = DUMP_LO; cz < DUMP_LO + DUMP_N; cz++) {
                WorldChunk c = gen.getChunk(cx, cz);
                first[n++] = c.blocks.clone();
                o.writeInt(cx);
                o.writeInt(cz);
                o.write(c.blocks);
                o.write(c.heightMap);
                // the climate of the chunk: the generator's own call, repeated (it is a pure function of seed and position)
                BiomeSource bs = world.getBiomeSource();
                Biome[] biomes = bs.getBiomes(null, cx * 16, cz * 16, 16, 16);
                for (int k = 0; k < 256; k++) {
                    o.writeByte(biomeIndex(biomes[k]));
                }
                for (int k = 0; k < 256; k++) {
                    o.writeLong(Double.doubleToRawLongBits(bs.temperatures[k]));
                }
                for (int k = 0; k < 256; k++) {
                    o.writeLong(Double.doubleToRawLongBits(bs.downfalls[k]));
                }
            }
        }
        o.close();
        // order independence of the raw generator (it reseeds per chunk): the same chunks in the reverse order, one more generator
        World world2 = newWorld(seed);
        OverworldChunkGenerator gen2 = new OverworldChunkGenerator(world2, seed);
        for (int cx = DUMP_LO + DUMP_N - 1; cx >= DUMP_LO; cx--) {
            for (int cz = DUMP_LO + DUMP_N - 1; cz >= DUMP_LO; cz--) {
                int idx = (cx - DUMP_LO) * DUMP_N + (cz - DUMP_LO);
                if (!Arrays.equals(first[idx], gen2.getChunk(cx, cz).blocks)) {
                    throw new IllegalStateException("raw generator depends on the call order at " + cx + "," + cz);
                }
            }
        }
        System.out.println("raw s" + seed + " done");
    }

    // ---- populated ----------------------------------------------------------------------------------------------------------------

    static void populated(File out, long seed) throws Exception {
        World world = newWorld(seed);
        // b1.7.3 itself leaves World.random unseeded (new Random()); the flowing-lava tick that the lava-fall feature triggers in populate
        // draws from it (FlowingLiquidBlock.tick: random.nextInt(4)), so the real game is not deterministic there. The harness seeds it.
        world.random.setSeed(seed);
        for (int cx = LOAD_LO; cx < LOAD_LO + LOAD_N; cx++) {
            for (int cz = LOAD_LO; cz < LOAD_LO + LOAD_N; cz++) {
                world.getChunkAt(cx, cz);
            }
        }
        DataOutputStream p = open(new File(out, "b173-s" + seed + "-pop.golden"));
        DataOutputStream l = open(new File(out, "b173-s" + seed + "-light.golden"));
        p.writeBytes("B173POP1");
        l.writeBytes("B173LIT1");
        for (DataOutputStream o : new DataOutputStream[]{p, l}) {
            o.writeLong(seed);
            o.writeInt(DUMP_LO);
            o.writeInt(DUMP_LO);
            o.writeInt(DUMP_N);
            o.writeInt(DUMP_N);
        }
        p.writeInt(LOAD_LO);
        p.writeInt(LOAD_N);
        for (int cx = DUMP_LO; cx < DUMP_LO + DUMP_N; cx++) {
            for (int cz = DUMP_LO; cz < DUMP_LO + DUMP_N; cz++) {
                WorldChunk c = world.getChunkAt(cx, cz);
                if (!c.terrainPopulated) {
                    throw new IllegalStateException("chunk " + cx + "," + cz + " is not populated");
                }
                p.writeInt(cx);
                p.writeInt(cz);
                p.write(c.blocks);
                p.write(c.blockMetadata.data);
                p.write(c.heightMap);
                NbtCompound full = new NbtCompound();
                AlphaChunkStorage.saveChunkToNbt(c, world, full);
                NbtList tiles = full.getList("TileEntities");
                NbtCompound only = new NbtCompound();
                only.put("TileEntities", tiles);
                ByteArrayOutputStream bytes = new ByteArrayOutputStream();
                NbtIo.write(only, new DataOutputStream(bytes));
                p.writeInt(bytes.size());
                p.write(bytes.toByteArray());
                l.writeInt(cx);
                l.writeInt(cz);
                l.write(c.skyLight.data);
                l.write(c.blockLight.data);
            }
        }
        p.close();
        l.close();
        // which chunks of a wider window are resident (the features may have loaded neighbours of the load window)
        int resident = 0;
        for (int cx = LOAD_LO - 3; cx < LOAD_LO + LOAD_N + 3; cx++) {
            for (int cz = LOAD_LO - 3; cz < LOAD_LO + LOAD_N + 3; cz++) {
                if (world.getChunkSource().hasChunk(cx, cz)) {
                    resident++;
                }
            }
        }
        System.out.println("pop s" + seed + " done, resident chunks in the +-3 border window: " + resident + " (load window " + (LOAD_N * LOAD_N) + ")");
    }

    static DataOutputStream open(File f) throws Exception {
        return new DataOutputStream(new java.io.BufferedOutputStream(new FileOutputStream(f), 1 << 16));
    }
}
