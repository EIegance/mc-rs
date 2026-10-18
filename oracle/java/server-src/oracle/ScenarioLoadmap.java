package oracle;

/**
 * Variant "loadmap" (T3, suite worldviewdistmap, view-distance 3): ScenarioB4qmap with a small view distance (recorded as viewdist) - : a player carrying a filled map changes dimension. The map (item 358, damage 0: its data {@code map_0} is made
 * when the stack first updates in the overworld) is in the selected slot; in the Nether and on the way back the stack keeps updating
 * ({@code ItemMap.onUpdate}: the map storage is shared by the dimensions; the map is painted only in its own dimension, and the
 * player's mark is added whatever the dimension). In the Nether the client also uses an empty map (item 395) held in slot 1: its
 * data is a map OF THE NETHER (dimension -1).
 */
final class ScenarioLoadmap extends ScenarioB4q {
    void script(Ctx c, int dim) throws Exception {
        if (c.i == 2) c.lines.add("viewdist i:" + c.server.getPlayerManager().getChunkViewDistance());
        super.script(c, dim);
    }

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 3) {
            held(c, 0, 358, 1, 0);
            held(c, 1, 395, 2, 0);
        }
        return false;
    }

    boolean otherTick(Ctx c, int dim) throws Exception {
        if (hops == 1 && since == 8) selectSlot(c, 1);
        if (hops == 1 && since == 10) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 395, 2, 0, 0.0F, 0.0F, 0.0F));
        return false;
    }
}
