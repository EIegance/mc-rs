package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "biomeai" (T6, N8): what the biome decides, free-running. Night (13800: full moon, phase 0), normal difficulty, mob spawning on
 * (monsters, animals, water creatures, bats), the player standing still in a stone box. At 2 the chunks within 9 of the player's are
 * painted in a grid of 3 x 3 cells of 6 x 6 chunks ({@code wbiome i:tick i:cx i:cz i:biome}): desert, jungle, ice plains / mushroom
 * island, swamp (the player's), ocean / taiga, plains, ice mountains. At 3 a platform of stone 17 x 17 with clear air above ({@code wfill})
 * at the centre of every cell, a snow golem on each (and three wolves on the taiga's) at 5 ({@code mobat}): it takes fire damage in the hot biomes (temperature above 1.0), leaves
 * snow where it walks in the cold ones (below 0.8) and is hurt by rain. From 150 it rains (2 to 6 of the cells: rain, snow and
 * ice by biome: {@code wweather}), at 700 it stops. The spawner runs free all along (the monster list of each biome, the wolves
 * of the taiga at the animal rounds of 400 and 800, bats, squid, slimes in the swamp, the mushroom island with no monsters), every tick
 * recording the spawner's chunk map in its iteration order ({@code spawnorder}, as ScenarioNaturalocelot). 880 ticks.
 */
final class ScenarioBiomeai extends Scenario {
    static final int[][] GRID = {{2, 21, 12}, {14, 6, 0}, {5, 1, 13}};
    int px, py, pz, pcx, pcz;

    boolean secondPlayer() {
        return false;
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void order(Ctx c, int tick) throws Exception {
        java.lang.reflect.Field nsF = Names.field(net.minecraft.server.world.ServerWorld.class, "naturalSpawner");
        nsF.setAccessible(true);
        java.lang.reflect.Field mapF = Names.field(net.minecraft.world.NaturalSpawner.class, "mobSpawningChunks");
        mapF.setAccessible(true);
        StringBuilder so = new StringBuilder("spawnorder i:" + tick);
        for (Object o : ((java.util.Map<?, ?>) mapF.get(nsF.get(c.world))).keySet()) {
            net.minecraft.util.math.ChunkPos cp = (net.minecraft.util.math.ChunkPos) o;
            so.append(" i:").append(cp.x).append(" i:").append(cp.z).append(" i:").append(System.identityHashCode(cp));
        }
        c.lines.add(so.toString());
    }

    void before(Ctx c) throws Exception {
        if (c.i > 1) order(c, c.i - 1);
        if (c.i == 1) {
            PlayerProbe.queue(c.conn, c.lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            java.util.Calendar cal = c.world.getCalendar();
            c.lines.add("calendar i:" + (cal.get(2) + 1) + " i:" + cal.get(5));
            c.world.getData().setTimeOfDay(13800L);
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        } else {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, mv);
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            pcx = px >> 4;
            pcz = pz >> 4;
            fill(c, px - 1, py - 1, pz - 1, px + 1, py + 2, pz - 1, 1);
            fill(c, px - 1, py - 1, pz + 1, px + 1, py + 2, pz + 1, 1);
            fill(c, px - 1, py - 1, pz, px - 1, py + 2, pz, 1);
            fill(c, px + 1, py - 1, pz, px + 1, py + 2, pz, 1);
            fill(c, px, py + 2, pz, px, py + 2, pz, 1);
            // the grid: cell (a, b) covers the chunks pcx - 9 + 6a .. +5 and pcz - 9 + 6b .. +5; the 19th column / row joins the last cell
            for (int cx = pcx - 9; cx <= pcx + 9; cx++) {
                for (int cz = pcz - 9; cz <= pcz + 9; cz++) {
                    int a = Math.min((cx - (pcx - 9)) / 6, 2), b = Math.min((cz - (pcz - 9)) / 6, 2);
                    byte[] bio = new byte[256];
                    java.util.Arrays.fill(bio, (byte) GRID[b][a]);
                    c.world.getChunkAt(cx, cz).setBiomes(bio);
                    c.lines.add("wbiome i:2 i:" + cx + " i:" + cz + " i:" + GRID[b][a]);
                }
            }
        }
        if (c.i == 3) {
            // the platforms: the centre of cell (a, b) is at the corner of its third and fourth chunk
            for (int b = 0; b < 3; b++) {
                for (int a = 0; a < 3; a++) {
                    if (a == 1 && b == 1) continue;
                    int cx = (pcx - 9 + 6 * a + 3) * 16, cz = (pcz - 9 + 6 * b + 3) * 16;
                    fill(c, cx - 8, py - 8, cz - 8, cx + 8, py - 1, cz + 8, 1);
                    fill(c, cx - 8, py, cz - 8, cx + 8, py + 22, cz + 8, 0);
                }
            }
        }
        if (c.i == 5) {
            for (int b = 0; b < 3; b++) {
                for (int a = 0; a < 3; a++) {
                    if (a == 1 && b == 1) continue;
                    spawn(c, 97, (pcx - 9 + 6 * a + 3) * 16, (pcz - 9 + 6 * b + 3) * 16);
                }
            }
            // three wolves on the taiga's platform (cell a = 0, b = 2): wild wolves of a taiga
            int tx = (pcx - 9 + 3) * 16, tz = (pcz - 9 + 12 + 3) * 16;
            spawn(c, 95, tx + 3, tz);
            spawn(c, 95, tx, tz + 3);
            spawn(c, 95, tx - 3, tz - 2);
        }
        if (c.i == 150) weather(c, true);
        if (c.i == 700) weather(c, false);
    }

    void weather(Ctx c, boolean on) {
        c.world.getData().setRaining(on);
        c.world.getData().setRainTime(100000);
        c.lines.add("wweather i:" + c.i + " i:" + (on ? 1 : 0) + " i:100000");
    }

    int spawn(Ctx c, int kind, int bx, int bz) {
        int by = c.world.getSurfaceHeight(bx, bz);
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("mobat i:" + c.i + " i:" + kind + " d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)) + " i:0");
        return m.networkId;
    }
}
