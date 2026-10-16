package oracle;

/**
 * Variant "pistplayer" (P14, a piston pushing the player): the player (survival) stands still while pistons around his cell push him
 * (east, north and up pistons, sticky and normal, switched by redstone blocks in 1 to 7 tick pulses), with a stone ceiling two blocks
 * over his head in the second half (the piston lifts him into it: suffocation) and a stone wall behind him (squeezed). The player's
 * state ({@code pstate}, from the probe's own record, compared by the test), the blocks and the packets are compared every tick.
 * 260 ticks.
 */
final class ScenarioPistplayer extends EdgeBase {
    int fx, fy, fz;

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            fx = net.minecraft.util.math.MathHelper.floor(c.p.x);
            fy = net.minecraft.util.math.MathHelper.floor(c.p.y);
            fz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            put(c, fx + 1, fy, fz, 33, 4);
            put(c, fx, fy, fz + 1, 29, 2);
            put(c, fx, fy - 1, fz, 33, 1);
            put(c, fx - 1, fy + 1, fz, 29, 5);
            for (int t = 8; t < 240; t += 11) {
                later(t, fx + 2, fy, fz, 152, 0);
                later(t + 1 + (t / 11) % 5, fx + 2, fy, fz, 0, 0);
            }
            for (int t = 12; t < 240; t += 9) {
                later(t, fx, fy, fz + 2, 152, 0);
                later(t + 2 + (t / 9) % 4, fx, fy, fz + 2, 0, 0);
            }
            for (int t = 20; t < 240; t += 14) {
                later(t, fx + 1, fy - 1, fz, 152, 0);
                later(t + 3 + (t / 14) % 4, fx + 1, fy - 1, fz, 1, 0);
            }
            for (int t = 16; t < 240; t += 13) {
                later(t, fx - 1, fy + 2, fz, 152, 0);
                later(t + 1 + (t / 13) % 3, fx - 1, fy + 2, fz, 0, 0);
            }
            // the second half: a ceiling two over his head and a wall behind him
            for (int x = fx - 1; x <= fx + 1; x++) {
                for (int z = fz - 1; z <= fz + 1; z++) later(130, x, fy + 3, z, 1, 0);
            }
            later(150, fx, fy, fz - 1, 1, 0);
            later(150, fx, fy + 1, fz - 1, 1, 0);
        }
        runSched(c);
    }
}
