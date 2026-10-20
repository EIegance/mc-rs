package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "np7endrain" (NP7, T10b): the rest of the move of a burning mob that crossed an end portal block IN the End, run in the overworld (the
 * other way of {@link ScenarioNp7endtail}), in the rain, with a second player in the overworld who hears it. The {@link ScenarioEndenter} journey
 * keeps the first player in the End (invulnerable, on the platform), which keeps the End's chunks around it ticking; the overworld rains from tick
 * 2 (the rain strength grows 0.01 a tick: over 0.2 from tick 22); the second player joins at 40 (the spawn, where the first one started) and
 * stands. In the End, a patch of end portal blocks over an obsidian floor in the air, one block above the overworld's ground (y = py + 1), at 1/8 of
 * the overworld coordinates a few blocks from the second player; three cows that burn ({@code setOnFireFor(10)}) are dropped into it at 60, 66 and 72
 * from 6.1 above the portal layer: a burning cow hurts itself in its first tick, and a second hurt of that size is refused for ten ticks, so they
 * reach the portal block in their 14th tick, when the hurt of the fire block that A, B and C meet in the overworld would be taken.
 * A mob that touches the portal block in the End goes to the overworld ({@code Entity.changeDimension(1)} with {@code dimension == 1}); the
 * object that did it is left at its coordinates times 8, in the overworld, 4.5, 8.5 and 12.5 blocks east and 4.5 south of the spawn on a stone
 * floor made for it, and the rest of its move runs there: {@code isInWaterOrRain} (the feet or the head in the rain), the fire source check
 * ({@code takeFireDamage(1)}) and the fizz of a burning mob that is wet.
 * <ul>
 * <li>cow A: its column is open to the sky: the rain falls on its feet and on its head;</li>
 * <li>cow B: its column has a half slab in the cell its feet are in: the rain falls on its head only;</li>
 * <li>cow C: a fire block in the cell its feet are in.</li>
 * </ul>
 * Records: {@code endforce i:tick} ({@code EndPortalBlock.forcePlace} set, so that the End keeps its end portal blocks), {@code xmobfire i:tick i:kind d:x d:y d:z f:yaw i:fireSeconds} (a mob made in the End on fire), {@code xsetb}, {@code setb}, {@code wweather
 * i:tick i:raining i:rainTime}, {@code invul}; the second player's packets as {@code clientpkt2} / {@code sent2}. 100 ticks.
 */
final class ScenarioNp7endrain extends ScenarioEndenter {
    @Override
    boolean secondPlayer() {
        return true;
    }

    void xmobFire(Ctx c, double x, double y, double z, int seconds) {
        ServerWorld xw = c.server.worlds[2];
        Entity e = net.minecraft.entity.Entities.create(92, xw);
        e.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
        e.setOnFireFor(seconds);
        xw.addEntity(e);
        c.lines.add("xmobfire i:" + c.i + " i:92 d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(90.0F) + " i:" + seconds);
    }

    void script(Ctx c) throws Exception {
        int i = c.i;
        // the second player confirms the teleport of its login at 41 and stands from 42
        if (i == 41) {
            net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i >= 42) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
        }
        if (i == 1) {
            // the static flag the dragon sets while it makes the exit portal: an end portal block put in the End stays (else its
            // {@code onAdded} removes it outside the overworld)
            net.minecraft.block.EndPortalBlock.forcePlace = true;
            c.lines.add("endforce i:" + i);
        }
        if (i == 2) {
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:" + i + " i:1 i:100000");
        }
        super.script(c);
    }

    void endTick(Ctx c, int since) throws Exception {
        int i = c.i;
        // the End's floor level: one above the overworld's, so that the old cows stand where the second player's ground is
        int y = py + 1;
        double ax = (px + 4.5) / 8.0, bx = (px + 8.5) / 8.0, cx = (px + 12.5) / 8.0, z = (pz + 4.5) / 8.0;
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + i);
        }
        if (since == 2) {
            int x0 = MathHelper.floor(ax) - 2, x1 = MathHelper.floor(cx) + 2, z0 = MathHelper.floor(z) - 2, z1 = MathHelper.floor(z) + 2;
            for (int x = x0; x <= x1; x++)
                for (int zz = z0; zz <= z1; zz++) {
                    xsetb(c, x, y - 2, zz, 49, 0, 2);
                    for (int yy = y; yy <= y + 4; yy++) xsetb(c, x, yy, zz, 0, 0, 2);
                    boolean inner = x > x0 && x < x1 && zz > z0 && zz < z1;
                    xsetb(c, x, y - 1, zz, inner ? 119 : 49, 0, 2);
                }
            // the overworld: a stone floor level with the ground under the three columns, air over it, the slab of cow B
            for (int x = px + 3; x <= px + 14; x++)
                for (int zz = pz + 3; zz <= pz + 6; zz++) {
                    setb(c, x, py - 1, zz, 1, 0, 2);
                    for (int yy = py; yy <= py + 8; yy++) setb(c, x, yy, zz, 0, 0, 2);
                }
            setb(c, px + 8, py, pz + 4, 44, 0, 2);
        }
        if (i == 60) xmobFire(c, ax, y + 6.1, z, 10);
        if (i == 66) xmobFire(c, bx, y + 6.1, z, 10);
        // the fire block of cow C, a tick before
        if (i == 71) setb(c, px + 12, py, pz + 4, 51, 0, 2);
        if (i == 72) xmobFire(c, cx, y + 6.1, z, 10);
    }
}
