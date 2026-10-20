package oracle;

/**
 * Variant "flatwalk" (F1-FLAT): a superflat world (suite worldflatwalk: {@code level-type=FLAT}, {@code generator-settings}
 * {@code 2;7,2x3,2;1;village(distance=9),decoration,lake}) streaming in while the player flies. The player answers the teleport, is
 * creative from tick 2 (a hovering survival player is kicked for floating), flies east at 3 blocks a tick, 40 above the spawn
 * height, for 150 ticks and then hovers. Every chunk the server sends (blocks, metadata, light, biome bytes of the fixed biome) is in
 * the recorded packets; the villages (a start every 9 to 32 chunks) and the lakes the settings switch on come from the flat
 * generator's population. No mob spawning (the villages' own villagers and golems do appear). 300 ticks.
 */
final class ScenarioFlatwalk extends Scenario {
    double x0, y0, z0;

    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        if (c.i == 1) {
            x0 = c.p.x;
            y0 = c.p.y;
            z0 = c.p.z;
            PlayerProbe.queue(c.conn, c.lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            c.world.getGameRules().set("doMobSpawning", "false");
        } else {
            int t = Math.min(c.i, 151);
            double x = x0 + 3.0 * (t - 1);
            double y = y0 + 40;
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(x, y, y + 1.62, z0, 0.0F, 0.0F, false));
        }
        if (c.i == 2) {
            c.p.setGameMode(net.minecraft.world.WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:2 i:1");
        }
    }
}
