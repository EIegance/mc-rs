package oracle;

import net.minecraft.world.WorldSettings;

/**
 * Variant "creativenether" (P6-9): as "portal" with a creative player. At tick 3 the player is put in creative mode
 * ({@code gamemode i:tick i:1}); {@code PlayerEntity.getMaxNetherPortalTime()} is then 0, so the first tick in the portal block
 * changes the dimension (a survivor waits 80 ticks). The walk, the arrival (tick 17) and the walk out of the portal are the portal
 * scenario's (no zombie pigman). The run is 70 ticks: the walk back into the portal would take the player home at 71, and the capture
 * of that return is not deterministic (two outcomes at the tick after it: other identity hashes of the ticking chunks and one chunk
 * packet a few bytes longer, on both VMs), so it is not recorded.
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
