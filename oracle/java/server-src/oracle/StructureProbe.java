package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.Writer;
import java.util.Map;
import java.util.Random;

import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.Vec3i;
import net.minecraft.world.gen.feature.SavedFeatureData;
import net.minecraft.world.gen.structure.MineshaftStructure;
import net.minecraft.world.gen.structure.StrongholdPieces;
import net.minecraft.world.gen.structure.StrongholdStructure;
import net.minecraft.world.gen.structure.StructureFeature;
import net.minecraft.world.gen.structure.StructureStart;
import net.minecraft.world.gen.structure.TempleStructure;
import net.minecraft.world.gen.structure.VillageStructure;

/**
 * Structure layout oracle (mode "structures", D38): fresh instances of the four overworld structure features run
 * over a grid of chunks around the spawn chunk exactly as OverworldChunkGenerator.getChunk calls them
 * (Generator.place: the 17x17 start chunks around each chunk, carver Random per start chunk), against the real
 * ServerWorld (biome source, World.setRandomSeed). Nothing is post-processed, so this is the structures' layout as
 * created. Per feature, in the order mineshaft, village, stronghold, temple:
 *
 * structmap <name> <count>                              then the starts in the HashMap's iteration order:
 * structstart <name> <chunkX> <chunkZ> <nbt>            StructureStart.toNbt(chunkX, chunkZ), NbtIo.write
 *
 * Grid: chunks spawn-40 .. spawn+40 in x (outer) and z (inner).
 *
 * Then single starts made directly from a seeded Random at chunks anywhere (their layouts do not read the world):
 *
 * structlayout <name> <seed> <chunkX> <chunkZ> <nbt> <nextLong after>
 *
 * Stronghold: StrongholdStructure.createStructure's loop (new Start until it has a portal room), 300 starts.
 */
final class StructureProbe {

    private final Writer out;
    private final ServerWorld world;

    StructureProbe(Writer out, ServerWorld world) {
        this.out = out;
        this.world = world;
    }

    private static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder(b.length * 2);
        for (byte x : b) sb.append(Character.forDigit(x >> 4 & 15, 16)).append(Character.forDigit(x & 15, 16));
        return sb.toString();
    }

    void run() throws Exception {
        Vec3i spawn = world.getSpawnPoint();
        int scx = spawn.x >> 4, scz = spawn.z >> 4;
        out.write("structgrid i:" + (scx - 40) + " i:" + (scz - 40) + " i:" + (scx + 40) + " i:" + (scz + 40) + "\n");
        StructureFeature[] features = {new MineshaftStructure(), new VillageStructure(), new StrongholdStructure(), new TempleStructure()};
        String[] names = {"Mineshaft", "Village", "Stronghold", "Temple"};
        for (int f = 0; f < features.length; f++) {
            // A fresh feature would load the world's saved data for its type - the starts the real generator has
            // already made and post-processed during spawn preparation. Give it its own empty saved data instead
            // (loadSavedData only loads while the field is null).
            Names.field(StructureFeature.class, "savedData").set(features[f], new SavedFeatureData(names[f]));
            for (int cx = scx - 40; cx <= scx + 40; cx++)
                for (int cz = scz - 40; cz <= scz + 40; cz++)
                    features[f].place(null, world, cx, cz, null);
            @SuppressWarnings("unchecked") // protected in the original
            Map<Long, StructureStart> map = (Map<Long, StructureStart>) Names.field(StructureFeature.class, "structures").get(features[f]);
            out.write("structmap " + names[f] + " i:" + map.size() + "\n");
            for (StructureStart s : map.values()) {
                NbtCompound n = s.toNbt(s.getChunkX(), s.getChunkZ());
                ByteArrayOutputStream bo = new ByteArrayOutputStream();
                NbtIo.write(n, new DataOutputStream(bo));
                out.write("structstart " + names[f] + " i:" + s.getChunkX() + " i:" + s.getChunkZ() + " x:" + hex(bo.toByteArray()) + "\n");
            }
        }
        Random g = new Random(20131001L);
        for (int k = 0; k < 300; k++) {
            long seed = g.nextLong();
            int cx = g.nextInt(2001) - 1000, cz = g.nextInt(2001) - 1000;
            Random rnd = new Random(seed);
            StructureStart s = new StrongholdStructure.Start(world, rnd, cx, cz);
            while (s.getPieces().isEmpty() || ((StrongholdPieces.Start) s.getPieces().get(0)).endPortalRoom == null)
                s = new StrongholdStructure.Start(world, rnd, cx, cz);
            layout("Stronghold", seed, cx, cz, s, rnd);
        }
    }

    private void layout(String name, long seed, int cx, int cz, StructureStart s, Random rnd) throws IOException {
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        NbtIo.write(s.toNbt(cx, cz), new DataOutputStream(bo));
        out.write("structlayout " + name + " l:" + seed + " i:" + cx + " i:" + cz + " x:" + hex(bo.toByteArray()) + " l:" + rnd.nextLong() + "\n");
    }
}
