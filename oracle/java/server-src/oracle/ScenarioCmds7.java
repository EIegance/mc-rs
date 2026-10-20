package oracle;

/**
 * Variant "cmds7" (F1-CMD): {@code /debug}, the one command the registry had and the port did not answer. Usage replies (no argument,
 * a wrong word, two arguments, upper case: {@code equals} is case-sensitive), {@code stop} before the profiler runs ("notStarted"),
 * {@code start} and {@code stop} in the same tick (the profiler only starts at the next tick: still "notStarted"), {@code start} twice,
 * the tab completion ({@code start}, {@code stop}), the permission level 3 (probe2 is no operator, then an operator who is told by
 * {@code sendSuccess}) and the console. A successful {@code stop} is left out: its text carries the wall-clock seconds.
 */
final class ScenarioCmds7 extends CmdBase {
    void before(Ctx c) throws Exception {
        start(c);
        console(c, 3, "op probe");
        chat(c, 5, "/debug");
        chat(c, 6, "/debug foo");
        chat(c, 7, "/debug start stop");
        chat(c, 8, "/debug stop");
        chat(c, 9, "/debug start");
        chat(c, 9, "/debug stop");
        chat(c, 10, "/debug START");
        chat(c, 10, "/debug start");
        suggest(c, 11, "/debug ");
        suggest(c, 12, "/debug s");
        suggest(c, 13, "/debug st");
        suggest(c, 14, "/debug x");
        suggest(c, 15, "/debug start ");
        suggest(c, 16, "/deb");
        chat2(c, 45, "/debug start");
        chat2(c, 46, "/debug");
        suggest2(c, 47, "/debug ");
        console(c, 50, "op probe2");
        chat2(c, 52, "/debug");
        chat2(c, 53, "/debug start");
        chat(c, 54, "/debug start");
        console(c, 55, "debug start");
        console(c, 56, "debug");
        console(c, 57, "debug stop now");
    }
}
