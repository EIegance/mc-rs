package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "mineodd" (D187): a survival player mines the block classes that override the mining hooks or have a drop rule
 * the port had no entry for: two cakes (the start eats a bite while hungry; the second cake's last bite removes it), a
 * piston head over an extended piston (powered by a redstone block) and a lone piston head, two skulls (metadata 1 drops
 * its item, 9 does not), a jukebox holding a record, a hopper, a dropper, an enchanting table, both weighted pressure
 * plates, a fence gate, a trapped chest, a daylight detector and a dragon egg (the start teleports it). Iron pickaxe in
 * slot 0, iron axe in slot 1, a record in slot 5; slot 8 is the empty hand. A second player watches from 40.
 */
final class ScenarioMineodd extends StageBase {
    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            give(c, 0, 257, 1, 0);
            give(c, 1, 258, 1, 0);
            give(c, 5, 2256, 1, 0);
            setFood(c, 10);
            clearStage(c);
            int a = pz + 1, b = pz + 2, d = pz + 3;
            // row A: two cakes, a redstone block powering an extended piston with its head above it, a lone head, two skulls
            put(c, px - 3, py, a, 92, 0);
            put(c, px - 2, py, a, 92, 5);
            put(c, px - 1, py, a, 152, 0);
            put(c, px, py, a, 33, 9);
            put(c, px, py + 1, a, 34, 1);
            put(c, px + 1, py, a, 34, 1);
            put(c, px + 2, py, a, 144, 1);
            put(c, px + 3, py, a, 144, 9);
            // row B: a dragon egg, a jukebox, a hopper, a dropper, a fence gate, an enchanting table, a light plate
            put(c, px - 3, py, b, 122, 0);
            put(c, px - 2, py, b, 84, 0);
            put(c, px - 1, py, b, 154, 0);
            put(c, px, py, b, 158, 0);
            put(c, px + 1, py, b, 107, 0);
            put(c, px + 2, py, b, 116, 0);
            put(c, px + 3, py, b, 147, 0);
            // row C: a heavy plate, a daylight detector, a trapped chest
            put(c, px - 3, py, d, 148, 0);
            put(c, px - 2, py, d, 151, 0);
            put(c, px - 1, py, d, 146, 2);
            buildPlan();
        }
        if (c.i < 2) return;
        runPlan(c);
    }

    void buildPlan() {
        int a = pz + 1, b = pz + 2, d = pz + 3;
        select(8, 8);
        // the cakes: the first is eaten by the start and broken by the finish, the last bite of the second removes it
        mine(10, 26, px - 3, py, a);
        mine(28, 34, px - 2, py, a);
        // the piston head over the extended piston, then the lone head
        mine(38, 56, px, py + 1, a);
        mine(58, 76, px + 1, py, a);
        // the skulls
        mine(78, 106, px + 2, py, a);
        mine(108, 136, px + 3, py, a);
        // the jukebox: a record in, then mined by hand
        select(138, 5);
        click(140, px - 2, py, b, 1);
        select(142, 8);
        mine(144, 196, px - 2, py, b);
        // the iron pickaxe: hopper, dropper, enchanting table, the two plates
        select(198, 0);
        mine(200, 218, px - 1, py, b);
        mine(220, 240, px, py, b);
        mine(242, 268, px + 2, py, b);
        mine(270, 286, px + 3, py, b);
        mine(288, 304, px - 3, py, d);
        // the iron axe: the fence gate, the trapped chest
        select(306, 1);
        mine(308, 322, px + 1, py, b);
        mine(324, 340, px - 1, py, d);
        // the empty hand: the daylight detector, the dragon egg (teleports at the start)
        select(342, 8);
        mine(344, 354, px - 2, py, d);
        mine(356, 380, px - 3, py, b);
    }
}
