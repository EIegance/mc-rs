package oracle;

/**
 * Variant "cmds" (D208): the command handler and the commands that need no items. The first player ("probe") starts without
 * operator rights (everything but tell, help and me is refused), is made an operator by the console's {@code op} (the other
 * operators are told), and runs help, usage errors, time, gamemode, tell, me, say, seed, list, difficulty, weather,
 * toggledownfall, op, deop and kill, next to the console's own commands. The second player (joined at 40, "probe2") is
 * refused until the console makes it an operator too.
 */
final class ScenarioCmds extends CmdBase {
    void before(Ctx c) throws Exception {
        start(c);
        // ---- not an operator yet
        chat(c, 3, "/gamemode 1");
        chat(c, 4, "/give probe 1");
        chat(c, 5, "/seed");
        chat(c, 6, "/say hello");
        chat(c, 7, "/list");
        // ---- the console makes probe an operator; the console commands
        console(c, 8, "op probe");
        console(c, 9, "list");
        console(c, 10, "say From the console");
        console(c, 11, "me");
        console(c, 12, "time set 100");
        console(c, 13, "op");
        console(c, 14, "foo");
        // ---- help and usage
        chat(c, 15, "/help");
        chat(c, 16, "/help 2");
        chat(c, 17, "/help 3");
        chat(c, 18, "/help 4");
        chat(c, 19, "/help 5");
        chat(c, 20, "/help 6");
        chat(c, 21, "/help 7");
        chat(c, 22, "/help give");
        chat(c, 23, "/? tp");
        chat(c, 24, "/foo");
        chat(c, 25, "/time");
        chat(c, 26, "/time set");
        chat(c, 27, "/time set abc");
        chat(c, 28, "/time set -5");
        // ---- time
        chat(c, 29, "/time set day");
        chat(c, 30, "/time set night");
        chat(c, 31, "/time set 6000");
        chat(c, 32, "/time add 500");
        chat(c, 33, "/time add -1");
        chat(c, 34, "/time add 99999999999");
        // ---- game mode
        chat(c, 35, "/gamemode");
        chat(c, 36, "/gamemode 1");
        chat(c, 37, "/gamemode survival probe");
        chat(c, 38, "/gamemode 5");
        chat(c, 39, "/gamemode a nobody");
        // ---- the second player: refused, then an operator
        chat2(c, 42, "/gamemode 1");
        chat2(c, 43, "/kill");
        chat2(c, 44, "/tell probe hello");
        console(c, 45, "op probe2");
        chat(c, 46, "/tell probe2 hi there");
        chat2(c, 47, "/tell probe hello back");
        chat(c, 48, "/tell probe2");
        chat(c, 49, "/tell probe me");
        chat(c, 50, "/tell nobody x");
        chat(c, 51, "/msg probe2 via msg");
        chat(c, 52, "/w probe2 via w");
        chat(c, 53, "/me waves");
        chat(c, 54, "/me");
        chat2(c, 55, "/say hi all");
        chat(c, 56, "/say");
        chat(c, 57, "/seed");
        chat(c, 58, "/list");
        chat2(c, 59, "/gamemode creative");
        chat2(c, 60, "/gamemode 0 probe");
        chat(c, 61, "/gamemode 1 probe2");
        chat(c, 62, "/gamemode 0 probe2");
        // ---- difficulty, weather
        chat(c, 63, "/difficulty");
        chat(c, 64, "/difficulty hard");
        chat(c, 65, "/difficulty p");
        chat(c, 66, "/difficulty 7");
        chat(c, 67, "/difficulty e");
        chat(c, 68, "/weather");
        chat(c, 69, "/weather clear 100");
        chat(c, 70, "/weather rain 100");
        chat(c, 71, "/weather snow 10");
        chat(c, 72, "/weather rain 0");
        chat(c, 73, "/weather clear 50");
        chat(c, 74, "/toggledownfall");
        chat(c, 75, "/toggledownfall");
        // ---- ops
        console(c, 76, "deop probe2");
        chat2(c, 77, "/time set day");
        console(c, 78, "deop");
        chat(c, 79, "/op probe2");
        chat(c, 80, "/deop probe2");
        // ---- kill (probe2: not an operator again)
        chat2(c, 81, "/kill");
        chat(c, 82, "/kill");
        chat(c, 83, "/time set 0");
    }
}
