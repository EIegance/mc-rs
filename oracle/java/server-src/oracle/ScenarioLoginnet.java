package oracle;

import net.minecraft.server.dedicated.DedicatedConnectionListener;

/**
 * Variant "loginnet" (S4, G14, suite worldloginnet with {@code max-players=3}): the login of a 1.6.4 client over a real socket, against the
 * original's {@code ListenThread} / {@code ServerLoginNetworkHandler} / {@code RemoteConnection}. At 2 a {@link LoginBot} plays 30 or so
 * connections, one after the other, with the server's connection listener ticked by hand while it waits (the world does not tick in
 * between): the handshake with version 77 / 78 / 79, names with a formatting code or without, empty, 16 and 17 characters long, a
 * second handshake, a client status before any handshake, an unknown packet id, a play packet in the login, a doubled client status,
 * a wrong nonce and a client reply that is no RSA block, the pings of the three ages, a connection that says nothing for 600 ticks, a
 * banned name, a banned address, the white list (not listed, listed, an operator, a name kept as typed), a second login of a name already
 * in the game and a full server. What the bot sends is recorded as {@code bact <case> ...}, what the server answers as
 * {@code brecv <case> ...}; the Rust test replays the first and compares the second.
 */
final class ScenarioLoginnet extends Scenario {
    boolean secondPlayer() {
        return false;
    }

    LoginBot bot(Ctx c, String label) throws Exception {
        java.lang.reflect.Field lt = Names.field(DedicatedConnectionListener.class, "listenThread");
        lt.setAccessible(true);
        Object listen = lt.get(c.server.getConnection());
        java.lang.reflect.Field sf = Names.field(net.minecraft.server.network.ListenThread.class, "socket");
        sf.setAccessible(true);
        int port = ((java.net.ServerSocket) sf.get(listen)).getLocalPort();
        return new LoginBot(c, label, port);
    }

    void console(Ctx c, String line) {
        c.server.queueCommand(line, c.server);
        c.server.runPendingCommands();
        c.lines.add("bact con console " + LoginBot.hexu(line));
    }

    /** Waits (ticking the listener) until the player manager holds `n` players. */
    void count(Ctx c, int n) throws Exception {
        long end = System.currentTimeMillis() + 5000;
        while (c.server.getPlayerManager().getCount() != n && System.currentTimeMillis() < end) {
            c.server.getConnection().tick();
            Thread.sleep(1);
        }
        c.lines.add("bact con count i:" + n + " i:" + c.server.getPlayerManager().getCount());
    }

    void settle(Ctx c) throws Exception {
        c.lines.add("bact con settle");
        Thread.sleep(60);
    }

    /** Handshake, key, reply, client status, and what follows: the id of the last packet (1 login, 255 disconnect, -1 none, -2 end). */
    int full(LoginBot b, String name) throws Exception {
        b.handshake(78, name, "localhost", 25565);
        int id = b.read(3000);
        if (id != 253) return id;
        b.reply(0);
        id = b.read(3000);
        if (id != 252) return id;
        b.status(0);
        return b.read(3000);
    }

    /** A full login that is left once done (the bot closes and the player goes). */
    void visit(Ctx c, String label, String name, int base) throws Exception {
        LoginBot b = bot(c, label);
        int id = full(b, name);
        if (id == 1) {
            b.close();
            count(c, base);
        } else {
            b.expectEof(3000);
            b.s.close();
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i != 2) return;
        int base = c.server.getPlayerManager().getCount();
        int from = c.lines.size();
        c.lines.add("bact con base i:" + base);
        LoginBot b;
        int id;

        visit(c, "n01", "botA", base);
        for (int v : new int[]{77, 79}) {
            b = bot(c, "n0" + (v == 77 ? 2 : 3));
            b.handshake(v, "botB", "localhost", 25565);
            b.read(3000);
            b.expectEof(3000);
            b.s.close();
        }
        for (String n : new String[]{"a§b", "a§z", "§", "A§Fb", "a§R", "a§k", "a§O", "a§G", "a§0", "a§p", "abcdefghijklmnop", "Zoë", "a b"}) visit(c, "name-" + LoginBot.hexu(n).substring(2), n, base);
        // an empty name: the key comes (nothing checks it); then the bot leaves
        b = bot(c, "n07");
        b.handshake(78, "", "localhost", 25565);
        b.read(3000);
        b.close();
        // a name of 17 characters: the string cannot be read
        b = bot(c, "n09");
        b.handshake(78, "abcdefghijklmnopq", "localhost", 25565);
        b.read(1500);
        b.expectEof(3000);
        b.s.close();
        // a second handshake
        b = bot(c, "n11");
        b.handshake(78, "botC", "localhost", 25565);
        b.read(3000);
        b.handshake(78, "botC", "localhost", 25565);
        b.read(3000);
        b.expectEof(3000);
        b.s.close();
        // a client status before any handshake
        b = bot(c, "n12");
        b.status(0);
        b.read(3000);
        b.expectEof(3000);
        b.s.close();
        // an unknown packet id
        b = bot(c, "n13");
        b.raw(new byte[]{99});
        b.read(2000);
        b.expectEof(3000);
        b.s.close();
        // a chat packet (3) in the login, after the handshake
        b = bot(c, "n14");
        b.handshake(78, "botD", "localhost", 25565);
        b.read(3000);
        b.raw(new byte[]{3, 0, 1, 0, 97});
        b.read(2000);
        b.expectEof(3000);
        b.s.close();
        // a client settings packet (204) and a custom payload (250) in the login: the handler does not know them either
        for (int pk : new int[]{204, 250}) {
            b = bot(c, "n14-" + pk);
            b.handshake(78, "botD", "localhost", 25565);
            b.read(3000);
            b.raw(pk == 204 ? new byte[]{(byte) 204, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0} : new byte[]{(byte) 250, 0, 1, 0, 97, 0, 0});
            b.read(2000);
            b.expectEof(3000);
            b.s.close();
        }
        // a doubled client status
        b = bot(c, "n15");
        b.handshake(78, "botE", "localhost", 25565);
        b.read(3000);
        b.reply(0);
        b.read(3000);
        b.status(0);
        b.status(0);
        settle(c);
        id = b.read(3000);
        if (id == 1) {
            b.close();
            count(c, base);
        } else {
            b.expectEof(3000);
            b.s.close();
        }
        // a client reply with the wrong nonce
        b = bot(c, "n16");
        b.handshake(78, "botF", "localhost", 25565);
        b.read(3000);
        b.reply(1);
        b.read(3000);
        b.read(1000);
        b.expectEof(3000);
        b.s.close();
        // a client reply that is no RSA block
        b = bot(c, "n17");
        b.handshake(78, "botG", "localhost", 25565);
        b.read(3000);
        b.reply(2);
        b.read(2000);
        b.expectEof(3000);
        b.s.close();
        // the pings: the 1.6 form, the 1.4 form (FE 01: the rest never comes), the oldest (FE alone), and a short 1.6 form with an old protocol byte
        b = bot(c, "n18");
        b.ping(78, "localhost", 25565);
        b.read(3000);
        b.expectEof(3000);
        b.s.close();
        b = bot(c, "n19");
        b.slow(40);
        b.raw(new byte[]{(byte) 254});
        b.read(5000);
        b.expectEof(3000);
        b.s.close();
        b = bot(c, "n20");
        b.slow(40);
        b.raw(new byte[]{(byte) 254, 1});
        b.read(5000);
        b.expectEof(3000);
        b.s.close();
        b = bot(c, "n21");
        b.ping(70, "localhost", 25565);
        b.read(1500);
        b.expectEof(3000);
        b.s.close();
        // a connection that says nothing after the handshake: "Took too long to log in" at the 601st tick
        b = bot(c, "n22");
        b.handshake(78, "botH", "localhost", 25565);
        b.read(3000);
        b.wait(700);
        b.read(3000);
        b.expectEof(3000);
        b.s.close();
        // a banned name (case does not matter), then pardoned
        console(c, "ban banned1");
        visit(c, "n23", "BANNED1", base);
        console(c, "pardon banned1");
        visit(c, "n23b", "banned1", base);
        // a banned address: every bot comes from 127.0.0.1
        console(c, "ban-ip 127.0.0.1 no bots");
        visit(c, "n24", "ipguy", base);
        console(c, "pardon-ip 127.0.0.1");
        // the white list
        console(c, "whitelist on");
        visit(c, "n25a", "stranger", base);
        console(c, "whitelist add listedguy");
        visit(c, "n25b", "listedguy", base);
        visit(c, "n25c", "Listedguy", base);
        console(c, "op opguy");
        visit(c, "n25d", "opguy", base);
        console(c, "whitelist add Mixed");
        visit(c, "n25e", "Mixed", base);
        visit(c, "n25f", "mixed", base);
        console(c, "whitelist off");
        // a name already in the game: the first is let go of, the second comes in
        LoginBot a = bot(c, "n26a");
        full(a, "dupA");
        LoginBot d = bot(c, "n26b");
        id = full(d, "DUPA");
        a.expectDisconnectIn("You logged in from another location", 5000);
        a.s.close();
        if (id == 1) d.close();
        else d.s.close();
        count(c, base);
        // a full server (3 players): two bots come in, the third is turned away, so is a second login of a name in the game
        LoginBot x = bot(c, "n27a");
        full(x, "fullA");
        LoginBot y = bot(c, "n27b");
        full(y, "fullB");
        count(c, base + 2);
        visit(c, "n27c", "fullC", base + 2);
        visit(c, "n27d", "FULLA", base + 2);
        x.close();
        y.close();
        count(c, base);
        // the same ping while players are in the game (the count it reports)
        x = bot(c, "n28a");
        full(x, "pingA");
        b = bot(c, "n28b");
        b.ping(78, "localhost", 25565);
        b.read(3000);
        b.expectEof(3000);
        b.s.close();
        x.close();
        count(c, base);
        c.lines.add("bact con done");
        // the first player's connection is ticked with the others while the bot waits (a keep-alive every 20 of its ticks): the packets it
        // logs in that time depend on how long the bot waited, and are left out
        for (int k = c.lines.size() - 1; k >= from; k--) {
            String l = c.lines.get(k);
            if (l.startsWith("sent ") || l.startsWith("sentx ")) c.lines.remove(k);
        }
    }
}
