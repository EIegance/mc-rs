package oracle;

/**
 * Variant "tpextreme" (parity read of the commands, row 10): {@code /tp} to a y no range checks ({@code 1e300}, {@code -1e300}, {@code 1e10},
 * {@code -1e10}, a very small positive y), each followed by 30 ticks, then back to y 64. probe is an operator in
 * creative mode. The server must neither crash nor kick: every packet and every state is compared with the port's.
 */
final class ScenarioTpextreme extends CmdBase {
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    void before(Ctx c) throws Exception {
        start(c);
        // (chunk population makes horses: the identity hashes of their jump strength attributes)
        D167.hashes(c, hashed);
        console(c, 3, "op probe");
        chat(c, 4, "/gamemode 1");
        chat(c, 10, "/tp probe 0 1e300 0");
        chat(c, 40, "/tp probe 0 64 0");
        chat(c, 60, "/tp probe 0 1e10 0");
        chat(c, 90, "/tp probe 0 64 0");
        chat(c, 110, "/tp probe 0 -1e10 0");
        chat(c, 140, "/tp probe 0 64 0");
        chat(c, 160, "/tp probe 0 -1e300 0");
        chat(c, 190, "/tp probe 0 64 0");
        chat(c, 210, "/tp probe 0 2147483648 0");
        chat(c, 240, "/tp probe 0 -2147483649 0");
        chat(c, 270, "/tp probe 0 64 0");
        // (the +-3.0E7 corners are the port-only test cmd_extreme: their chunk population makes horses, whose attribute hashes a golden cannot hold)
    }
}
