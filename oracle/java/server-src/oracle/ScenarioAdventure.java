package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "adventure" (D193): an adventure-mode player. At 3 the game mode becomes adventure (the real
 * {@code setGameMode}: abilities, game event 3). {@code PlayerEntity.canMineBlock(x, y, z)} lets it mine only blocks of a
 * material that can be broken in adventure mode (glass, ice, snow layers, redstone lamps, carpets, plants) and what the
 * held item can mine or mines faster than 1: a bare hand on stone and dirt, an axe on stone and a wooden pickaxe on
 * obsidian... are refused ({@code startMiningBlock} and {@code tryMineBlock} do nothing), an iron pickaxe on stone, a
 * sword on a cobweb, a shovel on grass and sand and an axe on planks work. Then it places things as in survival ({@code
 * canUseItemOn} is true for any stack: stone, a door, a sign, a bed, a torch, flint and steel, seeds, a water bucket, a
 * painting), the counts going down. The static {@code Item.random} is pinned at tick 1. A second player watches from 40.
 */
final class ScenarioAdventure extends StageMode {
    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 194);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            int r1 = pz + 1, r2 = pz + 2, r3 = pz + 3;
            // row 1: stone, dirt, glass, a flower (on dirt), ice, a redstone lamp, a snow layer
            put(c, px - 3, py, r1, 1, 0);
            put(c, px - 2, py, r1, 3, 0);
            put(c, px - 1, py, r1, 20, 0);
            put(c, px, py - 1, r1, 3, 0);
            put(c, px, py, r1, 38, 0);
            put(c, px + 1, py, r1, 79, 0);
            put(c, px + 2, py, r1, 123, 0);
            put(c, px + 3, py, r1, 78, 0);
            // row 2: carpet, a cobweb, stone, cobblestone, grass, planks, stone
            put(c, px - 3, py, r2, 171, 0);
            put(c, px - 2, py, r2, 30, 0);
            put(c, px - 1, py, r2, 1, 0);
            put(c, px, py, r2, 4, 0);
            put(c, px + 1, py, r2, 2, 0);
            put(c, px + 2, py, r2, 5, 0);
            put(c, px + 3, py, r2, 1, 0);
            // row 3: sand, netherrack, obsidian, stone
            put(c, px - 3, py, r3, 12, 0);
            put(c, px - 2, py, r3, 87, 0);
            put(c, px - 1, py, r3, 49, 0);
            put(c, px, py, r3, 1, 0);
            // farmland for the seeds
            put(c, px + 3, py - 1, r3, 60, 0);
            // slot 0 stays empty; 1 iron pickaxe, 2 wooden pickaxe, 3 iron shovel, 4 iron sword, 5 iron axe
            give(c, 1, 257, 1, 0);
            give(c, 2, 270, 1, 0);
            give(c, 3, 256, 1, 0);
            give(c, 4, 267, 1, 0);
            give(c, 5, 258, 1, 0);
            // placing, after the mining (gives at 215)
            giveAt(215, 0, 1, 4, 0);
            giveAt(215, 1, 324, 2, 0);
            giveAt(215, 2, 323, 2, 0);
            giveAt(215, 3, 355, 1, 0);
            giveAt(215, 4, 50, 2, 0);
            giveAt(215, 5, 259, 1, 0);
            giveAt(215, 6, 295, 2, 0);
            giveAt(215, 7, 326, 1, 0);
            giveAt(215, 8, 321, 1, 0);
            buildPlan();
        }
        if (c.i == 3) gameMode(c, 2);
        runGives(c);
        if (c.i < 4) return;
        runPlan(c);
    }

    /** A start at {@code s} and, when {@code n} > 0, a finish n ticks later. */
    void m(int s, int n, int x, int y, int z) {
        mine(s, n > 0 ? s + n : 0, x, y, z);
    }

    void buildPlan() {
        int r1 = pz + 1, r2 = pz + 2, r3 = pz + 3;
        int t = 8;
        // the bare hand (slot 0): stone and dirt refused; glass, the flower, ice, the lamp, the snow layer and the carpet go
        select(t, 0);
        t += 2;
        m(t, 4, px - 3, py, r1);
        t += 6;
        m(t, 4, px - 2, py, r1);
        t += 6;
        m(t, 8, px - 1, py, r1);
        t += 10;
        m(t, 0, px, py, r1);
        t += 4;
        m(t, 12, px + 1, py, r1);
        t += 14;
        m(t, 8, px + 2, py, r1);
        t += 10;
        m(t, 8, px + 3, py, r1);
        t += 10;
        m(t, 3, px - 3, py, r2);
        t += 6;
        // the iron sword: the cobweb
        select(t, 4);
        m(t + 2, 8, px - 2, py, r2);
        t += 12;
        // the iron pickaxe: stone
        select(t, 1);
        m(t + 2, 8, px - 1, py, r2);
        t += 12;
        // the wooden pickaxe: cobblestone, netherrack; obsidian only started, then stopped
        select(t, 2);
        m(t + 2, 24, px, py, r2);
        t += 28;
        m(t, 5, px - 2, py, r3);
        t += 8;
        m(t, 0, px - 1, py, r3);
        at(t + 6, 1, px - 1, py, r3);
        t += 10;
        // the iron shovel: grass, sand
        select(t, 3);
        m(t + 2, 4, px + 1, py, r2);
        t += 8;
        m(t, 3, px - 3, py, r3);
        t += 6;
        // the iron axe: planks, then stone (refused)
        select(t, 5);
        m(t + 2, 8, px + 2, py, r2);
        t += 12;
        m(t, 6, px + 3, py, r2);
        t += 8;
        m(t, 6, px, py, r3);
        // placing (gives at 215)
        t = 219;
        int f = py - 1;
        select(t, 0);
        click(t + 2, px + 3, f, r1, 1);
        click(t + 4, px, f, r3, 1);
        select(t + 6, 1);
        click(t + 8, px - 3, f, pz + 4, 1);
        select(t + 10, 2);
        click(t + 12, px + 2, f, pz + 4, 1);
        select(t + 14, 3);
        click(t + 16, px + 1, f, r3, 1);
        select(t + 18, 4);
        click(t + 20, px, py, pz + 5, 2);
        select(t + 22, 5);
        click(t + 24, px - 2, f, r3, 1);
        select(t + 26, 6);
        click(t + 28, px + 3, f, r3, 1);
        select(t + 30, 7);
        click(t + 32, px - 3, f, r2, 1);
        select(t + 34, 8);
        click(t + 36, px - 1, py + 1, pz + 5, 2);
    }
}
