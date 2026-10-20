package oracle;

/**
 * Variant "np7psleep" (NP7): a sleeping player in a nether portal. As "creativenether" (a creative player changes dimension at
 * the first tick after he touched the portal block: {@code getMaxNetherPortalTime()} is 0), with a bed beside the portal and the
 * time set to night (15000, recorded as {@code settime}) at 4: at {@code bedTick}, the tick of the change, the client
 * right-clicks the bed (a packet handled before the player's tick, so he lies down and then the base tick changes his dimension).
 */
final class ScenarioNp7psleep extends ScenarioPortal {
    ScenarioNp7psleep() {
        spawnPig = false;
        dumpNetherAt98 = false;
    }

    int bedTick = 17;

    void before(Ctx c) throws Exception {
        if (c.i == 3) {
            c.p.setGameMode(net.minecraft.world.WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:" + c.i + " i:1");
        }
        if (c.i == 4) {
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("settime i:" + c.i + " l:15000");
            // a bed beside the portal: the foot at (cx - 2, py, cz + 1), the head one block further along z (facing south)
            setb(c, cx - 2, py, cz + 1, 26, 0, 2);
            setb(c, cx - 2, py, cz + 2, 26, 8, 2);
        }
        if (c.i == bedTick) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(cx - 2, py, cz + 1, 1, 259, 1, 0, 0.5F, 0.5F, 0.5F));
        super.before(c);
    }
}
