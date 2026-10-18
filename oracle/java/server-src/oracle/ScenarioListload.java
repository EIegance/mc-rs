package oracle;

import java.net.InetAddress;
import java.net.InetSocketAddress;

import net.minecraft.server.dedicated.DedicatedPlayerManager;

/**
 * Variant "listload" (S4, suite worldlistload): {@code DedicatedPlayerManager.<init>} reads {@code ops.txt}, {@code white-list.txt},
 * {@code banned-players.txt} and {@code banned-ips.txt} and writes them back normalized. At 2 the probe writes seed files with the odd
 * lines a hand-edited server has (comments, blank lines, CR / CR LF line ends, upper case and padding, a ban entry per format: with and
 * without a start date, an expiry in the far future, an expired one, unreadable dates, a pipe in the reason, a line too short) -
 * recorded as {@code seedfile u:<name> x:<bytes>} - builds a second manager over them and records the four files it left
 * ({@code file}: dates masked), then {@code canLogin} for a list of names and addresses, with the white list off and on
 * ({@code login i:enforced u:<name> u:<ip> u:<result or "null">}).
 */
final class ScenarioListload extends Scenario {
    boolean secondPlayer() {
        return false;
    }

    static String hexu(String s) {
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < s.length(); k++) u.append(String.format("%04x", (int) s.charAt(k)));
        return u.toString();
    }

    void seed(Ctx c, String name, String content) throws Exception {
        byte[] b = content.getBytes("ISO-8859-1");
        java.io.FileOutputStream fo = new java.io.FileOutputStream(new java.io.File(name));
        fo.write(b);
        fo.close();
        c.lines.add("seedfile " + hexu(name) + " " + ServerProbe.hex(b));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i != 2) return;
        seed(c, "ops.txt", "Alice\n  bob  \r\n\nCarol\rDave");
        seed(c, "white-list.txt", "Eve\n frank \n\nGRACE\r\n");
        seed(c, "banned-players.txt", "# a comment\n"
                + "Griefer|2020-01-01 10:00:00 +0000|Admin|Forever|Griefing\n"
                + "Spammer|2020-02-02 11:11:11 +0100|(Unknown)|2999-12-31 23:59:59 +0000|Spam until the far future\n"
                + "Expired|2019-01-01 00:00:00 +0000|Admin|2019-06-01 00:00:00 +0000|Old ban\n"
                + "x\n"
                + " ab \n"
                + "Short|garbage date|SomeSource|bad expiry|reason | with pipe\n"
                + "OnlyName|\n"
                + "Bar|2021-03-04 05:06:07 +0000\n"
                + "NoExpiry|2021-03-04 05:06:07 +0000|Admin||\n"
                + "ForeverLower|2021-03-04 05:06:07 +0000|Admin|forever|lower case\n"
                + "Lenient|2021-13-35 25:61:61 +0000|Admin|Forever|rolls over\n");
        seed(c, "banned-ips.txt", "127.0.0.1|2020-01-01 10:00:00 +0000|Admin|Forever|local\n10.0.0.1\n");
        DedicatedPlayerManager pm = new DedicatedPlayerManager(c.server);
        for (String f : new String[]{"ops.txt", "white-list.txt", "banned-players.txt", "banned-ips.txt"}) SProbe.fileRecord(c, f);
        String[] names = {"griefer", "GRIEFER", "Spammer", "Expired", "frank", " Frank ", "Eve", "eve", "GRACE", "grace", "alice", "Dave", "stranger", "OnlyName", "Bar", "Lenient", "x", "ab"};
        String[] ips = {"127.0.0.1", "10.0.0.1", "9.9.9.9"};
        for (int enforced = 0; enforced < 2; enforced++) {
            pm.setEnforceWhitelist(enforced == 1);
            for (String n : names) {
                for (String ip : ips) {
                    String r = pm.canLogin(new InetSocketAddress(InetAddress.getByAddress(parse(ip)), 25565), n);
                    c.lines.add("login i:" + enforced + " " + hexu(n) + " " + hexu(ip) + " " + hexu(r == null ? "null" : r));
                }
            }
        }
        // the names as the manager holds them, in the order it iterates them (what the next save would write)
        SProbe.fileRecord(c, "ops.txt");
    }

    static byte[] parse(String ip) {
        String[] p = ip.split("\\.");
        byte[] b = new byte[4];
        for (int k = 0; k < 4; k++) b[k] = (byte) Integer.parseInt(p[k]);
        return b;
    }
}
