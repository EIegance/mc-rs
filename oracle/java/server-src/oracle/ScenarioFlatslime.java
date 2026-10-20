package oracle;

/**
 * Variant "flatslime" (F1-FLAT): the slimes of a superflat world (suite worldflatslime: the default settings, {@code spawn-monsters=true}).
 * {@code SlimeEntity.canSpawn} lets a slime through in a FLAT world only on a draw of {@code nextInt(4) == 1}, then the slime chunk
 * and 1 in 10 rules. Daytime (6000: the light checks of the other monsters fail, a slime has none), easy difficulty, mob spawning on, the
 * creative player standing still in the open, so the spawner runs free for 400 ticks over the flat chunks round it (the player's
 * spawn was searched for 1000 times: the world's spawn point sits far from the origin). Every tick's packets and every entity's state
 * are recorded as usual; the spawner's chunk map is recorded in its iteration order ({@code spawnorder}).
 */
final class ScenarioFlatslime extends Scenario {
    boolean secondPlayer() {
        return false;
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
            c.world.getData().setTimeOfDay(6000L);
            c.world.difficulty = 1;
            c.lines.add("hdiff i:1 i:1");
        } else {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, mv);
        }
        if (c.i == 2) {
            c.p.setGameMode(net.minecraft.world.WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:2 i:1");
        }
    }
}
