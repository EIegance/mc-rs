package oracle;

/**
 * Variant "railpower" (P14, how far a powered rail's power goes): lines of twelve powered rails (west to east at z = pz+1) and of
 * activator rails (pz+3), a north-south line at x = px+6, an ascending and a descending slope of seven powered rails (pz+5, pz+7),
 * a T junction (pz+9: a powered line meeting a powered rail across it), and a detector rail with a lamp and a piston at its
 * support block (pz-2) with minecarts launched along powered rails over it. Redstone blocks replace the supports under the rails
 * at different places and come out again, so power reaches 8 rails along a line and no further; a slope's step is taken away while
 * powered. Blocks and carts are compared every tick. 200 ticks.
 */
final class ScenarioRailpower extends EdgeBase {
    void power(int on, int off, int x, int y, int z, int rest) {
        later(on, x, y, z, 152, 0);
        later(off, x, y, z, rest, 0);
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            int x0 = px - 8;
            // flat lines
            for (int k = 0; k < 12; k++) {
                put(c, x0 + k, py, pz + 1, 27, 1);
                put(c, x0 + k, py, pz + 3, 157, 1);
            }
            // north-south line
            for (int k = 0; k < 12; k++) put(c, px + 6, py, pz - 4 + k, 27, 0);
            // slopes: column i holds stone up to the rail's support
            for (int k = 0; k < 7; k++) {
                for (int y = py; y < py + k; y++) put(c, x0 + k, y, pz + 5, 1, 0);
                put(c, x0 + k, py + k, pz + 5, 27, 2);
                int h = 6 - k;
                for (int y = py; y < py + h; y++) put(c, x0 + k, y, pz + 7, 1, 0);
                put(c, x0 + k, py + h, pz + 7, 27, 3);
            }
            // the T junction
            for (int k = 0; k < 6; k++) put(c, x0 + k, py, pz + 9, 27, 1);
            put(c, px - 2, py, pz + 8, 27, 0);
            put(c, px - 2, py, pz + 9, 27, 0);
            // the detector lane: powered rails, plain rails, the detector, plain rails; a lamp and a piston at the detector's support
            for (int k = 0; k < 4; k++) put(c, x0 + k, py, pz - 2, 27, 1);
            for (int k = 4; k < 7; k++) put(c, x0 + k, py, pz - 2, 66, 1);
            put(c, px - 1, py, pz - 2, 28, 1);
            for (int k = 0; k < 5; k++) put(c, px + k, py, pz - 2, 66, 1);
            put(c, px - 1, py - 1, pz - 1, 123, 0);
            put(c, px - 1, py - 1, pz - 3, 33, 1);
            // the power
            power(10, 60, px + 3, py - 1, pz + 1, 1);
            power(90, 130, px - 3, py - 1, pz + 1, 1);
            power(150, 190, px + 3 - 11, py - 1, pz + 1, 1);
            power(12, 62, px + 3, py - 1, pz + 3, 1);
            power(95, 135, px - 2, py - 1, pz + 3, 1);
            power(14, 70, px + 6, py - 1, pz + 7, 1);
            power(100, 140, px + 6, py - 1, pz - 4, 1);
            // slopes: the top of the ascending one, the bottom of the descending one (the support blocks)
            power(16, 80, x0 + 6, py + 5, pz + 5, 1);
            power(18, 85, x0 + 6, py + 0, pz + 7, 1);
            power(105, 150, x0 + 3, py + 2, pz + 5, 1);
            // a slope's step is taken away while powered, and put back
            later(110, x0 + 4, py + 3, pz + 5, 0, 0);
            later(170, x0 + 4, py + 3, pz + 5, 1, 0);
            later(112, x0 + 2, py + 3, pz + 7, 0, 0);
            // the T junction
            power(15, 70, px - 2, py - 1, pz + 8, 1);
            power(120, 160, px - 4, py - 1, pz + 9, 1);
            // the cart's launch over the detector rail
            power(5, 100, x0, py - 1, pz - 2, 1);
        }
        if (i == 4) {
            cart(c, 0, px - 7 + 0.5, py, pz - 2 + 0.5);
            cart(c, 1, px - 3 + 0.5, py, pz + 1 + 0.5);
            cart(c, 0, px + 6 + 0.5, py, pz - 3 + 0.5);
        }
        if (i == 100) {
            cart(c, 0, px - 7 + 0.5, py, pz - 2 + 0.5);
        }
        runSched(c);
    }
}
