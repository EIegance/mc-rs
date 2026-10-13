package oracle;

/**
 * Variant "nethertransfer2" (D158): a mob through a nether portal the other way. The player makes the journey of
 * {@link ScenarioNether}; 8 ticks after the arrival (he still stands in the Nether portal) a pig is made where he stands, and
 * 30 ticks later a chicken: each touches the portal in its first tick and changes dimension in the next - into the overworld, whose
 * lit portal is found 8 times further out (the {@code PortalForcer} looks over 17 x 17 chunks there), where the old object is
 * added too (its chunk is loaded) and a copy made from its NBT stays. The overworld has no player; both of its entities are
 * compared ({@code estate}) as the Nether's are ({@code nestate}). Recorded as {@code nmob}.
 */
final class ScenarioNethertransfer2 extends ScenarioNether {
    double ax, ay, az;

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 30) {
            // a floor under the player (else he is kicked for floating after 80 ticks)
            int bx = net.minecraft.util.math.MathHelper.floor(c.p.x), by = net.minecraft.util.math.MathHelper.floor(c.p.y), bz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            nfill(c, bx - 1, by - 1, bz - 1, bx + 1, by - 1, bz + 1, 87);
        }
        if (since == 8) {
            ax = c.p.x;
            ay = c.p.y;
            az = c.p.z;
            nspawn(c, 90, ax, ay, az, 0.0F, false, -1);
        }
        // (the player has walked on by then: the chicken is made where the pig was)
        if (since == 38) nspawn(c, 93, ax, ay, az, 90.0F, false, -1);
    }
}
