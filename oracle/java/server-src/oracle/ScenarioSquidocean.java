package oracle;

/**
 * Variant "squidocean" (P1): natural spawning of water creatures (and bats, animals every 400 ticks) around a standing
 * player on seed 3, whose spawn area borders the sea, over 890 ticks (the worlds are saved at 900: the identity hashes are not reproducible past it): the squid cap ({@code 5 * chunks / 256} against
 * the count taken once per tick, so a tick overshoots), the group spawns, their {@code checkDespawn} (128 blocks at
 * once, 32 blocks after 600 ticks with 1 in 800). Mob spawning stays on (the gamerule), animals on, monsters off; one
 * player, no second login. Every tick after the first also records the spawner's chunk HashMap in iteration order with
 * each key's identity hash ({@code spawnorder i:tick ...}, as after that tick; the record for tick n is written before
 * tick n + 1).
 */
final class ScenarioSquidocean extends Scenario {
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
            java.util.Calendar cal = c.world.getCalendar();
            c.lines.add("calendar i:" + (cal.get(2) + 1) + " i:" + cal.get(5));
        } else {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, mv);
        }
    }
}
