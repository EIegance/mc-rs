package oracle;

/**
 * Variant "netherwither" (D158): wither skeletons. In the glass-shelled room of {@link ScenarioNetherghast} (the Nether, so
 * {@code SkeletonEntity.initialize} makes four in five of them wither skeletons: type 1, a stone sword, 0.72 x 2.34, immune to
 * fire) skeletons are made, initialized, 2.5 blocks from the player at 60 and 100 ticks after the arrival. They walk
 * up and hit him: the hit adds the wither effect (200 ticks, 1 damage every 40). The client does not fight back before 125; then he turns to the nearest one and
 * hits it every fifth tick while it is within 4 blocks; the dead ones drop coal (or arrows) and bones.
 */
final class ScenarioNetherwither extends ScenarioNether {
    int[] skeletons = {-1, -1};

    void netherPrep(Ctx c, int nx, int nz) {
        int r = 24;
        nfill(c, nx - r - 4, 0, nz - r - 4, nx + r + 4, 35, nz + r + 4, 87);
        nfill(c, nx - r - 4, 36, nz - r - 4, nx + r + 4, 104, nz + r + 4, 20);
        nfill(c, nx - r, 40, nz - r, nx + r, 100, nz + r, 0);
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 20) selectSlot(c, 1);
        int k = (since - 60) / 40;
        if (since >= 60 && (since - 60) % 40 == 0 && k < skeletons.length) {
            skeletons[k] = nspawn(c, 51, c.p.x + offX(2.5, (k % 2 == 0 ? 1.0 : -1.0) * k * 0.5), c.p.y, c.p.z + offZ(2.5, (k % 2 == 0 ? 1.0 : -1.0) * k * 0.5), 0.0F, true, -1);
        }
        net.minecraft.entity.Entity best = null;
        double bd = 1.0e9;
        for (int id : skeletons) {
            if (id < 0) continue;
            net.minecraft.entity.Entity g = nentity(c, id);
            if (g == null || g.removed || ((net.minecraft.entity.living.LivingEntity) g).getHealth() <= 0.0F) continue;
            double dx = g.x - c.p.x, dy = g.y - c.p.y, dz = g.z - c.p.z;
            double dd = dx * dx + dy * dy + dz * dz;
            if (dd < bd) {
                bd = dd;
                best = g;
            }
        }
        if (best == null || since < 125) return;
        lookAt(c, best);
        if (bd < 16.0 && since % 5 == 0) interact(c, best.networkId, 1);
    }
}
