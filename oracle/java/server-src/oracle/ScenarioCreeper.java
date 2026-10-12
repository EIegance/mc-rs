package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "creeper" (D122): creepers target the player, swell and explode. At night creeper A is placed about 6 blocks
 * north-west of the player (the first spot level with the player's feet, else the first spot at its own surface height),
 * recorded as {@code mob i:50 d:x d:y d:z f:yaw i:tick}; it targets the player (nearest of the two once the second joins at
 * 40), walks up to it, and within 3 blocks the ignite goal swells it (fuse direction 1, the {@code random.fuse} hiss) until
 * it explodes after 30 ticks: the player takes explosion damage and knockback (the ExplosionPacket carries its own velocity
 * change), the blocks around are destroyed and dropped (mobGriefing). The hole under the player makes the server kick it
 * for flying 80 ticks later (143: the standing client claims to be on the ground). Creeper B is placed about 8 blocks to
 * the south-west at 70 (after the first explosion; the second player stands 6 blocks east of the first, the farther target); the player has the iron sword and swings at it at 90, 100, ..., 140
 * (refused by the server when out of reach): hitting a creeper does not stop its fuse; if it dies first, gunpowder drops.
 */
final class ScenarioCreeper extends Scenario {
    int creeperB = -1;

    int spawn(Ctx c, int[][] spots) {
        int px = MathHelper.floor(c.p.x);
        int py = MathHelper.floor(c.p.y);
        int pz = MathHelper.floor(c.p.z);
        int bx = px + spots[0][0], by = c.world.getSurfaceHeight(px + spots[0][0], pz + spots[0][1]), bz = pz + spots[0][1];
        for (int[] o : spots) {
            if (c.world.getSurfaceHeight(px + o[0], pz + o[1]) != py) continue;
            bx = px + o[0];
            by = py;
            bz = pz + o[1];
            break;
        }
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(50, c.world);
        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("mob i:50 d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) by))
                + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)) + " i:" + c.i);
        return m.networkId;
    }

    /** Spots west of the player on rings from radius 8 down to 5 (dz from -r to r), the south first. */
    static int[][] ring(int r0, int r1, int dir) {
        java.util.List<int[]> l = new java.util.ArrayList<int[]>();
        for (int r = 8; r >= 5; r--) for (int dz = r; dz >= -r; dz--) l.add(new int[]{-r, dz});
        return l.toArray(new int[0][]);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) {
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            spawn(c, new int[][]{{-6, -1}, {-5, -3}, {-6, -2}, {-4, -4}, {-5, -2}, {-6, 0}, {-3, -5}, {-6, -3}, {-5, -1}, {-4, -5}});
        }
        if (c.i == 70) {
            creeperB = spawn(c, ring(-8, 6, 1));
        }
        if (c.i >= 90 && c.i <= 140 && c.i % 10 == 0) interact(c, creeperB, 1);
    }
}
