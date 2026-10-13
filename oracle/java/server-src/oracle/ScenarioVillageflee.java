package oracle;

/**
 * Variant "villageflee" (D150): {@link ScenarioVillagenight} (so the zombie does not burn) with a zombie in a fence pen
 * a few blocks from the villagers: they see it through the fence, flee from it (faster when it is near), the zombie
 * targets them but cannot get out. Recorded: {@code zom i:tick d:x d:y d:z f:yaw} the zombie placed (at 3).
 */
final class ScenarioVillageflee extends ScenarioVillage {
    long timeOfDay() {
        return 12600L;
    }

    double[][] spots() {
        return new double[][]{{px + 6.5, pz + 5.5}, {px + 13.5, pz - 4.5}, {px + 14.5, pz + 5.5}};
    }

    int zmax() {
        return 14;
    }

    void extra(Ctx c) throws Exception {
        if (c.i == 2) {
            // a ring of fence around 3 x 3 free cells
            fill(c, px + 7, py, pz + 8, px + 11, py, pz + 12, 85, 0);
            fill(c, px + 8, py, pz + 9, px + 10, py, pz + 11, 0, 0);
        }
        if (c.i == 3) {
            double x = px + 9.5, z = pz + 10.5;
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(54, c.world);
            m.setPositionAndAngles(x, py, z, 180.0F, 0.0F);
            c.world.addEntity(m);
            c.lines.add("zom i:" + c.i + " d:" + Long.toHexString(Double.doubleToRawLongBits(x)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) py))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(z)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(180.0F)));
        }
    }
}
