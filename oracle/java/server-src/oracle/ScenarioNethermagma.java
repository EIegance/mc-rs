package oracle;

/**
 * Variant "nethermagma" (D158): magma cubes in the Nether. After the portal journey of {@link ScenarioNether} the Nether
 * around the arrival is a flat netherrack floor under a tall room of air (a platform, so the cubes have room to jump). 60
 * ticks after the arrival (the client has walked 10 blocks away from the portal) a magma cube of size 4, one of size 2 and one of size 1 are made 2 to 3 blocks from the player (not
 * initialized), who then holds a diamond sword; from 6 ticks later he hits the nearest magma cube within reach every fifth
 * tick: the cubes jump, look at him, hit him when they touch him, and the big ones split when they die.
 */
final class ScenarioNethermagma extends ScenarioNether {
    ScenarioNethermagma() {
        walkTicks = 40;
    }

    void netherPrep(Ctx c, int nx, int nz) {
        nfill(c, nx - 24, 0, nz - 24, nx + 24, 39, nz + 24, 87);
        nfill(c, nx - 24, 40, nz - 24, nx + 24, 100, nz + 24, 0);
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 60) {
            nspawn(c, 62, c.p.x + offX(2.2, 0.5), c.p.y, c.p.z + offZ(2.2, 0.5), 0.0F, false, 4);
            nspawn(c, 62, c.p.x + offX(2.5, -2.0), c.p.y, c.p.z + offZ(2.5, -2.0), 90.0F, false, 2);
            nspawn(c, 62, c.p.x + offX(3.5, 1.0), c.p.y, c.p.z + offZ(3.5, 1.0), 180.0F, false, 1);
            selectSlot(c, 1);
        }
        if (since >= 66 && since % 5 == 1) {
            net.minecraft.entity.Entity best = null;
            double bd = 20.0;
            for (Object o : c.server.worlds[1].entities) {
                if (!(o instanceof net.minecraft.entity.living.mob.monster.MagmaCubeEntity)) continue;
                net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
                if (e.removed || ((net.minecraft.entity.living.LivingEntity) e).getHealth() <= 0.0F) continue;
                double dx = e.x - c.p.x, dy = e.y - c.p.y, dz = e.z - c.p.z;
                double dd = dx * dx + dy * dy + dz * dz;
                if (dd < bd) {
                    bd = dd;
                    best = e;
                }
            }
            if (best != null) interact(c, best.networkId, 1);
        }
    }
}
