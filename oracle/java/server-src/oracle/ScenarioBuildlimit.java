package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "buildlimit" (S4, suites worldbuildlimit with {@code max-build-height=128} and worldbuildlimit2 with 100, which becomes 96):
 * {@code MinecraftServer.getWorldHeight()} bounds what the packet handlers allow. {@code handlePlayerHandAction} ignores a dig packet
 * (actions 0 to 2) at {@code y >= height}; {@code handlePlayerUse} lets a click through when {@code y < height - 1}, or {@code y < height}
 * on a face other than the top, and otherwise answers with the red chat line "build.tooHigh" (the height as its argument) and the block updates.
 *
 * <p>The player is teleported (recorded as {@code ptp}) to the top of a stone platform at {@code height - 2} (it answers with its position
 * the next tick; the platform's size and the height as {@code wheight i:height}), and with stone in hand clicks the platform's top (a stone
 * at {@code height - 1}), that stone's top (too high), its side (allowed), a block at {@code height} on the top and on a side face (too high),
 * and digs the stone (allowed) and the air at {@code height} (ignored: start, finish and cancel) while the second player (joined at 40)
 * stands below and sees the dig progress.
 */
final class ScenarioBuildlimit extends StageMode {
    void ptp(Ctx c, double x, double y, double z) {
        c.p.networkHandler.teleport(x, y, z, c.p.yaw, c.p.pitch);
        c.lines.add("ptp i:" + c.i + " d:" + Long.toHexString(Double.doubleToRawLongBits(x)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(y)) + " d:"
                + Long.toHexString(Double.doubleToRawLongBits(z)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(c.p.yaw)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(c.p.pitch)));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 4) {
            PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        if (i == 1) PotionUtil.pinItemRandom(c, 304);
        int h = c.server.getWorldHeight();
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            pz = MathHelper.floor(c.p.z);
            py = h - 1;
            c.lines.add("wheight i:" + h);
            fill(c, px - 4, py - 1, pz - 4, px + 4, py - 1, pz + 4, 1);
            fill(c, px - 4, py, pz - 4, px + 4, py + 3, pz + 4, 0);
            give(c, 0, 1, 40, 0);
            // the clicks and digs
            click(10, px + 1, py - 1, pz, 1);
            click(12, px + 1, py, pz, 1);
            click(14, px + 1, py, pz, 3);
            click(16, px + 2, py + 1, pz, 1);
            click(18, px + 2, py + 1, pz, 3);
            click(19, px + 3, py + 1, pz, 5);
            click(20, px + 1, py - 1, pz, 5);
            // (the second player joins at 40: the progress packets of a dig start go to it)
            at(45, 0, px + 1, py, pz);
            at(48, 2, px + 1, py, pz);
            at(50, 0, px + 1, py + 1, pz);
            at(52, 2, px + 1, py + 1, pz);
            at(54, 1, px + 1, py + 1, pz);
            at(56, 0, px, py + 1, pz + 1);
            at(58, 1, px, py + 1, pz + 1);
        }
        if (i == 3) ptp(c, px + 0.5, py, pz + 0.5);
        runPlan(c);
    }
}
