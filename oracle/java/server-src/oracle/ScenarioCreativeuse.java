package oracle;

import net.minecraft.network.packet.PlayerInputPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "creativeuse" (D194): a creative player uses the items whose {@code startUsing} changes the stack in survival
 * (right-clicks in the air; {@code ServerPlayerInteractionManager.useItem} puts the size and the damage back in creative):
 * an empty bucket on water and on lava, a water and a lava bucket on the floor, a milk bucket (drunk for 32 ticks), a
 * stack of two boats (on water, on the floor), a stack of three glass bottles on water and a lone one, a stack of two
 * empty maps and a lone one, a stack of two splash potions of swiftness, and a carrot on a stick on a saddled pig the player
 * rides (the stick takes no damage). The stage is a flat stone floor (px-14..px+14, pz-14..pz+14) with air above; water
 * sources are at (px-2, pz+3), (px-1, pz+4), (px, pz+4), lava at (px+2, pz+3). The player becomes creative at 3. The client
 * turns to the aimed block one tick before the use. The static {@code Item.random} is pinned at tick 1. A second player
 * watches from 40.
 */
final class ScenarioCreativeuse extends StageMode {
    boolean answer;
    double[] at;
    int pig = -1;
    /** {tick, x, y, z}: the client turns to the centre of that block. */
    final java.util.List<int[]> aims = new java.util.ArrayList<int[]>();

    void aim(int tick, int x, int y, int z) {
        aims.add(new int[]{tick, x, y, z});
    }

    void input(Ctx c, float side, float forward, boolean jump, boolean sneak) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
        o.writeFloat(side);
        o.writeFloat(forward);
        o.writeBoolean(jump);
        o.writeBoolean(sneak);
        PlayerInputPacket pk = new PlayerInputPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void before(Ctx c) throws Exception {
        // ChunkIo.waitUntilFinished() opens the probe's IO gate (PlayerProbe.drainIo) and leaves it open for the tick: the File IO
        // Thread then writes the queued saves while the server thread works, and the identity-hash order of the ticking set depends
        // on the machine's load (see ScenarioBoatride.before). The gate is closed again after the tick's setup, as ScenarioDims.before does.
        String gate = System.getProperty("oracle.iogate");
        beforeInner(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
    }

    void beforeInner(Ctx c) throws Exception {
        net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE.waitUntilFinished();
        if (answer) {
            at = new double[]{c.p.x, c.p.y, c.p.z};
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(at[0], at[1], at[1] + 1.62, at[2], c.p.yaw, c.p.pitch, true));
            answer = false;
        } else {
            standStill(c);
        }
        if (c.i == 1) PotionUtil.pinItemRandom(c, 194);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 14, py, pz - 14, px + 14, py + 4, pz + 14, 0);
            fill(c, px - 14, py - 1, pz - 14, px + 14, py - 1, pz + 14, 1);
            put(c, px - 2, py, pz + 3, 9, 0);
            put(c, px + 2, py, pz + 3, 11, 0);
            put(c, px - 1, py, pz + 4, 9, 0);
            put(c, px, py, pz + 4, 9, 0);
            buildPlan();
        }
        if (c.i == 3) gameMode(c, 1);
        if (c.i == 120) {
            // the pig, 3 blocks east of the player
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(90, c.world);
            m.setPositionAndAngles(px + 3.5, py, pz + 0.5, 0.0F, 0.0F);
            c.world.addEntity(m);
            pig = m.networkId;
            c.lines.add("pig i:" + c.i + " d:" + Long.toHexString(Double.doubleToRawLongBits(px + 3.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) py))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(pz + 0.5)) + " f:0");
        }
        runGives(c);
        if (c.i < 4) return;
        for (int[] a : aims) {
            if (a[0] == c.i) ScenarioBuckets.aimAt(c, a[1] + 0.5, a[2] + 0.5, a[3] + 0.5);
        }
        if (c.i == 124 || c.i == 128) interact(c, pig, 0);
        if (c.i == 128) answer = true;
        if (c.i == 130) ScenarioBow.look(c, 270.0F, 0.0F);
        if (c.i == 150) ScenarioBow.look(c, 180.0F, 0.0F);
        if (c.i == 170) input(c, 0.0F, 0.0F, false, true);
        if (c.i == 171) answer = true;
        if (c.i == 172) input(c, 0.0F, 0.0F, false, false);
        runPlan(c);
    }

    void buildPlan() {
        giveAt(2, 0, 325, 1, 0);
        giveAt(2, 1, 326, 1, 0);
        giveAt(2, 2, 327, 1, 0);
        giveAt(2, 3, 335, 1, 0);
        giveAt(2, 4, 333, 2, 0);
        giveAt(2, 5, 374, 3, 0);
        giveAt(2, 6, 398, 1, 0);
        giveAt(2, 7, 395, 2, 0);
        giveAt(2, 8, 373, 2, 16386);
        // an empty bucket takes the water, then the lava
        select(6, 0);
        aim(7, px - 2, py, pz + 3);
        useAir(8);
        aim(10, px + 2, py, pz + 3);
        useAir(12);
        // a water bucket and a lava bucket onto the floor
        select(14, 1);
        aim(15, px, py - 1, pz + 2);
        useAir(16);
        select(20, 2);
        aim(21, px + 2, py - 1, pz + 1);
        useAir(22);
        // the milk bucket is drunk
        select(26, 3);
        useAir(27);
        // boats: on water, on the floor
        select(64, 4);
        aim(65, px - 1, py, pz + 4);
        useAir(66);
        aim(70, px - 3, py - 1, pz + 1);
        useAir(72);
        // glass bottles: three uses on water, then a lone bottle
        select(76, 5);
        aim(77, px, py, pz + 4);
        useAir(78);
        useAir(82);
        useAir(86);
        giveAt(88, 5, 374, 1, 0);
        useAir(90);
        // empty maps: two uses of a stack of two, then a lone one
        select(94, 7);
        useAir(96);
        useAir(100);
        giveAt(102, 7, 395, 1, 0);
        useAir(104);
        // splash potions at the floor in front of the player
        select(108, 8);
        aim(109, px, py - 1, pz + 3);
        useAir(110);
        useAir(114);
        // the pig: a saddle, then the carrot on a stick
        giveAt(120, 0, 329, 1, 0);
        select(122, 0);
        select(126, 6);
        useAir(134);
        useAir(160);
    }
}
