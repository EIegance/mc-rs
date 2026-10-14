package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "blockuse2" (D187): right-clicks on the block classes whose {@code use} the port had no arm for (stairs, fences,
 * pistons, TNT, redstone ore, an enchanting table, a command block, a moving block with no block entity, a trapped
 * chest, a daylight detector) with an empty hand, and non-block items used on blocks: wooden and iron doors, skulls, a
 * lead (on a fence and on stone), flint and steel (on TNT and stone), a bucket, a stick and a sword (the default
 * {@code Item.useOn}). The static {@code Item.random} (the flint and steel's sound) is pinned at tick 1. A second player
 * watches from 40.
 */
final class ScenarioBlockuse2 extends StageBase {
    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 187);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            give(c, 0, 324, 8, 0);
            give(c, 1, 330, 2, 0);
            give(c, 2, 397, 6, 0);
            give(c, 3, 420, 2, 0);
            give(c, 4, 259, 1, 0);
            give(c, 5, 325, 1, 0);
            give(c, 6, 280, 3, 0);
            give(c, 7, 276, 1, 0);
            clearStage(c);
            // row A (z + 1): oak stairs, cobblestone stairs, a fence, a nether fence, a sticky piston (facing up), TNT, a piston
            put(c, px - 3, py, pz + 1, 53, 0);
            put(c, px - 2, py, pz + 1, 67, 2);
            put(c, px - 1, py, pz + 1, 85, 0);
            put(c, px, py, pz + 1, 113, 0);
            put(c, px + 1, py, pz + 1, 29, 1);
            put(c, px + 2, py, pz + 1, 46, 0);
            put(c, px + 3, py, pz + 1, 33, 0);
            // row B (z + 2): redstone ore, lit redstone ore, an enchanting table, a command block, nothing, a daylight
            // detector; a moving block (no block entity) and a trapped chest (it powers its neighbours) one row further
            put(c, px - 3, py, pz + 2, 73, 0);
            put(c, px - 2, py, pz + 2, 74, 0);
            put(c, px - 1, py, pz + 2, 116, 0);
            put(c, px, py, pz + 2, 137, 0);
            put(c, px + 1, py, pz + 3, 36, 0);
            put(c, px - 3, py, pz + 3, 146, 2);
            put(c, px + 3, py, pz + 2, 151, 0);
            // row D (z + 4): stone to place things on
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py, pz + 4, 1, 0);
            // a stone pillar in row C: a skull on its west face
            put(c, px, py, pz + 3, 1, 0);
            // the stone floor block under the trapped chest is powered strongly by it (its direct signal goes down), which
            // lights the redstone lamp that replaces the floor beside it
            put(c, px - 2, py - 1, pz + 3, 123, 0);
            // a second pillar: a skull on its east face
            put(c, px + 2, py, pz + 3, 1, 0);
            // two annexes of stone floor beside the stage for the doors' hinge: east (px + 4..6, z + 1..4) and west
            // (px - 7..-4, z..z + 4; the terrain around is not known), with the solid blocks that count towards the
            // hinge side
            fill(c, px + 4, py, pz + 1, px + 6, py + 3, pz + 4, 0);
            fill(c, px + 4, py - 1, pz + 1, px + 6, py - 1, pz + 4, 1);
            fill(c, px - 7, py, pz, px - 4, py + 3, pz + 4, 0);
            fill(c, px - 7, py - 1, pz, px - 4, py - 1, pz + 4, 1);
            put(c, px + 4, py, pz + 2, 1, 0);
            put(c, px + 6, py + 1, pz + 2, 1, 0);
            put(c, px + 5, py, pz + 3, 1, 0);
            put(c, px + 6, py + 1, pz + 3, 1, 0);
            put(c, px - 5, py, pz + 2, 1, 0);
            put(c, px - 5, py, pz + 1, 1, 0);
            put(c, px - 4, py, pz + 2, 1, 0);
            buildPlan();
        }
        if (c.i < 2) return;
        runPlan(c);
    }

    void buildPlan() {
        int a = pz + 1, b = pz + 2, d = pz + 4;
        // the empty hand (slot 8)
        select(6, 8);
        int t = 8;
        for (int x = px - 3; x <= px + 3; x++) {
            click(t, x, py, a, 1);
            t += 2;
        }
        for (int x : new int[]{px - 3, px - 2, px, px + 3}) {
            click(t, x, py, b, 1);
            t += 2;
        }
        // the enchanting table opens window 1, the trapped chest window 2
        click(t, px - 1, py, b, 1);
        close(t + 2, 1);
        t += 4;
        click(t, px - 3, py, pz + 3, 1);
        close(t + 2, 2);
        t += 6;
        // the moving block: removed by its use; a second click finds air
        click(t, px + 1, py, pz + 3, 1);
        t += 2;
        click(t, px + 1, py, pz + 3, 1);
        t += 2;
        // doors: the top face of stone (a wooden door, an iron door), a side face (nothing), the top face again (the
        // hinge beside the first door)
        select(t, 0);
        click(t + 2, px - 3, py, d, 1);
        click(t + 4, px - 1, py, d, 2);
        click(t + 6, px - 2, py, d, 1);
        select(t + 8, 1);
        click(t + 10, px - 1, py, d, 1);
        t += 14;
        // skulls: the top face (a floor skull), a side face (a wall skull), the bottom face (nothing)
        select(t, 2);
        click(t + 2, px, py, d, 1);
        click(t + 4, px + 1, py, d, 2);
        click(t + 6, px + 1, py, d, 0);
        click(t + 8, px, py, pz + 3, 4);
        click(t + 10, px + 2, py, pz + 3, 5);
        t += 14;
        // the lead: on a fence (nothing happens), on stone, on the TNT's neighbour
        select(t, 3);
        click(t + 2, px - 1, py, a, 1);
        click(t + 4, px + 2, py, d, 1);
        t += 8;
        // flint and steel: on stone, then the TNT
        select(t, 4);
        click(t + 2, px + 3, py, d, 1);
        click(t + 6, px + 2, py, a, 1);
        t += 10;
        // a bucket, a stick, a sword on stone and on a fence
        select(t, 5);
        click(t + 2, px - 1, py, d, 1);
        select(t + 4, 6);
        click(t + 6, px - 1, py, d, 1);
        click(t + 8, px, py, a, 1);
        select(t + 10, 7);
        click(t + 12, px - 1, py, d, 1);
        t += 14;
        // doors in the annexes, floor blocks clicked on their top face. Facing 1 (the player's yaw 0): a second door
        // beside the first (the hinge on the door's side), the hinge held back by a solid block on each side (the upper
        // cell only on the near side), a door where its own cell is taken (not placed), one where the cell above is.
        // Then the player turns: facings 2, 3 and 0, each with a solid block on the far side only
        select(t, 0);
        click(t + 2, px + 5, py - 1, pz + 1, 1);
        click(t + 4, px + 4, py - 1, pz + 1, 1);
        click(t + 6, px + 5, py - 1, pz + 2, 1);
        click(t + 8, px + 5, py - 1, pz + 3, 1);
        click(t + 10, px + 6, py - 1, pz + 3, 1);
        yaw(t + 12, 90.0F);
        click(t + 14, px - 5, py - 1, pz + 3, 1);
        yaw(t + 16, 180.0F);
        click(t + 18, px - 6, py - 1, pz + 1, 1);
        yaw(t + 20, 270.0F);
        click(t + 22, px - 4, py - 1, pz + 1, 1);
        // a skull aimed at a taken cell (the face of the pillar towards the command block): not placed
        select(t + 24, 2);
        click(t + 26, px, py, pz + 3, 2);
    }
}
