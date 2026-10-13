package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "naturaljockey" (D172): "nightspawn" (D133) with the 1 in 100 roll of {@code SpiderEntity.initialize} pinned to hit
 * ({@code PinRandom} on {@code World.random} from tick 3, the stream itself unchanged): every naturally spawned spider has a
 * skeleton on its back. The rest as below.
 *
 * <p>Variant "nightspawn" (D133): natural monster spawning at night. Difficulty normal (2), the time of day set to 13800
 * before the first tick, mob spawning on (monsters; animals off), the player standing still. The player is boxed in
 * stone at tick 2 (the box of "zombiewall": the two cells it stands in open, stone around and above) so the monsters
 * that spawn around (spiders, zombies, skeletons, creepers, ...) cannot reach it; at tick 300 the box is removed
 * and they come, two size 2 slimes at 301 (the player kills one with an iron sword at 303), a spider and an enderman at 305, the box returns at 345; a slime stands five blocks away from tick 5 (fill records {@code wfill i:tick i:x0 i:y0 i:z0 i:x1 i:y1 i:z1 i:id}, flags 2, in order).
 * Every tick after the first also records the spawner's chunk HashMap in its iteration order with each key's identity
 * hash ({@code spawnorder i:tick ...}, as after that tick; the record for tick n is written before tick n + 1).
 */
final class ScenarioNaturaljockey extends Scenario {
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
            fill(c, px - 1, py - 1, pz - 1, px + 1, py + 2, pz - 1, 1);
            fill(c, px - 1, py - 1, pz + 1, px + 1, py + 2, pz + 1, 1);
            fill(c, px - 1, py - 1, pz, px - 1, py + 2, pz, 1);
            fill(c, px + 1, py - 1, pz, px + 1, py + 2, pz, 1);
            fill(c, px, py + 2, pz, px, py + 2, pz, 1);
        }
        if (c.i == 3) {
            // shifts World.random by two draws (this seed's stream has a spider jockey, which is not ported)
            c.world.random.nextInt(7);
            int r = c.world.random.nextInt(7);
            c.lines.add("wrand i:3 i:" + r);
            PinRandom.world(c, 100, 0);
        }
        // placed mobs (recorded {@code mobat i:tick i:kind d:x d:y d:z f:yaw i:size}): a slime at 5, two size 2 slimes at 301,
        // a spider and an enderman at 305; the iron sword in the first slot kills the first big slime at 303
        if (c.i == 2) c.p.inventory.items[0] = new net.minecraft.item.ItemStack(267, 1, 0);
        if (c.i == 5) spawn(c, 55, px + 5, pz, 0);
        if (c.i == 301) {
            bigSlime = spawn(c, 55, px + 2, pz - 1, 2);
            spawn(c, 55, px - 3, pz, 2);
        }
        if (c.i == 303) interact(c, bigSlime, 1);
        if (c.i == 305) {
            spawn(c, 52, px + 3, pz - 4, 0);
            spawn(c, 58, px, pz - 9, 0);
        }
        // the box goes at 300: the cells and walls from the player's feet up (the floor stays), and returns at 345
        if (c.i == 300) fill(c, px - 1, py, pz - 1, px + 1, py + 2, pz + 1, 0);
        if (c.i == 345) {
            fill(c, px - 1, py, pz - 1, px + 1, py + 2, pz - 1, 1);
            fill(c, px - 1, py, pz + 1, px + 1, py + 2, pz + 1, 1);
            fill(c, px - 1, py, pz, px - 1, py + 2, pz, 1);
            fill(c, px + 1, py, pz, px + 1, py + 2, pz, 1);
            fill(c, px, py + 2, pz, px, py + 2, pz, 1);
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
