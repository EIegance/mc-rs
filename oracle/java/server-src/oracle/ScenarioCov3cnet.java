package oracle;

/**
 * Variant "cov3cnet" (COV3c, suite worldcov3cnet with {@code max-players=3}): the connections of {@link ScenarioLoginnet}'s bot after the login,
 * in the play state, against the original's {@code ServerPlayNetworkHandler} / {@code RemoteConnection}. At 2 a {@link LoginBot} logs in and:
 * <ul>
 * <li>sends the disconnect packet (255) of a client that leaves, and the respawn packet (9) the server's handler ignores (then leaves);</li>
 * <li>sends packets the play handler has no method for (the handshake 2, the key response 252, the login 1, the ping 254, in that
 * order, each from a client of its own): the server kicks it;</li>
 * <li>sends an id nobody knows (99), a chat packet whose string is longer than the packet allows, and a packet cut short by the bot's close;</li>
 * <li>is banned from the console while in the game: {@code ban-ip <its name>}, {@code ban-ip 127.0.0.1} with two bots in the game (both are
 * let go of), {@code ban <name>}, {@code kick <name>}, each followed by the pardon.</li>
 * </ul>
 * What the bots send is recorded as {@code bact <case> ...}, what the server answers as {@code brecv <case> ...} (the Rust test of
 * {@code oracle_loginnet.rs} replays them).
 */
final class ScenarioCov3cnet extends ScenarioLoginnet {
    /** A full login whose player stays in the game. */
    LoginBot join(Ctx c, String label, String name, int base, int players) throws Exception {
        LoginBot b = bot(c, label);
        int id = full(b, name);
        if (id != 1) throw new IllegalStateException("the login of " + name + " ended with " + id);
        count(c, players);
        return b;
    }

    /** The bot is let go of by the server (kick, ban): the disconnect text and the end of the stream. */
    void kicked(Ctx c, LoginBot b, String reason, int players) throws Exception {
        b.expectDisconnectIn(reason, 5000);
        b.s.close();
        count(c, players);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i != 2) return;
        int base = c.server.getPlayerManager().getCount();
        int from = c.lines.size();
        c.lines.add("bact con base i:" + base);
        LoginBot b;

        // the client leaves (packet 255 with an empty text): the connection ends, the player goes
        b = join(c, "c01", "leaveA", base, base + 1);
        b.raw(new byte[]{(byte) 255, 0, 0});
        b.expectDisconnectIn("disconnect.quitting", 3000);
        b.s.close();
        count(c, base);
        // the respawn packet (9) is read and ignored; the client is still in the game afterwards
        b = join(c, "c02", "respA", base, base + 1);
        b.raw(new byte[]{9, 0, 0, 0, 0, 1, 0, 1, 0, 0, 7, 0, 'd', 0, 'e', 0, 'f', 0, 'a', 0, 'u', 0, 'l', 0, 't'});
        settle(c);
        count(c, base + 1);
        b.raw(new byte[]{(byte) 255, 0, 0});
        b.expectDisconnectIn("disconnect.quitting", 3000);
        b.s.close();
        count(c, base);
        // packets of the login (and the ping) in the play state: "Protocol error, unexpected packet"
        b = join(c, "c03", "hsA", base, base + 1);
        b.handshake(78, "hsA", "localhost", 25565);
        kicked(c, b, "Protocol error, unexpected packet", base);
        b = join(c, "c04", "keyA", base, base + 1);
        b.reply(0);
        kicked(c, b, "Protocol error, unexpected packet", base);
        b = join(c, "c05", "logA", base, base + 1);
        b.raw(new byte[]{1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0});
        kicked(c, b, "Protocol error, unexpected packet", base);
        b = join(c, "c06", "pingA", base, base + 1);
        b.ping(78, "localhost", 25565);
        kicked(c, b, "Protocol error, unexpected packet", base);
        // an id nobody knows, then a chat packet whose string has a negative length, then a chat packet cut short
        b = join(c, "c07", "idA", base, base + 1);
        b.raw(new byte[]{99});
        b.expectDisconnectIn("disconnect.genericReason", 3000);
        b.s.close();
        count(c, base);
        b = join(c, "c08", "longA", base, base + 1);
        b.raw(new byte[]{3, (byte) 255, (byte) 255});
        b.expectDisconnectIn("disconnect.genericReason", 3000);
        b.s.close();
        count(c, base);
        b = join(c, "c09", "cutA", base, base + 1);
        b.raw(new byte[]{3, 0, 5, 0, 'a'});
        b.close();
        count(c, base);

        // ban-ip <name> with the probe's player in the game: its connection has no address, so the loop over the players' addresses throws
        // after the ban was entered (the bot stays); then the pardon of the address (every bot comes from 127.0.0.1)
        b = join(c, "c10", "ipnameA", base, base + 1);
        console(c, "ban-ip ipnameA bad bot");
        console(c, "banlist ips");
        console(c, "pardon-ip 127.0.0.1");
        b.close();
        count(c, base);
        // the probe's player goes (kick): only the bots are left, and each has an address
        console(c, "kick probe");
        count(c, base - 1);
        base = base - 1;
        b = join(c, "c10b", "ipnameB", base, base + 1);
        console(c, "ban-ip ipnameB bad bot");
        kicked(c, b, "You have been IP banned.", base);
        console(c, "banlist ips");
        console(c, "pardon-ip 127.0.0.1");
        // ban-ip 127.0.0.1 with two bots in the game: both are let go of
        LoginBot x = join(c, "c11a", "ipA", base, base + 1);
        LoginBot y = join(c, "c11b", "ipB", base, base + 2);
        console(c, "ban-ip 127.0.0.1");
        kicked(c, x, "You have been IP banned.", base);
        kicked(c, y, "You have been IP banned.", base);
        console(c, "pardon-ip 127.0.0.1");
        // ban <name> / kick <name> of a player in the game
        b = join(c, "c12", "banA", base, base + 1);
        console(c, "ban banA");
        kicked(c, b, "You are banned from this server!", base);
        console(c, "pardon banA");
        b = join(c, "c13", "kickA", base, base + 1);
        console(c, "kick kickA");
        kicked(c, b, "Kicked by an operator.", base);
        // the same login again after all that
        visit(c, "c14", "kickA", base);
        c.lines.add("bact con done");
        for (int k = c.lines.size() - 1; k >= from; k--) {
            String l = c.lines.get(k);
            if (l.startsWith("sent ") || l.startsWith("sentx ")) c.lines.remove(k);
        }
    }
}
