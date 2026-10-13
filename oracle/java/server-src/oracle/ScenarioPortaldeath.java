package oracle;

/**
 * Variant "portaldeath" (D156): as "portal" up to the arrival in the Nether, with no pigman; 25 ticks after it the player takes
 * 100 void damage and dies, 44 ticks after it the client asks to respawn (the new player is in the overworld, at its spawn
 * point); the client sends nothing after that. The dead player stays in the Nether's lists until the respawn removes it.
 */
final class ScenarioPortaldeath extends ScenarioPortal {
    ScenarioPortaldeath() {
        killAt = 25;
        respawnAt = 44;
        spawnPig = false;
    }
}
