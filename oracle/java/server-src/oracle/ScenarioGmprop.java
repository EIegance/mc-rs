package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "gmprop" (S4, suites worldgmnotset, worldgm1 and worldgm2 with {@code gamemode=-1}, 1 and 2 on a new world): the property
 * ({@code WorldSettings.getGameModeById}) is the new world's default game mode and the one players join in; {@code -1} is NOT_SET, which
 * stays NOT_SET (the login packet carries mode -1; the abilities are a survival player's, but {@code isSurvival()} is false). The
 * server's value is recorded as {@code gmprop i:id} (the Rust test sets the default game mode before the first login). The player digs a
 * dirt block by hand, places stone, digs stone with an iron pickaxe and places stone again; the second player (joined at 40) stands.
 */
final class ScenarioGmprop extends StageMode {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            c.lines.add("gmprop i:" + c.server.getDefaultGameMode().getId());
            PotionUtil.pinItemRandom(c, 305);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            put(c, px + 1, py, pz + 1, 3, 0);
            put(c, px + 2, py, pz + 1, 1, 0);
            give(c, 0, 1, 8, 0);
            give(c, 1, 257, 1, 0);
            mine(5, 25, px + 1, py, pz + 1);
            click(30, px + 1, py - 1, pz + 1, 1);
            select(34, 1);
            mine(36, 50, px + 2, py, pz + 1);
            select(55, 0);
            click(56, px - 1, py - 1, pz + 1, 1);
        }
        runPlan(c);
    }
}
