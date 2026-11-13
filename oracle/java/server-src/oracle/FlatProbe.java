package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.Writer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.zip.GZIPInputStream;

import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.server.dedicated.DedicatedServer;
import net.minecraft.world.chunk.storage.RegionFile;

/**
 * Whole-world oracle for the superflat suites (worldflat*; F1-FLAT): {@link ServerProbe}'s default mode (the original dedicated server
 * created in the current directory, {@code init()} = spawn search + 625 spawn-area chunks, {@code shutdown()} = save) with a smaller
 * golden. A superflat world's spawn search runs its 1000 steps (the surface block at y 63 is rarely grass), so the server holds
 * thousands of chunks, each 16 sections of data: the chunks within 3 of the spawn chunk are recorded whole,
 * <pre>worldchunk i:cx i:cz x:NBT</pre>
 * the others as their FNV-1a hash,
 * <pre>worldchunkh i:cx i:cz l:hash</pre>
 * (entities masked as in ServerProbe), then {@code leveldat} as in ServerProbe, after the {@code worldrandom}, {@code worldvillager} and
 * {@code worldentity} records of {@link ServerProbe#generationState}.
 */
public final class FlatProbe {
    static byte[] bytes(NbtCompound c) throws IOException {
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        NbtIo.write(c, new DataOutputStream(bo));
        return bo.toByteArray();
    }

    static long fnv(byte[] b) {
        long h = 0xcbf29ce484222325L;
        for (byte x : b) {
            h ^= (x & 0xFF);
            h *= 0x100000001b3L;
        }
        return h;
    }

    public static void main(String[] args) {
        try {
            System.setProperty("oracle.entityClass", net.minecraft.entity.Entity.class.getName());
            run(args);
        } catch (Throwable t) {
            t.printStackTrace();
            System.exit(1);
        }
    }

    private static void run(String[] args) throws Exception {
        File out = new File(args[0]).getAbsoluteFile();
        net.minecraft.stat.Stats.init();
        DedicatedServer server = new DedicatedServer(new File("."));
        if (!(Boolean) Names.method(DedicatedServer.class, "init").invoke(server)) throw new IllegalStateException("server init failed");
        List<String> lines = new ArrayList<String>();
        ServerProbe.generationState(server.worlds[0], lines);
        // the End decorator of a biome-9 world (pillars' crystals, the dragon at 0,128,0), in world.entities order
        for (Object o : server.worlds[0].entities) {
            net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
            String k = net.minecraft.entity.Entities.getKey(e);
            if (!"EnderDragon".equals(k) && !"EnderCrystal".equals(k)) continue;
            lines.add("worldendent " + k + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.x))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.y)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(e.z))
                    + " f:" + Integer.toHexString(Float.floatToRawIntBits(e.yaw)));
        }
        int sx = server.worlds[0].getData().getSpawnX() >> 4, sz = server.worlds[0].getData().getSpawnZ() >> 4;
        server.shutdown();
        try (Writer w = ServerProbe.openGolden(out)) {
            for (String l : lines) w.write(l + "\n");
            File[] regions = new File("world/region").listFiles();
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
                        int cx = rx * 32 + x, cz = rz * 32 + z;
                        byte[] b = bytes(root);
                        if (Math.abs(cx - sx) <= 3 && Math.abs(cz - sz) <= 3) w.write("worldchunk i:" + cx + " i:" + cz + " " + ServerProbe.hex(b) + "\n");
                        else w.write("worldchunkh i:" + cx + " i:" + cz + " l:" + fnv(b) + "\n");
                    }
                }
                r.close();
            }
            NbtCompound level;
            try (DataInputStream in = new DataInputStream(new GZIPInputStream(new FileInputStream("world/level.dat")))) {
                level = NbtIo.read(in);
            }
            level.getCompound("Data").remove("LastPlayed");
            w.write("leveldat " + ServerProbe.hex(bytes(level)) + "\n");
        }
        System.exit(0);
    }
}
