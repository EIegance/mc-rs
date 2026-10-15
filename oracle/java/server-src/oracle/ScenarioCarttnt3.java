package oracle;

/**
 * Variant "carttnt3" (D230, TNT minecarts that go off by themselves): behind a stone wall south of the player a TNT
 * minecart on powered rails runs from a stone block into a buffer at full speed and goes off at once (horizontal
 * collision with a squared speed past 0.01); at 50 a TNT minecart on a raised line of powered rails north of the player
 * runs off its end and falls five blocks onto dirt: it goes off on landing (a fall of 3 or more). The carts are made by
 * the probe ({@code cart} records). 120 ticks; a second player joins at 40.
 */
final class ScenarioCarttnt3 extends CartBase {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            fill(c, px - 10, py, pz - 12, px + 10, py + 9, pz - 5, 0);
            fill(c, px - 8, py - 1, pz - 12, px + 8, py - 1, pz + 9, 3);
            // the wall, and the powered rails behind it with a buffer at the east end
            fill(c, px - 7, py, pz + 3, px + 7, py + 3, pz + 3, 1);
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py, pz + 5, 27, 1);
            put(c, px - 4, py, pz + 5, 1, 0);
            put(c, px + 4, py, pz + 5, 1, 0);
            // the raised line north: stone pillar five high, rails on top, a stone block at the west end
            fill(c, px - 4, py, pz - 9, px + 3, py + 4, pz - 9, 1);
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py + 5, pz - 9, 27, 1);
            put(c, px - 4, py + 5, pz - 9, 1, 0);
        }
        if (i == 3) {
            power(c, px, py - 1, pz + 5);
            power(c, px, py + 4, pz - 9);
        }
        if (i == 4) cart(c, 3, px - 2.5, py, pz + 5.5);
        if (i == 50) cart(c, 3, px - 2.5, py + 5, pz - 8.5);
        // off the rails, sliding diagonally into a wall: the squared speed left after the horizontal collision is past 0.01
        if (i == 100) {
            for (int y = py; y <= py + 2; y++) for (int z = pz - 8; z <= pz - 3; z++) putLate(c, px + 8, y, z, 1, 0, 2);
            cart(c, 3, px + 7.5, py, pz - 5.5);
        }
        if (i == 101) velocity(c, lastCartId(c), 0.3, 0.0, 0.3);
    }
}
