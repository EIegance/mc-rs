package oracle;

import net.minecraft.entity.ItemEntity;
import net.minecraft.item.ItemStack;

/**
 * Variant "nethertransfer" (D158): non-player entities through a nether portal. The player makes the journey of
 * {@link ScenarioNether} and stands in the Nether, away from the portal; the overworld has no player but its portal is lit. 40
 * ticks after the arrival an item (three cobblestone) is made inside the overworld portal, 20 ticks later a pig: each touches the
 * portal in its first tick and changes dimension in the next ({@code Entity.changeDimension}: the old object is added to the
 * Nether where its chunk is loaded, placed by the {@code PortalForcer} at the Nether portal, a copy made from its NBT is
 * added, the old one removed in the next pass; their trackers announce all three to the player), then stands in the Nether
 * portal with the portal cooldown of 900 ticks (which renews while it touches the portal). Recorded in the overworld as {@code
 * oitem i:tick d:x d:y d:z i:id i:count i:damage} and {@code omob i:tick i:kind d:x d:y d:z f:yaw i:init}.
 */
final class ScenarioNethertransfer extends ScenarioNether {
    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 30) {
            // a floor under the player (else he is kicked for floating after 80 ticks)
            int bx = net.minecraft.util.math.MathHelper.floor(c.p.x), by = net.minecraft.util.math.MathHelper.floor(c.p.y), bz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            nfill(c, bx - 2, by - 1, bz - 2, bx + 2, by - 1, bz + 2, 87);
        }
        if (since == 40) {
            double x = cx + 0.5, y = py + 0.1, z = cz + 0.5;
            ItemEntity item = new ItemEntity(c.world, x, y, z, new ItemStack(4, 3, 0));
            c.world.addEntity(item);
            c.lines.add("oitem i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:4 i:3 i:0");
        }
        if (since == 60) {
            double x = cx + 1.5, y = py, z = cz + 0.5;
            net.minecraft.entity.living.mob.MobEntity pig = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(90, c.world);
            pig.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
            c.world.addEntity(pig);
            c.lines.add("omob i:" + c.i + " i:90 d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + Integer.toHexString(Float.floatToRawIntBits(90.0F)) + " i:0");
        }
    }
}
