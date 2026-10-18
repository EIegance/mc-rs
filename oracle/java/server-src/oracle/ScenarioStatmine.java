package oracle;

import net.minecraft.block.Block;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "statmine" (A1 part 1, the statistics and achievements the server sends): a survival player mines 84 blocks, each with
 * a tool given just before with no uses left (it breaks on the first wear: the broken-item statistic) or by hand / with a stick.
 * The statistics sent for a mined block (the stats of the merged blocks: grass is dirt, lit and unlit ores, furnaces, torches,
 * pumpkins, slabs, red and brown mushrooms; none for crops, doors, signs, repeaters, wire, reeds, cake, a bed, a trapdoor, a
 * comparator, a spawner), the used-item statistic of a tool or sword that mined it, shears on leaves / tall grass / dead bush /
 * vines / cobwebs, the snow layer (the statistic after the drop), ice (water or air below). The mining is driven live as in
 * {@code enchmine}: the finish action is sent when the progress will have reached 0.7.
 */
final class ScenarioStatmine extends StageBase {
    // tool ids
    static final int WP = 270, SP = 274, IP = 257, DP = 278, GP = 285, WA = 271, SA = 275, IA = 258, GA = 286, DA = 279;
    static final int WS = 269, SS = 273, IS = 256, DS = 277, GS = 284, SW = 280, SHEARS = 359;
    static final int WSW = 268, ISW = 267;

    /** Groups of 7 cells {tool, damage, block, meta}; group g is layer 2 - g / 4, row 1 + g % 4, mined in order. */
    static final int[][][] GROUPS = {
        // layer 2, row 1: shears, a sword and an axe on leaves, vines, a cobweb
        {{SHEARS, 238, 18, 4}, {SHEARS, 100, 18, 4}, {WSW, 59, 18, 4}, {SW, 0, 18, 4}, {IA, 250, 18, 4}, {SHEARS, 238, 106, 0}, {SHEARS, 238, 30, 0}},
        // layer 2, row 2: axes on wooden blocks
        {{WA, 59, 17, 0}, {SA, 131, 5, 0}, {GA, 32, 47, 0}, {IA, 250, 58, 0}, {WA, 59, 54, 2}, {SA, 131, 85, 0}, {DA, 1561, 86, 0}},
        // layer 2, row 3: pickaxes on stone and ores
        {{WP, 59, 1, 0}, {WP, 59, 4, 0}, {SP, 131, 15, 0}, {IP, 250, 14, 0}, {IP, 250, 56, 0}, {SP, 131, 21, 0}, {WP, 59, 16, 0}},
        // layer 2, row 4: more pickaxe blocks (the lit and unlit ones, slabs, furnaces)
        {{DP, 1561, 21, 0}, {IP, 250, 73, 0}, {IP, 250, 74, 0}, {WP, 59, 61, 2}, {SP, 131, 61, 2}, {SP, 131, 43, 0}, {SP, 131, 44, 0}},
        // layer 1, row 1: slabs of wood, a melon, pumpkins, ice, glass
        {{WA, 59, 125, 0}, {WA, 59, 126, 0}, {WA, 59, 103, 0}, {WA, 59, 86, 0}, {WP, 59, 79, 0}, {SW, 0, 20, 0}, {SW, 0, 102, 0}},
        // layer 1, row 2: shovel blocks
        {{DS, 1561, 80, 0}, {WS, 59, 82, 0}, {WS, 59, 110, 0}, {SS, 131, 88, 0}, {IS, 250, 3, 0}, {SS, 131, 2, 0}, {GS, 32, 60, 0}},
        // layer 1, row 3: blocks with no statistic, by hand: a bed piece, a cake, a sign, a door, a trapdoor, wire, a comparator
        {{SW, 0, 26, 0}, {SW, 0, 92, 0}, {SW, 0, 63, 0}, {SW, 0, 64, 0}, {SW, 0, 96, 0}, {SW, 0, 55, 0}, {SW, 0, 149, 0}},
        // layer 1, row 4: repeaters, a spawner (iron pickaxe: nothing), a pickaxe on a mushroom block, hand-mined stone
        {{SW, 0, 93, 0}, {SW, 0, 94, 0}, {IP, 250, 52, 0}, {WP, 59, 99, 0}, {SW, 0, 1, 0}, {WA, 59, 100, 0}, {SW, 0, 86, 0}},
        // layer 0, row 1: sand, gravel, snow, dirt, grass, clay (floors: stone)
        {{WS, 59, 12, 0}, {GS, 32, 13, 0}, {IS, 250, 78, 3}, {SS, 131, 3, 0}, {DS, 1561, 2, 0}, {SW, 0, 82, 0}, {WS, 59, 80, 0}},
        // layer 0, row 2: plants: shears on tall grass and a dead bush, a sword, by hand (floors: grass, sand for the bush)
        {{SHEARS, 238, 31, 1}, {SHEARS, 238, 32, 0}, {SW, 0, 31, 1}, {SW, 0, 6, 0}, {SW, 0, 37, 0}, {SW, 0, 38, 0}, {WSW, 59, 31, 1}},
        // layer 0, row 3: crops (floors: farmland, sand for the reeds, soul sand for the nether wart)
        {{SW, 0, 59, 7}, {SW, 0, 141, 7}, {SW, 0, 142, 7}, {SW, 0, 83, 0}, {SW, 0, 115, 3}, {SW, 0, 104, 7}, {SW, 0, 105, 7}},
        // layer 0, row 4: redstone parts and torches, a lit pumpkin and a lit furnace (the light sources come last: the ice melts next to one)
        {{SW, 0, 93, 0}, {WA, 59, 91, 0}, {SW, 0, 55, 0}, {SW, 0, 75, 5}, {SW, 0, 76, 5}, {SW, 0, 149, 0}, {WP, 59, 62, 2}},
    };

    int px0, py0, pz0;
    int idx, nextTick;
    boolean given;

    int[] pos(int n) {
        int g = n / 7;
        return new int[]{n % 7 - 3, 2 - g / 4, 1 + g % 4};
    }

    /** The block under a feet-level cell. */
    static int floor(int id) {
        switch (id) {
            case 59: case 141: case 142: case 104: case 105: return 60;
            case 83: case 32: return 12;
            case 115: return 88;
            case 31: case 6: case 37: case 38: return 2;
            default: return 1;
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            for (int n = 0; n < GROUPS.length * 7; n++) {
                int[] cell = GROUPS[n / 7][n % 7], p = pos(n);
                if (p[1] == 0) put(c, px + p[0], py - 1, pz + p[2], floor(cell[2]), 0);
            }
            for (int n = 0; n < GROUPS.length * 7; n++) {
                int[] cell = GROUPS[n / 7][n % 7], p = pos(n);
                put(c, px + p[0], py + p[1], pz + p[2], cell[2], cell[3]);
            }
            nextTick = 6;
        }
        if (c.i < nextTick || idx >= GROUPS.length * 7) return;
        int[] cell = GROUPS[idx / 7][idx % 7], p = pos(idx);
        int x = px + p[0], y = py + p[1], z = pz + p[2];
        if (!given) {
            // the tool with no uses left (or a stick) in the selected slot, the tick before the dig starts
            give(c, 0, cell[0], 1, cell[1]);
            given = true;
            nextTick = c.i + 1;
            return;
        }
        int id = c.world.getBlock(x, y, z);
        if (id != 0 && (id < 8 || id > 11)) {
            float speed = Block.BY_ID[id].getMiningSpeed(c.p, c.world, x, y, z);
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, x, y, z, 1));
            int wait = 2;
            if (speed < 1.0F) {
                int d = (int) Math.ceil(0.7F / speed);
                PlayerProbe.queue(c.conn, c.lines, c.i + d, PlayerProbe.hand(2, x, y, z, 1));
                wait = d + 3;
            }
            c.lines.add("mined i:" + c.i + " i:" + id + " f:" + Integer.toHexString(Float.floatToRawIntBits(speed)));
            nextTick = c.i + wait;
        } else {
            nextTick = c.i + 1;
        }
        idx++;
        given = false;
    }
}
