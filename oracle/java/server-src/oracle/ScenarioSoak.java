package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "soak": a long natural-world soak. Difficulty normal (2), the time of day set to 12000 (dusk) before the
 * first tick, animals and monsters spawning naturally, nothing pinned or shifted: the untouched streams of the
 * spawner, the mobs and the random ticks across dusk into night. The player stands still, boxed in stone at tick 2
 * (the box of "nightspawn", {@code wfill i:tick i:x0 i:y0 i:z0 i:x1 i:y1 i:z1 i:id}, flags 2) so the monsters cannot
 * reach it. Every tick after the first records the spawner's chunk HashMap in its iteration order with each key's
 * identity hash ({@code spawnorder i:tick ...}, as after that tick).
 */
final class ScenarioSoak extends Scenario {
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

    /** Leader zombies already recorded (by network id). */
    final java.util.HashSet<Integer> leaders = new java.util.HashSet<Integer>();

    /**
     * Each zombie with a "Leader zombie bonus" max health modifier, once, as after that tick:
     * {@code leaderuuid i:tick i:nid l:most l:least} (the suite's counter-based java.util.UUID makes the UUID the same in
     * every run; the port takes it from here).
     */
    void leaderUuids(Ctx c, int tick) {
        for (Object o : c.world.entities) {
            if (!(o instanceof net.minecraft.entity.living.mob.monster.ZombieEntity)) continue;
            net.minecraft.entity.living.LivingEntity l = (net.minecraft.entity.living.LivingEntity) o;
            if (leaders.contains(l.networkId)) continue;
            for (Object m : l.getAttribute(net.minecraft.entity.living.attribute.EntityAttributes.MAX_HEALTH).getModifiers()) {
                net.minecraft.entity.living.attribute.AttributeModifier am = (net.minecraft.entity.living.attribute.AttributeModifier) m;
                if (!am.getName().equals("Leader zombie bonus")) continue;
                leaders.add(l.networkId);
                c.lines.add("leaderuuid i:" + tick + " i:" + l.networkId + " l:" + am.getId().getMostSignificantBits() + " l:" + am.getId().getLeastSignificantBits());
            }
        }
    }

    void before(Ctx c) throws Exception {
        if (c.i > 1) order(c, c.i - 1);
        if (c.i > 1) leaderUuids(c, c.i - 1);
        if (c.i == 1) {
            PlayerProbe.queue(c.conn, c.lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            java.util.Calendar cal = c.world.getCalendar();
            c.lines.add("calendar i:" + (cal.get(2) + 1) + " i:" + cal.get(5));
            c.world.getData().setTimeOfDay(12000L);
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
    }
}
