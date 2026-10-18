package oracle;

/**
 * Variant "idle" (S4, suites worldidle with {@code player-idle-timeout=2} and worldidle2 with 40000): {@code ServerPlayerEntity.tick} kicks
 * a player whose {@code lastActionTime} is more than {@code player-idle-timeout * 1000 * 60} (an int product: 40000 minutes overflow to a
 * negative number, so every player that has acted is idle) milliseconds old: "You have been idle for too long!". A player that has done
 * nothing (a movement packet is not an action) has {@code lastActionTime} 0 and is never kicked.
 *
 * <p>The first player chats at 10, so it has acted; at 30 its {@code lastActionTime} is moved back by the timeout and 30 seconds (recorded
 * as {@code idle i:tick i:player l:ms}; the Rust test moves its own clock the same way) and it is kicked in that tick. The second player
 * (joined at 40) chats at 45, is moved back to 30 seconds short of the timeout at 100 (not kicked) and 30 seconds over it at 120 (kicked).
 * With the overflowing timeout nothing is moved back: the chats are enough.
 */
final class ScenarioIdle extends CmdBase {
    void backdate(Ctx c, int who, long ms) throws Exception {
        java.lang.reflect.Field f = Names.field(net.minecraft.server.entity.living.player.ServerPlayerEntity.class, "lastActionTime");
        f.setAccessible(true);
        net.minecraft.server.entity.living.player.ServerPlayerEntity p = (net.minecraft.server.entity.living.player.ServerPlayerEntity) (who == 1 ? c.p : ScenarioPvp.second(c));
        f.setLong(p, System.currentTimeMillis() - ms);
        c.lines.add("idle i:" + c.i + " i:" + who + " l:" + ms);
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        long t = c.server.getPlayerIdleTimeout() * 60000L;
        boolean overflow = c.server.getPlayerIdleTimeout() > 30000;
        if (i == 1) c.lines.add("idletimeout i:" + c.server.getPlayerIdleTimeout());
        chat(c, 10, "hello");
        chat2(c, 45, "hi");
        if (!overflow) {
            if (i == 30) backdate(c, 1, t + 30000L);
            if (i == 100) backdate(c, 2, t - 30000L);
            if (i == 120) backdate(c, 2, t + 30000L);
        }
    }
}
