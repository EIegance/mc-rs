import java.io.DataOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.BufferedOutputStream;
import java.nio.file.Files;
import java.util.zip.GZIPOutputStream;

import net.minecraft.client.Minecraft;
import net.minecraft.world.LightType;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.client.world.ClientWorld;

/**
 * SRL-4: starts the (named) original 1.6.4 client and, on request, dumps what its world holds: the blocks, both light layers and
 * the height map of every loaded chunk within a radius of the player. A request is a file {dir}/dump-N.req holding the radius;
 * the answer is {dir}/dump-N.bin.gz (written to a .tmp first). Nothing of the game is changed. Used by
 * tools/scripts/check_server_relight_clients.py (vanilla client against mc_serve with server-relight on / off).
 *
 *   java -cp client-named.jar:libs:classes RelightDump DIR [Main arguments...]
 */
public class RelightDump {
    public static void main(String[] args) throws Exception {
        final File dir = new File(args[0]);
        String[] rest = new String[args.length - 1];
        System.arraycopy(args, 1, rest, 0, rest.length);
        Thread t = new Thread(new Runnable() {
            public void run() {
                loop(dir);
            }
        }, "relight-dump");
        t.setDaemon(true);
        t.start();
        net.minecraft.client.main.Main.main(rest);
    }

    static void loop(File dir) {
        int n = 0;
        while (true) {
            try {
                Thread.sleep(200);
                File req = new File(dir, "dump-" + n + ".req");
                if (!req.exists()) {
                    continue;
                }
                String text = new String(Files.readAllBytes(req.toPath())).trim();
                int radius = Integer.parseInt(text);
                File tmp = new File(dir, "dump-" + n + ".tmp");
                dump(tmp, radius);
                File out = new File(dir, "dump-" + n + ".bin.gz");
                if (!tmp.renameTo(out)) {
                    throw new RuntimeException("rename");
                }
                n++;
            } catch (Throwable e) {
                e.printStackTrace();
            }
        }
    }

    static void dump(File file, int radius) throws Exception {
        Minecraft mc = Minecraft.getInstance();
        ClientWorld world = mc.world;
        if (world == null || mc.player == null) {
            throw new RuntimeException("no world");
        }
        int pcx = ((int) Math.floor(mc.player.x)) >> 4;
        int pcz = ((int) Math.floor(mc.player.z)) >> 4;
        DataOutputStream out = new DataOutputStream(new BufferedOutputStream(new GZIPOutputStream(new FileOutputStream(file)), 1 << 16));
        out.writeInt(0x52454c31);
        out.writeInt(pcx);
        out.writeInt(pcz);
        int count = 0;
        for (int cz = pcz - radius; cz <= pcz + radius; cz++) {
            for (int cx = pcx - radius; cx <= pcx + radius; cx++) {
                if (world.isChunkLoadedAt(cx, cz)) {
                    count++;
                }
            }
        }
        out.writeInt(count);
        for (int cz = pcz - radius; cz <= pcz + radius; cz++) {
            for (int cx = pcx - radius; cx <= pcx + radius; cx++) {
                if (!world.isChunkLoadedAt(cx, cz)) {
                    continue;
                }
                WorldChunk c = world.getChunkAt(cx, cz);
                out.writeInt(cx);
                out.writeInt(cz);
                for (int i = 0; i < 256; i++) {
                    out.writeShort(c.heightMap[i]);
                }
                for (int y = 0; y < 256; y++) {
                    for (int z = 0; z < 16; z++) {
                        for (int x = 0; x < 16; x++) {
                            out.writeShort(c.getBlockAt(x, y, z));
                            out.writeByte(c.getLightAt(LightType.SKY, x, y, z));
                            out.writeByte(c.getLightAt(LightType.BLOCK, x, y, z));
                        }
                    }
                }
            }
        }
        out.close();
    }
}
