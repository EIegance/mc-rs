package oracle;

import java.io.File;

import net.minecraft.server.dedicated.DedicatedServer;
import net.minecraft.server.world.ServerWorld;

/**
 * The original server loads a Nether it did not write (tools/scripts/check_nether_export.py): runs the dedicated server
 * in-process in the current directory (a world directory with {@code DIM-1/region} files and a server.properties), loads the
 * Nether's chunks -R..R through its chunk cache - which reads them with {@code AnvilChunkStorage}, as it does for a world it
 * wrote itself - marks each of them dirty and shuts down, so that every one of them is saved again by the original, from
 * what it parsed. The script compares the region files before and after.
 */
public final class NetherLoadProbe {
    public static void main(String[] args) {
        try {
            System.setProperty("oracle.entityClass", net.minecraft.entity.Entity.class.getName());
            run(Integer.parseInt(args[0]));
            System.exit(0);
        } catch (Throwable t) {
            t.printStackTrace();
            System.exit(1);
        }
    }

    private static void run(int radius) throws Exception {
        net.minecraft.stat.Stats.init();
        DedicatedServer server = new DedicatedServer(new File("."));
        if (!(Boolean) Names.method(DedicatedServer.class, "init").invoke(server)) throw new IllegalStateException("server init failed");
        ServerWorld nether = server.worlds[1];
        int loaded = 0;
        for (int cx = -radius; cx <= radius; cx++) {
            for (int cz = -radius; cz <= radius; cz++) {
                nether.getChunkAt(cx, cz).markDirty();
                loaded++;
            }
        }
        System.err.println("nether load: " + loaded + " chunks loaded, marked dirty");
        server.shutdown();
    }
}
