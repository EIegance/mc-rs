package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "creeperwall" (D122): the ignite goal's guards and the revenge target. One player with an iron sword at night.
 * Creeper C is placed about 6 blocks west (the first level spot) and walks up to the player; at 45 the player is boxed in
 * stone: the creeper loses sight, so its fuse (swelling since it came within 3 blocks) burns down (fuse direction -1)
 * and after 60 ticks without sight it drops its target. Creeper B stands 2 blocks south behind a 3 x 3 stone wall one
 * block from the player (no sight: it never targets the player on its own) and is hit at 60 (revenge: the target without
 * sight). At 100 the box is removed; the creepers (re)acquire the player and swell; at 112 and 121 the client steps up 5 and 4 blocks
 * into the air (the creeper is then 5.7 and 9.8 blocks away) (the ignite goal gives up beyond 7 blocks); they swell again and explode. Blocks set at an iteration are
 * recorded as {@code wfill i:tick i:x0 i:y0 i:z0 i:x1 i:y1 i:z1 i:id} (flags 2), in order, the creepers as
 * {@code mob i:50 d:x d:y d:z f:yaw i:tick}.
 */
final class ScenarioCreeperwall extends Scenario {
    int creeperB = -1, creeperC = -1;
    int px, py, pz;

    boolean secondPlayer() {
        return false;
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    int spawn(Ctx c, int bx, int by, int bz) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(50, c.world);
        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("mob i:50 d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)) + " i:" + c.i);
        return m.networkId;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) {
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // C: the first spot level with the player to the west
            int[][] spots = {{-6, -1}, {-5, -3}, {-6, -2}, {-4, -4}, {-5, -2}, {-6, 0}, {-3, -5}, {-6, -3}, {-5, -1}, {-4, -5}};
            for (int[] o : spots) {
                if (c.world.getSurfaceHeight(px + o[0], pz + o[1]) != py) continue;
                creeperC = spawn(c, px + o[0], py, pz + o[1]);
                break;
            }
            // B: two blocks south, on its surface, behind a 3 x 3 wall one block from the player
            int by = c.world.getSurfaceHeight(px, pz + 2);
            fill(c, px - 1, Math.min(py, by), pz + 1, px + 1, Math.max(py, by) + 2, pz + 1, 1);
            creeperB = spawn(c, px, by, pz + 2);
        }
        if (c.i == 45) {
            // the player boxed in: stone all around, the two cells it stands in left open
            fill(c, px - 1, py - 1, pz - 1, px + 1, py + 2, pz - 1, 1);
            fill(c, px - 1, py - 1, pz + 1, px + 1, py + 2, pz + 1, 1);
            fill(c, px - 1, py - 1, pz, px - 1, py + 2, pz, 1);
            fill(c, px + 1, py - 1, pz, px + 1, py + 2, pz, 1);
            fill(c, px, py + 2, pz, px, py + 2, pz, 1);
        }
        if (c.i == 60) interact(c, creeperB, 1);
        if (c.i == 100) fill(c, px - 1, py, pz - 1, px + 1, py + 2, pz + 1, 0);
        // the client moves up into the air (the server accepts it): 5 blocks above where it stood (the creeper is then
        // 5.7 blocks away, within the ignite goal's 7: it keeps swelling), then 9 blocks (farther than 7: the fuse
        // burns down); at 150 it steps back down to the ground
        if (c.i == 112) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y + 5.0, c.p.y + 6.62, c.p.z, c.p.yaw, c.p.pitch, true));
        if (c.i == 121) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y + 4.0, c.p.y + 5.62, c.p.z, c.p.yaw, c.p.pitch, true));
        // and back down to where it stood: the creepers come within 3 blocks again, swell and explode (hurting each other)
        if (c.i == 150) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, py, py + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
    }
}
