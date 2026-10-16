package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "spread": {@code /spreadplayers}. The first player is an operator through the console and runs the commands; a second joins
 * at 40 (and is told to spread with the first). {@code SpreadPlayersCommand.spreadPlayers} makes its own {@code new Random()}: the
 * boot class path's Random ({@code oracle/java/boot/java/util/Random.java}) gives the one it is asked for by that class the seed of the
 * system property {@code oracle.spreadSeed}, which is set before each run and recorded as {@code spreadseed i:tick l:seed}; the Rust
 * test queues the seeds ({@code Net.spread_seeds}) in the same order. A pond of water on the grass (a {@code put} per column, replayed at
 * tick 2) makes the piles that fall into it start over; the first player is made to confirm each teleport by a position packet the
 * tick after.
 *
 * <ul>
 * <li>errors: too few arguments, a bad boolean, an unknown player, a range below spread + 1, a relative coordinate, a bad number, a
 *     negative spread;</li>
 * <li>one player (no info line), a selector, with and without team respect, two players, teams (one pile per team: red, blue,
 *     the same team, one team and none), a player named several times, the pond, a failure (ten players cannot keep 40 blocks
 *     apart in a square of 82).</li>
 * </ul>
 */
final class ScenarioSpread extends CmdBase {
    /** The ticks after which the client has to answer a teleport. */
    final java.util.Set<Integer> confirm = new java.util.HashSet<Integer>();
    long seedNo = 100;

    /** A run of the command with the Random pinned to a fresh seed. */
    void spread(Ctx c, int tick, String line) throws Exception {
        if (c.i != tick) return;
        long seed = ++seedNo;
        System.setProperty("oracle.spreadSeed", Long.toString(seed));
        c.lines.add("spreadseed i:" + c.i + " l:" + seed);
        chat(c, tick, line);
        confirm.add(tick + 1);
    }

    /** A line that fails before any Random is made. */
    void fails(Ctx c, int tick, String line) throws Exception {
        chat(c, tick, line);
    }

    void pond(Ctx c) {
        for (int x = 290; x <= 320; x++) {
            for (int z = 185; z <= 215; z++) {
                int y = c.world.getSurfaceHeight(x, z);
                put(c, x, y, z, 9, 0);
            }
        }
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 1) {
            System.setProperty("oracle.spreadClass", net.minecraft.server.command.SpreadPlayersCommand.class.getName());
        }
        if (i == 2) pond(c);
        if (confirm.contains(i)) {
            PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            if (i > 41) {
                net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
                PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
            }
        }
        console(c, 3, "op probe");
        // the errors
        fails(c, 5, "/spreadplayers 268 201 5 20 false");
        fails(c, 6, "/spreadplayers 268 201 5 20 maybe probe");
        fails(c, 7, "/spreadplayers 268 201 5 20 false nobody");
        fails(c, 8, "/spreadplayers 268 201 10 10 false probe");
        fails(c, 9, "/spreadplayers ~ ~ 5 20 false probe");
        fails(c, 10, "/spreadplayers abc 201 5 20 false probe");
        fails(c, 11, "/spreadplayers 268 201 -1 20 false probe");
        fails(c, 12, "/spreadplayers 268 201 5 20 false @a[r=1,m=2]");
        // one player: no info line; a selector; teams respected (one team: none)
        spread(c, 14, "/spreadplayers 268 201 5 20 false probe");
        spread(c, 18, "/spreadplayers 268.5 201.5 5 20 true probe");
        spread(c, 22, "/spreadplayers 268 201 5 20 false @p");
        // (probe2 joins at 40) two players, then teams
        console(c, 44, "scoreboard teams add red");
        console(c, 44, "scoreboard teams add blue");
        console(c, 45, "scoreboard teams join red probe");
        console(c, 45, "scoreboard teams join blue probe2");
        spread(c, 48, "/spreadplayers 268 201 20 60 false probe probe2");
        spread(c, 52, "/spreadplayers 268 201 20 60 true probe probe2");
        spread(c, 56, "/spreadplayers 250 190 30 80 true @a probe");
        console(c, 60, "scoreboard teams join red probe2");
        spread(c, 62, "/spreadplayers 268 201 20 60 true @a");
        spread(c, 66, "/spreadplayers 268 201 20 60 false @a");
        console(c, 69, "scoreboard teams leave probe2");
        spread(c, 72, "/spreadplayers 268 201 20 60 true probe probe2 probe");
        // the pond: piles in the water start over
        spread(c, 76, "/spreadplayers 305 200 12 40 false probe probe2 probe probe2 probe probe2");
        spread(c, 80, "/spreadplayers 305 200 4 30 true probe probe2");
        // a spread larger than the range allows
        spread(c, 84, "/spreadplayers 268 201 100 101 false probe probe2");
        // a failure: ten piles cannot keep 40 blocks apart in a square of 82
        spread(c, 88, "/spreadplayers 268 201 40 41 false probe probe probe probe probe probe probe probe probe probe");
        spread(c, 94, "/spreadplayers 268 201 20 60 false probe probe2");
        // tiny squares: piles pushed onto the same corner have no direction to move in and start over
        spread(c, 98, "/spreadplayers 268 201 3 4 false probe probe probe probe probe probe probe probe");
        spread(c, 102, "/spreadplayers 268 201 1 2 true probe probe2 probe probe2");
        spread(c, 106, "/spreadplayers 268 201 50 51 false probe probe probe probe probe");
    }
}
