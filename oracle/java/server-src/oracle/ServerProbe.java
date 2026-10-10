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

    public static void main(String[] args) {
        try {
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
        if (args.length > 1 && (args[1].equals("light") || args[1].equals("features") || args[1].equals("structures"))) {
            try (Writer w = new BufferedWriter(new OutputStreamWriter(new FileOutputStream(out), "UTF-8"))) {
                if (args[1].equals("light")) new LightProbe(w, server.worlds[0]).run();
                else if (args[1].equals("structures")) new StructureProbe(w, server.worlds[0]).run();
                else new FeatureProbe(w, server.worlds[0]).run();
            }
            System.exit(0); // no save: the edits are only recorded
        }
        server.shutdown();
        try (Writer w = new BufferedWriter(new OutputStreamWriter(new FileOutputStream(out), "UTF-8"))) {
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
