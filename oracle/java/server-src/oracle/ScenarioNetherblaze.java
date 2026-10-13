package oracle;

/**
 * Variant "netherblaze" (D158): blazes in the Nether, in the glass-shelled room of {@link ScenarioNetherghast}. 60 ticks after
 * the arrival two blazes appear 8 and 12 blocks from the player (the first initialized): they walk up to a distance, turn to
 * him, light up, and shoot bursts of three small fireballs (they set him on fire, and fire where they land if the block
 * beside it is air); they hover (the height offset re-rolled every 100 ticks). The client turns to the nearest blaze, throws
 * snowballs at it (3 damage to a blaze) while it is further than 3 blocks and hits it with the diamond sword when it is
 * closer; the dead ones drop blaze rods.
 */
final class ScenarioNetherblaze extends ScenarioNether {
    int[] blazes = {-1, -1};
    int slot = 0;
    int thrown = 0;

    void netherPrep(Ctx c, int nx, int nz) {
        int r = 24;
        nfill(c, nx - r - 4, 0, nz - r - 4, nx + r + 4, 35, nz + r + 4, 87);
        nfill(c, nx - r - 4, 36, nz - r - 4, nx + r + 4, 104, nz + r + 4, 20);
        nfill(c, nx - r, 40, nz - r, nx + r, 100, nz + r, 0);
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 20) {
            selectSlot(c, 1);
            slot = 1;
            nheld(c, 2, 332, 16, 0);
        }
        if (since == 60) {
            blazes[0] = nspawn(c, 61, c.p.x + offX(8.0, 0.0), c.p.y, c.p.z + offZ(8.0, 0.0), 0.0F, true, -1);
            blazes[1] = nspawn(c, 61, c.p.x + offX(12.0, -5.0), c.p.y, c.p.z + offZ(12.0, -5.0), 90.0F, false, -1);
        }
        if (since < 62) return;
        // the nearest blaze alive
        net.minecraft.entity.Entity best = null;
        double bd = 1.0e9;
        for (int id : blazes) {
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
        if (best == null) return;
        lookAt(c, best);
        int want = bd < 9.0 ? 1 : (thrown < 16 ? 2 : 1);
        if (want != slot) {
            selectSlot(c, want);
            slot = want;
            return;
        }
        if (slot == 1) {
            if (bd < 16.0 && since % 5 == 0) interact(c, best.networkId, 1);
        } else if (since % 4 == 0 && bd < 400.0) {
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 332, 1, 0, 0.0F, 0.0F, 0.0F));
            thrown++;
        }
    }
}
