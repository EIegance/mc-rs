package oracle;

import net.minecraft.util.math.MathHelper;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.chunk.WorldChunkSection;

/**
 * Variant "lightstream" (D211): the light of naturally generated terrain that streams in while the player moves.
 * The player answers the teleport, flies east at 3 blocks a tick (40 above the spawn height; creative from tick 2 so it is not kicked for floating, no
 * mobs spawn) for 150 ticks and then hovers. Every tick's packets are recorded as usual (the chunk packets carry the
 * light at the moment they are sent); at the ticks in {@link #DUMPS} (before the tick) every chunk within 13 of the
 * player's chunk that the server has loaded is recorded as
 * {@code lightchunk i:tick i:cx i:cz i:sections [i:sy i:crcSky i:crcBlock]...} (crc 0 for an absent array, the CRC32
 * of the 2048 bytes plus 1 otherwise), in cx, cz order.
 */
final class ScenarioLightstream extends Scenario {
    static final int[] DUMPS = {40, 100, 160, 299};
    double x0, y0, z0;

    boolean secondPlayer() {
        return false;
    }

    boolean estates() {
        return false;
    }

    static long crc(byte[] d) {
        if (d == null) return 0;
        java.util.zip.CRC32 c = new java.util.zip.CRC32();
        c.update(d, 0, d.length);
        return c.getValue() + 1;
    }

    static byte[] data(net.minecraft.world.chunk.ChunkNibbleStorage n) throws Exception {
        if (n == null) return null;
        java.lang.reflect.Field f = Names.field(net.minecraft.world.chunk.ChunkNibbleStorage.class, "data");
        f.setAccessible(true);
        return (byte[]) f.get(n);
    }

    void dump(Ctx c) throws Exception {
        int pcx = MathHelper.floor(c.p.x) >> 4, pcz = MathHelper.floor(c.p.z) >> 4;
        for (int cx = pcx - 13; cx <= pcx + 13; cx++) {
            for (int cz = pcz - 13; cz <= pcz + 13; cz++) {
                if (!c.world.chunkCache.hasChunk(cx, cz)) continue;
                WorldChunk ch = c.world.chunkCache.getChunk(cx, cz);
                WorldChunkSection[] secs = ch.getSections();
                StringBuilder sb = new StringBuilder("lightchunk i:" + c.i + " i:" + cx + " i:" + cz);
                int n = 0;
                StringBuilder body = new StringBuilder();
                for (int sy = 0; sy < secs.length; sy++) {
                    if (secs[sy] == null) continue;
                    n++;
                    byte[] sky = data(secs[sy].getSkyLightStorage());
                    byte[] blk = data(secs[sy].getBlockLightStorage());
                    body.append(" i:").append(sy).append(" l:").append(crc(sky)).append(" l:").append(crc(blk));
                }
                sb.append(" i:").append(n).append(body);
                c.lines.add(sb.toString());
            }
        }
    }

    void before(Ctx c) throws Exception {
        if (c.i == 1) {
            x0 = c.p.x;
            y0 = c.p.y;
            z0 = c.p.z;
            PlayerProbe.queue(c.conn, c.lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            c.world.getGameRules().set("doMobSpawning", "false");
        } else {
            int t = Math.min(c.i, 151);
            double x = x0 + 3.0 * (t - 1);
            double y = y0 + 40;
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(x, y, y + 1.62, z0, 0.0F, 0.0F, false));
        }
        if (c.i == 2) {
            // creative: a hovering survival player is kicked for floating after 80 ticks
            c.p.setGameMode(net.minecraft.world.WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:2 i:1");
        }
        for (int d : DUMPS) {
            if (c.i == d) dump(c);
        }
    }
}
