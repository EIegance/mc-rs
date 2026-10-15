package oracle;

import net.minecraft.scoreboard.SavedScoreboardData;
import net.minecraft.scoreboard.Scoreboard;
import net.minecraft.scoreboard.ScoreboardObjective;

/**
 * Variant "sboard" (D22x, the scoreboard): {@code /scoreboard} in all its forms - objectives (add with every criterion, the
 * errors, list, remove, setdisplay in each slot and every combination of them), players (set, add, remove, reset, list,
 * the errors, selectors), teams (add, remove, empty, join, leave, list, option color / friendlyfire / seeFriendlyInvisibles,
 * the errors, joining a team that does not exist), the packets 206 / 207 / 208 / 209 these send, what a joining player
 * (probe2 at 40) is sent, the selector arguments {@code score_x}, {@code score_x_min} and {@code team}, display names
 * (a team's prefix and suffix) in {@code /say} and in chat, the tab completion of {@code /scoreboard}, and the file
 * {@code scoreboard.dat} (recorded as {@code sbnbt i:tick x:<NBT>}, and as read back and written again by a plain
 * Scoreboard, {@code sbnbt2}). {@code objhash i:tick u:<name> i:hash} records the identity hash code of each objective
 * (the key of a player's score map) as it is first seen. The first player is an operator through the console; probe2 is
 * an operator from 45.
 */
final class ScenarioSboard extends CmdBase {
    final java.util.Set<Integer> seen = new java.util.HashSet<Integer>();

    static String u(String s) {
        StringBuilder b = new StringBuilder("u:");
        for (int k = 0; k < s.length(); k++) b.append(String.format("%04x", (int) s.charAt(k)));
        return b.toString();
    }

    /** Several chat lines of probe in one tick (the packets queue in order). */
    void many(Ctx c, int tick, String... lines) throws Exception {
        for (String l : lines) chat(c, tick, l);
    }

    /** Records the identity hash code of each objective the first time it is seen. */
    void scan(Ctx c) {
        for (Object o : c.world.getScoreboard().getObjectives()) {
            ScoreboardObjective ob = (ScoreboardObjective) o;
            int h = System.identityHashCode(ob);
            if (seen.add(h)) c.lines.add("objhash i:" + c.i + " " + u(ob.getName()) + " i:" + h);
        }
    }

    /** scoreboard.dat as the server would write it, and as a plain Scoreboard reads and writes it again. */
    void dump(Ctx c, int tick) throws Exception {
        if (c.i != tick) return;
        SavedScoreboardData d = new SavedScoreboardData();
        d.setScoreboard(c.world.getScoreboard());
        net.minecraft.nbt.NbtCompound n = new net.minecraft.nbt.NbtCompound();
        d.writeNbt(n);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        byte[] bytes = bo.toByteArray();
        c.lines.add("sbnbt i:" + c.i + " " + ServerProbe.hex(bytes));
        net.minecraft.nbt.NbtCompound read = net.minecraft.nbt.NbtIo.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bytes)));
        Scoreboard plain = new Scoreboard();
        SavedScoreboardData d2 = new SavedScoreboardData();
        d2.setScoreboard(plain);
        d2.readNbt(read);
        net.minecraft.nbt.NbtCompound n2 = new net.minecraft.nbt.NbtCompound();
        d2.writeNbt(n2);
        java.io.ByteArrayOutputStream bo2 = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n2, new java.io.DataOutputStream(bo2));
        c.lines.add("sbnbt2 i:" + c.i + " " + ServerProbe.hex(bo2.toByteArray()));
        // the identity hashes of the objectives the plain Scoreboard made (the order of a player's scores in the file)
        for (Object o : plain.getObjectives()) {
            ScoreboardObjective ob = (ScoreboardObjective) o;
            c.lines.add("objhash2 i:" + c.i + " " + u(ob.getName()) + " i:" + System.identityHashCode(ob));
        }
    }

    void before(Ctx c) throws Exception {
        start(c);
        scan(c);
        console(c, 3, "op probe");
        // ---- usage errors and empty lists
        many(c, 4, "/scoreboard", "/scoreboard objectives", "/scoreboard objectives list");
        many(c, 5, "/scoreboard players list", "/scoreboard teams list", "/scoreboard players", "/scoreboard teams", "/scoreboard foo");
        // ---- objectives of every criterion, and what is refused
        many(c, 6, "/scoreboard objectives add kills dummy", "/scoreboard objectives add hp health Hit Points", "/scoreboard objectives add deaths deathCount Deaths");
        many(c, 7, "/scoreboard objectives add pk playerKillCount", "/scoreboard objectives add tk totalKillCount", "/scoreboard objectives add kills dummy", "/scoreboard objectives add bad foo");
        many(c, 8, "/scoreboard objectives add averyveryverylongname dummy", "/scoreboard objectives add x dummy aaaaaaaaaabbbbbbbbbbccccccccccdddd", "/scoreboard objectives add one", "/scoreboard objectives list");
        // ---- the sidebar and scores
        many(c, 9, "/scoreboard objectives setdisplay sidebar kills");
        many(c, 10, "/scoreboard players set probe kills 5", "/scoreboard players add probe kills 3", "/scoreboard players remove probe kills 2");
        many(c, 11, "/scoreboard players set Alice kills 10", "/scoreboard players set Bob kills -4", "/scoreboard players add Alice kills 0", "/scoreboard players set probe hp 5");
        many(c, 12, "/scoreboard players set probe nope 1", "/scoreboard players set probe kills abc", "/scoreboard players list", "/scoreboard players list probe", "/scoreboard players list Nobody");
        many(c, 13, "/scoreboard objectives setdisplay list deaths", "/scoreboard players set probe deaths 2", "/scoreboard objectives setdisplay belowName hp");
        many(c, 14, "/scoreboard objectives setdisplay bogus kills", "/scoreboard objectives setdisplay sidebar nope", "/scoreboard objectives setdisplay a b c", "/scoreboard objectives setdisplay");
        // ---- teams
        many(c, 15, "/scoreboard teams add red Red Team", "/scoreboard teams add blue", "/scoreboard teams add red", "/scoreboard teams add toolongteamname_xxxx", "/scoreboard teams add green aaaaaaaaaabbbbbbbbbbccccccccccdddd");
        many(c, 16, "/scoreboard teams list", "/scoreboard teams join red probe Alice Bob", "/scoreboard teams join blue Carol", "/scoreboard teams list red", "/scoreboard teams list blue");
        many(c, 17, "/scoreboard teams join red probe2", "/scoreboard teams join blue probe");
        many(c, 18, "/scoreboard teams join red probe", "/scoreboard teams option red color red", "/scoreboard teams option red friendlyfire false", "/scoreboard teams option red seeFriendlyInvisibles false");
        many(c, 19, "/scoreboard teams option red color bold", "/scoreboard teams option red color nope", "/scoreboard teams option red color", "/scoreboard teams option red friendlyfire", "/scoreboard teams option red friendlyfire maybe",
                "/scoreboard teams option red bogus x", "/scoreboard teams option nosuch color red", "/scoreboard teams option red");
        many(c, 20, "/scoreboard teams option red color red", "/scoreboard teams join nosuch Dave", "/scoreboard teams join red Dave", "/scoreboard teams join nosuch Dave");
        many(c, 21, "/scoreboard teams leave Dave Zed", "/scoreboard teams leave Bob", "/scoreboard teams leave");
        many(c, 22, "/scoreboard teams join red", "/scoreboard teams join", "/scoreboard teams leave Carol Alice");
        many(c, 23, "/scoreboard teams join red Alice Carol Bob", "/scoreboard teams empty blue", "/scoreboard teams remove green");
        many(c, 24, "/scoreboard players reset Bob", "/scoreboard players reset Nobody", "/scoreboard players reset", "/scoreboard teams option red friendlyfire true");
        many(c, 25, "/scoreboard teams option red friendlyfire false", "/scoreboard teams option red seeFriendlyInvisibles true", "/scoreboard teams option red SEEFRIENDLYINVISIBLES false");
        dump(c, 39);
        // ---- probe2 joins at 40 (the teams, the sidebar, the list and the below-name objective are sent to it); an operator at 45
        console(c, 45, "op probe2");
        chat2(c, 46, "/scoreboard players list probe2");
        chat2(c, 46, "/scoreboard teams leave");
        chat2(c, 46, "/scoreboard teams join blue");
        // ---- selectors: the scores and the team
        many(c, 47, "/say @a[score_kills_min=3]", "/say @a[score_kills=2]", "/say @a[score_kills_min=1,score_kills=7]");
        many(c, 48, "/say @a[score_nope=1]", "/say @p[team=red]", "/say @a[team=!red]", "/say @a[team=blue]", "/say @a[team=]");
        many(c, 49, "/say @a[score_hp_min=1]", "/say @a[score_deaths_min=1,team=blue]");
        many(c, 50, "/scoreboard players list probe", "/scoreboard players list probe2", "/scoreboard players list");
        many(c, 51, "/scoreboard players set @a deaths 7", "/scoreboard players add @p kills 1", "/scoreboard teams join red @a[team=!blue]");
        many(c, 52, "/scoreboard teams join red @a[team=!red]", "/scoreboard teams list red", "/scoreboard teams leave @p");
        many(c, 53, "/scoreboard teams join blue @e", "/scoreboard teams join blue @a[score_nope=0]", "/scoreboard players set @r[team=blue] kills 3", "/scoreboard players list @a[team=blue]");
        console(c, 54, "scoreboard players set Console kills 1");
        console(c, 55, "scoreboard teams leave");
        console(c, 56, "scoreboard teams join red");
        console(c, 57, "scoreboard teams join red probe2");
        console(c, 58, "scoreboard players list Console");
        // ---- the display slots in every combination
        many(c, 60, "/scoreboard objectives setdisplay list kills");
        many(c, 61, "/scoreboard objectives setdisplay sidebar deaths");
        many(c, 62, "/scoreboard objectives setdisplay list");
        many(c, 63, "/scoreboard objectives setdisplay sidebar");
        many(c, 64, "/scoreboard objectives setdisplay sidebar tk", "/scoreboard objectives setdisplay belowName tk");
        many(c, 65, "/scoreboard players set probe tk 4", "/scoreboard players set probe pk 4");
        many(c, 66, "/scoreboard objectives remove tk");
        many(c, 67, "/scoreboard objectives remove nosuch", "/scoreboard objectives remove");
        many(c, 68, "/scoreboard objectives setdisplay sidebar kills", "/scoreboard objectives setdisplay belowName hp");
        many(c, 69, "/scoreboard players set probe kills 12", "/scoreboard players set Alice kills 12", "/scoreboard players set Zed kills -2");
        dump(c, 70);
        many(c, 71, "/scoreboard players reset probe", "/scoreboard players reset Ghost", "/scoreboard players list");
        // ---- a team's prefix and suffix in the names of /say and of chat
        many(c, 75, "/scoreboard teams option red color green", "/say @a", "/say @p");
        chat(c, 76, "hello world");
        chat2(c, 77, "hi there");
        many(c, 78, "/scoreboard teams remove red");
        chat(c, 79, "after the team is gone");
        many(c, 80, "/scoreboard teams add yellow Y", "/scoreboard teams join yellow probe probe2", "/scoreboard teams option yellow seeFriendlyInvisibles true", "/scoreboard teams empty yellow", "/scoreboard teams remove yellow");
        many(c, 81, "/scoreboard teams add pre", "/scoreboard teams join pre probe", "/scoreboard teams option pre color underline");
        chat(c, 82, "underlined");
        many(c, 83, "/scoreboard teams option pre color reset", "/scoreboard teams leave probe");
        // ---- tab completion
        String[] tabs = {
            "/scoreboard ", "/scoreboard o", "/scoreboard p", "/scoreboard t", "/scoreboard objectives ", "/scoreboard objectives a", "/scoreboard objectives add x ", "/scoreboard objectives add x d",
            "/scoreboard objectives remove ", "/scoreboard objectives remove k", "/scoreboard objectives setdisplay ", "/scoreboard objectives setdisplay s", "/scoreboard objectives setdisplay sidebar ",
            "/scoreboard objectives setdisplay sidebar h", "/scoreboard players ", "/scoreboard players set ", "/scoreboard players set pro", "/scoreboard players set probe ", "/scoreboard players add probe k",
            "/scoreboard players remove probe ", "/scoreboard players reset ", "/scoreboard players reset A", "/scoreboard players list ", "/scoreboard players list P", "/scoreboard teams ", "/scoreboard teams join ",
            "/scoreboard teams join b", "/scoreboard teams join blue ", "/scoreboard teams join blue p", "/scoreboard teams leave ", "/scoreboard teams leave pro", "/scoreboard teams empty ", "/scoreboard teams empty b",
            "/scoreboard teams option ", "/scoreboard teams option blue ", "/scoreboard teams option blue c", "/scoreboard teams option blue color ", "/scoreboard teams option blue color d",
            "/scoreboard teams option blue friendlyfire ", "/scoreboard teams option blue seeFriendlyInvisibles t", "/scoreboard teams list b", "/scoreboard teams remove ", "/scoreboard teams add ",
            "/scoreboard teams bogus ", "/scoreboard bogus ", "/scoreboard objectives bogus ", "/scoreboard players bogus "
        };
        for (int k = 0; k < tabs.length; k++) suggest(c, 90 + k, tabs[k]);
        dump(c, 150);
    }
}
