package oracle;

/**
 * Variant "np7spread" (NP7): {@code /spreadplayers} over two dimensions. As "portal2p" (the first player goes through the portal
 * at about 100 and stays in the Nether for the next 130 ticks, the second one stands in the overworld). The console runs
 * {@code spreadplayers} twice with both players named: at 140 with the Nether player first (the pile search runs in the Nether,
 * its centre where he stands; the overworld player is teleported to a height read in the Nether), at 148 with the overworld
 * player first. {@code SpreadPlayersCommand} takes the world of the first player of the list for all of them. The command's own
 * {@code new Random()} is pinned as for "spread" ({@code spreadseed i:tick l:seed}).
 */
final class ScenarioNp7spread extends ScenarioPortal2p {
    ScenarioNp7spread() {
        dumpNetherAt98 = false;
    }

    long seedNo = 300;

    void console(Ctx c, String line) {
        c.server.queueCommand(line, c.server);
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < line.length(); k++) u.append(String.format("%04x", (int) line.charAt(k)));
        c.lines.add("console i:" + c.i + " " + u);
    }

    void spread(Ctx c, String line) {
        long seed = ++seedNo;
        System.setProperty("oracle.spreadSeed", Long.toString(seed));
        c.lines.add("spreadseed i:" + c.i + " l:" + seed);
        console(c, line);
    }

    void before(Ctx c) throws Exception {
        if (c.i == 1) System.setProperty("oracle.spreadClass", net.minecraft.server.command.SpreadPlayersCommand.class.getName());
        if (c.i == 140) {
            int x = net.minecraft.util.math.MathHelper.floor(c.p.x), z = net.minecraft.util.math.MathHelper.floor(c.p.z);
            spread(c, "spreadplayers " + x + " " + z + " 6 20 false probe probe2");
        }
        if (c.i == 148) {
            net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
            int x = net.minecraft.util.math.MathHelper.floor(p2.x), z = net.minecraft.util.math.MathHelper.floor(p2.z);
            spread(c, "spreadplayers " + x + " " + z + " 6 20 false probe2 probe");
        }
        super.before(c);
    }
}
