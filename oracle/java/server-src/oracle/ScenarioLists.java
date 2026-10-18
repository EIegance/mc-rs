package oracle;

/**
 * Variant "lists" (S4, suite worldlists): the files the dedicated server's list commands leave. A console script - {@code op} (names are
 * lower-cased, written in {@code HashSet} order), {@code deop}, {@code whitelist add / remove / on / off / reload} (the name is kept as typed,
 * so {@code Alice} is never matched by a player called alice; {@code on} / {@code off} write {@code white-list} to server.properties),
 * {@code ban} (with and without a reason), {@code ban-ip}, {@code pardon}, {@code pardon-ip} - and after each group the four files and
 * server.properties as {@code file i:tick u:<name> x:<bytes>} (the dates masked, the properties file without its two comment lines). The
 * operators and the white list are also checked for what they decide: the second player (joined at 40) is made an operator and removed
 * again.
 */
final class ScenarioLists extends CmdBase {
    void files(Ctx c, int tick) throws Exception {
        if (c.i != tick) return;
        for (String f : new String[]{"ops.txt", "white-list.txt", "banned-players.txt", "banned-ips.txt"}) SProbe.fileRecord(c, f);
        SProbe.fileRecordNoComments(c, "server.properties");
    }

    void before(Ctx c) throws Exception {
        start(c);
        files(c, 2);
        console(c, 3, "op Alice");
        console(c, 4, "op bob");
        console(c, 5, "op Carol");
        console(c, 6, "op Dave");
        console(c, 7, "op ERIN");
        files(c, 9);
        console(c, 10, "deop BOB");
        console(c, 11, "deop nobody");
        files(c, 13);
        console(c, 14, "whitelist add Alice");
        console(c, 15, "whitelist add bob");
        console(c, 16, "whitelist add Carol");
        console(c, 17, "whitelist add bob");
        console(c, 18, "whitelist on");
        files(c, 20);
        console(c, 21, "whitelist remove Alice");
        console(c, 22, "whitelist remove alice");
        console(c, 23, "whitelist off");
        console(c, 24, "whitelist reload");
        files(c, 26);
        console(c, 27, "ban Griefer");
        console(c, 28, "ban griefer2 took my stuff");
        console(c, 29, "ban GRIEFER because I said so");
        console(c, 30, "ban-ip 1.2.3.4");
        console(c, 31, "ban-ip 5.6.7.8 spam bot");
        console(c, 32, "ban-ip 1.2.3.4 again");
        files(c, 34);
        console(c, 35, "pardon GRIEFER");
        console(c, 36, "pardon-ip 1.2.3.4");
        console(c, 37, "pardon nobody");
        files(c, 39);
        console(c, 45, "op probe2");
        files(c, 47);
        console(c, 48, "deop probe2");
        console(c, 49, "ban probe2 leaving");
        // a dedicated server has no /publish (CommandManager registers it for an integrated one only)
        chat(c, 51, "/publish");
        files(c, 55);
    }
}
