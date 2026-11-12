package oracle;

/**
 * Variant "boatlily" (parity read audit, suspect 1): do boats collide with lily pads? {@code LilyPadBlock.addCollisions} skips a
 * {@code BoatEntity} mover (the boat breaks the pad itself in {@code BoatEntity.tick}). Three still-water channels (3 wide, 1 deep,
 * stone rims and an end wall, x px+1..px+8, rows cz-1..cz+1 for cz = pz-2, pz+3, pz+8) hold one empty boat each, put at tick 5 at
 * px+2.0 and given a velocity along +x at 6; lily pads lie on the water in the boats' way ({@link #pads}). The blocks of the box and
 * every entity's state are compared every tick ({@link EdgeBase}). Variants: boatlily2 (other speeds and pad positions),
 * boatlily3 (a boat the player rides and drives forward into two pads).
 */
class ScenarioBoatlily extends EdgeBase {
    static final int[] LANE_Z = {-2, 3, 8};
    final int[] ids = new int[3];

    /** Speed along +x per lane. */
    double[] speeds() {
        return new double[]{0.3, 0.1, 0.3};
    }

    /** {dx from px, dz from the lane's centre} per pad, per lane. */
    int[][][] pads() {
        return new int[][][]{{{4, 0}}, {{4, 0}, {6, 0}}, {{4, 1}}};
    }

    boolean secondPlayer() {
        return false;
    }

    /** Rims, wall and water of one channel (rows cz-1..cz+1), then the pads. */
    void channel(Ctx c, int cz, int[][] pads) {
        for (int x = px + 1; x <= px + 8; x++) {
            cartPut(c, x, py, cz - 2, 1, 0, 3);
            cartPut(c, x, py, cz + 2, 1, 0, 3);
        }
        for (int z = cz - 2; z <= cz + 2; z++) {
            for (int y = py; y <= py + 2; y++) cartPut(c, px + 9, y, z, 1, 0, 3);
        }
        for (int x = px + 1; x <= px + 8; x++) {
            for (int z = cz - 1; z <= cz + 1; z++) cartPut(c, x, py, z, 9, 0, 3);
        }
        for (int[] p : pads) cartPut(c, px + p[0], py + 1, cz + p[1], 111, 0, 3);
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) stage(c);
        if (i == 3) {
            int[][][] pads = pads();
            for (int k = 0; k < LANE_Z.length; k++) channel(c, pz + LANE_Z[k], pads[k]);
        }
        if (i == 5) {
            double[] v = speeds();
            for (int k = 0; k < LANE_Z.length; k++) {
                double bx = px + 2.0, by = py + 1.0, bz = pz + LANE_Z[k] + 0.5;
                net.minecraft.entity.vehicle.BoatEntity b = new net.minecraft.entity.vehicle.BoatEntity(c.world, bx, by, bz);
                c.world.addEntity(b);
                c.lines.add("eboat i:" + c.i + " d:" + hex(bx) + " d:" + hex(by) + " d:" + hex(bz));
                ids[k] = b.networkId;
            }
        }
        // (the stage driver replays `cartvel` before `eboat` of the same tick: the velocity comes one tick later)
        if (i == 6) {
            double[] v = speeds();
            for (int k = 0; k < LANE_Z.length; k++) velocity(c, ids[k], v[k], 0.0, 0.0);
        }
        runSched(c);
    }
}

final class ScenarioBoatlily2 extends ScenarioBoatlily {
    double[] speeds() {
        return new double[]{0.5, 0.2, 0.3};
    }

    int[][][] pads() {
        return new int[][][]{{{4, 0}, {5, 0}}, {{4, -1}}, {{4, 1}, {4, -1}}};
    }
}

/** Variant "boatlily3": the player rides the boat of a channel centred on pz and pushes forward into pads at px+5 and px+7. */
final class ScenarioBoatlily3 extends EdgeBase {
    boolean answer;
    int boatNid = -1;

    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        if (c.i == 1) box(c);
        if (c.i >= 2) cdelta(c);
        if (answer) {
            answerTeleport(c);
            answer = false;
        } else {
            standStill(c);
        }
        int i = c.i;
        if (i == 2) stage(c);
        if (i == 3) {
            int cz = pz;
            for (int x = px + 1; x <= px + 8; x++) {
                cartPut(c, x, py, cz - 2, 1, 0, 3);
                cartPut(c, x, py, cz + 2, 1, 0, 3);
            }
            for (int z = cz - 2; z <= cz + 2; z++) {
                for (int y = py; y <= py + 2; y++) cartPut(c, px + 9, y, z, 1, 0, 3);
            }
            for (int x = px + 1; x <= px + 8; x++) {
                for (int z = cz - 1; z <= cz + 1; z++) cartPut(c, x, py, z, 9, 0, 3);
            }
            cartPut(c, px + 5, py + 1, cz, 111, 0, 3);
            cartPut(c, px + 7, py + 1, cz, 111, 0, 3);
        }
        if (i == 5) boat(c, px + 2.5, py + 1.0, pz + 0.5);
        if (i == 7) {
            boatNid = lastBoatId(c);
            if (boatNid >= 0) {
                interact(c, boatNid, 0);
                answer = true;
            }
        }
        if (i >= 9 && i < 45) input(c, 0.0F, 1.0F, false, false);
        runSched(c);
    }
}
