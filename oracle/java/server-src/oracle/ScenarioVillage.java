package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "village" (D150): villagers in a village the probe builds beside the player. A stone platform (cleared above)
 * east of the player carries five planks huts in a row, each with a wooden door in its north and south walls; six
 * villagers of every profession stand on the platform. The villagers find the doors (every 70 to 120 ticks each marks
 * its position, the collection scans around it), the village forms, they wander, open and close doors, look at each
 * other and at the players, play (children), mate when the village has enough doors.
 * Records ({@code wfill i:tick i:x0 i:y0 i:z0 i:x1 i:y1 i:z1 i:id i:meta} in order, flags 2; {@code vil i:tick i:profession
 * d:x d:y d:z f:yaw} the villagers placed; {@code villages i:tick i:count (i:cx i:cy i:cz i:radius i:doors i:pop)*} the village
 * collection before the tick). A second player joins at 40.
 */
class ScenarioVillage extends Scenario {
    int px, py, pz;
    long timeOfDay() {
        return -1;
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta);
    }

    void villages(Ctx c) {
        StringBuilder sb = new StringBuilder("villages i:" + c.i);
        java.util.List<?> vs = c.world.villages.getVillages();
        sb.append(" i:").append(vs.size());
        for (Object o : vs) {
            net.minecraft.world.village.Village v = (net.minecraft.world.village.Village) o;
            sb.append(" i:").append(v.getCenter().x).append(" i:").append(v.getCenter().y).append(" i:").append(v.getCenter().z)
                    .append(" i:").append(v.getRadius()).append(" i:").append(v.getDoorCount()).append(" i:").append(v.getPopulationSize());
        }
        c.lines.add(sb.toString());
    }

    int[] profs = {0, 1, 2, 3, 4, 0, 1, 0};

    int huts() {
        return 5;
    }

    int spacing() {
        return 7;
    }

    int rows() {
        return 1;
    }

    int zmin() {
        return -8;
    }

    int zmax() {
        return 8;
    }

    /** Anything more a variant does at this iteration (after the village is built / the villagers placed). */
    void extra(Ctx c) throws Exception {
    }

    /** The villagers' spots (x, z), in order. */
    double[][] spots() {
        return new double[][]{{px + 6.5, pz + 5.5}, {px + 13.5, pz - 4.5}, {px + 20.5, pz + 5.5}, {px + 27.5, pz - 4.5}, {px + 34.5, pz + 5.5}, {px + 9.5, pz + 7.5}};
    }

    void before(Ctx c) throws Exception {
        villages(c);
        standStill(c);
        if (c.i == 1 && timeOfDay() >= 0) c.world.getData().setTimeOfDay(timeOfDay());
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // the platform and the room above it
            fill(c, px + 2, py, pz + zmin(), px + spacing() * huts() + 7, py + 7, pz + zmax(), 0, 0);
            fill(c, px + 2, py - 1, pz + zmin(), px + spacing() * huts() + 7, py - 1, pz + zmax(), 1, 0);
            for (int row = 0; row < rows(); row++) for (int k = 0; k < huts(); k++) {
                int hx = px + 4 + spacing() * k, hz = pz - 2 - 10 * row;
                fill(c, hx, py, hz, hx + 4, py + 2, hz + 4, 5, 0);
                fill(c, hx + 1, py, hz + 1, hx + 3, py + 2, hz + 3, 0, 0);
                fill(c, hx, py + 3, hz, hx + 4, py + 3, hz + 4, 5, 0);
                // the doors (lower half facing 1, upper half 8)
                fill(c, hx + 2, py, hz, hx + 2, py, hz, 64, 1);
                fill(c, hx + 2, py + 1, hz, hx + 2, py + 1, hz, 64, 8);
                fill(c, hx + 2, py, hz + 4, hx + 2, py, hz + 4, 64, 1);
                fill(c, hx + 2, py + 1, hz + 4, hx + 2, py + 1, hz + 4, 64, 8);
            }
        }
        if (c.i == 3) {
            double[][] at = spots();
            for (int k = 0; k < at.length; k++) {
                net.minecraft.entity.living.mob.passive.VillagerEntity v = (net.minecraft.entity.living.mob.passive.VillagerEntity) net.minecraft.entity.Entities.create(120, c.world);
                v.setProfession(profs[k]);
                float yaw = 60.0F * k;
                v.setPositionAndAngles(at[k][0], py, at[k][1], yaw, 0.0F);
                c.world.addEntity(v);
                c.lines.add("vil i:" + c.i + " i:" + profs[k] + " d:" + Long.toHexString(Double.doubleToRawLongBits(at[k][0])) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) py))
                        + " d:" + Long.toHexString(Double.doubleToRawLongBits(at[k][1])) + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)));
            }
        }
        extra(c);
    }
}
