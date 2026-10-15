package oracle;

import net.minecraft.scoreboard.SavedScoreboardData;
import net.minecraft.scoreboard.Scoreboard;
import net.minecraft.scoreboard.ScoreboardObjective;

/** What the scoreboard scenarios (sboard, sboard2) share: several chat lines per tick, the objectives' identity hashes, scoreboard.dat. */
abstract class SboardBase extends CmdBase {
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

    java.lang.reflect.Field savedField;

    /** {@code sbdirty i:tick z:flag}: whether the saved data was marked dirty since the last tick (the flag is reset here). */
    void dirty(Ctx c) throws Exception {
        if (savedField == null) {
            savedField = Names.field(net.minecraft.server.scoreboard.ServerScoreboard.class, "savedData");
            savedField.setAccessible(true);
        }
        SavedScoreboardData d = (SavedScoreboardData) savedField.get(c.world.getScoreboard());
        c.lines.add("sbdirty i:" + c.i + " z:" + (d.isDirty() ? 1 : 0));
        d.setDirty(false);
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
        c.lines.add("sbdirty2 i:" + c.i + " z:" + (d2.isDirty() ? 1 : 0));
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
}
