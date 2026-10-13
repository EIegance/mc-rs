package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "naturalocelot" (D172): natural spawning of ocelots. Day, normal difficulty, mob spawning on (monsters; animals off: the ocelots, animals all the same, are removed on their first tick). At 2
 * the biome of every chunk within 9 of the player's is set to jungle ({@code wbiome i:tick i:cx i:cz i:biome}); from 20 to 22 (spawning is off at other times: {@code wrule i:tick i:on}) the
 * pick of the spawner's biome entries ({@code nextInt(53)} on {@code World.random}) is pinned to the last, the ocelot: the
 * spawner makes ocelots (a third fail their {@code canSpawn} roll, one in seven brings two kittens). The player is boxed in
 * stone at 2 (as in "nightspawn": the spawner's chunk map is recorded as {@code spawnorder}). 300 ticks.
 */
final class ScenarioNaturalocelot extends Scenario {
    int px, py, pz;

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
            c.world.getData().setTimeOfDay(6000L);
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
            fill(c, px - 1, py - 1, pz - 1, px + 1, py + 2, pz - 1, 1);
            fill(c, px - 1, py - 1, pz + 1, px + 1, py + 2, pz + 1, 1);
            fill(c, px - 1, py - 1, pz, px - 1, py + 2, pz, 1);
            fill(c, px + 1, py - 1, pz, px + 1, py + 2, pz, 1);
            fill(c, px, py + 2, pz, px, py + 2, pz, 1);
        }
        if (c.i == 2) {
            int pcx = px >> 4, pcz = pz >> 4;
            for (int cx = pcx - 9; cx <= pcx + 9; cx++) {
                for (int cz = pcz - 9; cz <= pcz + 9; cz++) {
                    byte[] b = new byte[256];
                    java.util.Arrays.fill(b, (byte) 21);
                    c.world.getChunkAt(cx, cz).setBiomes(b);
                    c.lines.add("wbiome i:2 i:" + cx + " i:" + cz + " i:21");
                }
            }
        }
        // spawning is off but for the two ticks of the pin: only the ocelots (no hostile mob with a random UUID) appear
        if (c.i == 1) {
            c.world.getGameRules().set("doMobSpawning", "false");
            c.lines.add("wrule i:1 i:0");
        }
        if (c.i == 20) {
            c.world.getGameRules().set("doMobSpawning", "true");
            c.lines.add("wrule i:20 i:1");
            PinRandom.world(c, 53, 51);
        }
        if (c.i == 22) {
            PinRandom.world(c, 0, 0);
            c.world.getGameRules().set("doMobSpawning", "false");
            c.lines.add("wrule i:22 i:0");
        }
    }

    int bigSlime = -1;

    /** A mob of the entity id on the surface at a column, facing north (a slime of the given size when above 0), recorded. */
    int spawn(Ctx c, int kind, int bx, int bz, int size) throws Exception {
        int by = c.world.getSurfaceHeight(bx, bz);
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        if (size > 0) {
            java.lang.reflect.Method setSize = Names.method(net.minecraft.entity.living.mob.monster.SlimeEntity.class, "setSize", int.class);
            setSize.setAccessible(true);
            setSize.invoke(m, size);
        }
        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("mobat i:" + c.i + " i:" + kind + " d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)) + " i:" + size);
        return m.networkId;
    }
}
