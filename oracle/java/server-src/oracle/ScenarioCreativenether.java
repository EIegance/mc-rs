package oracle;

import net.minecraft.world.WorldSettings;

/**
 * Variant "creativenether" (P6-9): as "portal" with a creative player. At tick 3 the player is put in creative mode
 * ({@code gamemode i:tick i:1}); {@code PlayerEntity.getMaxNetherPortalTime()} is then 0, so the first tick in the portal block
 * changes the dimension (a survivor waits 80 ticks). The walk, the arrival, the walk out and back and the trip home are the
 * portal scenario's (no zombie pigman).
 */
final class ScenarioCreativenether extends ScenarioPortal {
    ScenarioCreativenether() {
        spawnPig = false;
        dumpNetherAt98 = false;
    }

    @Override
    void before(Ctx c) throws Exception {
        if (c.i == 3) {
            c.p.setGameMode(WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:" + c.i + " i:1");
        }
        super.before(c);
    }
}
