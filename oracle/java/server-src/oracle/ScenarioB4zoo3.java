package oracle;

/**
 * Variant "b4zoo3" (B4): mobs and carts through the nether portal overworld to Nether, with old-AI monsters among them: the player is in the
 * Nether (it left through a lone portal block at tick 3's cell); from 10 ticks after the arrival, every 5 ticks, an entity is made in the
 * overworld portal's cell: where nobody is, but its coordinates divided by 8 are in the chunks the player has loaded in the Nether. A
 * zombie pigman among them is angry with nobody; a spider and a creeper look for players in the overworld, where there are none.
 */
final class ScenarioB4zoo3 extends ScenarioB4zoo {
    ScenarioB4zoo3() {
        script = new int[][]{{50, 0}, {51, 0}, {52, 0}, {54, 0}, {55, 0}, {57, 0}, {58, 0}, {59, 0}, {60, 0}, {62, 0}, {66, 0}, {94, 0}, {90, 0}, {92, 0}, {93, 0}, {99, 0}, {120, 0}, {100, 0}, {43, 1}, {45, 0}, {42, 0}};
    }

    void spawn(Ctx c, int[] s) throws Exception {
        made(c, ent(c, 0, s[0], origin[0] + 0.5, origin[1] + 0.1, origin[2] + 0.5, 0.0, 0.0, 0.0, s[1]), s);
    }
}
