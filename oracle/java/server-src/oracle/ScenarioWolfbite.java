package oracle;

/**
 * Variant "wolfbite": three wild wolves and a sheep level with the player; a bare-handed hit on the first wolf at 4
 * makes it and the pack (a call for revenge) angry; they bite the player once the spawn protection is over, who hits
 * back every 12 ticks from 70 on (the wolves die, drops and orbs). A second player joins at 40.
 */
final class ScenarioWolfbite extends Scenario {
    int[] ids;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) ids = placeMobs(c, 95, 95, 95, 91);
        if (c.i == 4) interact(c, ids[0], 1);
        if (c.i >= 70 && c.i < 230 && (c.i - 70) % 12 == 0) interact(c, ids[((c.i - 70) / 12) % 3], 1);
    }
}
