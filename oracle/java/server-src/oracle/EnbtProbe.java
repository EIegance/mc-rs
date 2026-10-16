package oracle;

import java.util.List;

import net.minecraft.entity.Entity;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;

/**
 * The per-tick entity state record next to {@code estate}: {@code enbt i:tick i:networkId l:hash}, the FNV-1a 64 hash of the
 * entity's {@code Entity.writeNbt} compound (uncompressed NbtIo bytes, UUIDs zeroed, its Riding chain included), so health,
 * fire, air, age, hurt / death time, potion effects, the data-watcher-backed fields and the rest of what a save holds are
 * compared every tick even when no packet shows them. An entity without a saved form (removed, no registry id) has no record.
 * With the environment variable {@code ORACLE_ENBTFULL=<from>-<to>} (ticks) the full bytes of those ticks are recorded too
 * ({@code enbtfull i:tick i:networkId x:bytes}) so a mismatch can be read key by key.
 */
final class EnbtProbe {
    private static final int FROM, TO;
    static {
        int a = -1, b = -2;
        String s = System.getenv("ORACLE_ENBTFULL");
        if (s != null && s.contains("-")) {
            a = Integer.parseInt(s.substring(0, s.indexOf('-')));
            b = Integer.parseInt(s.substring(s.indexOf('-') + 1));
        }
        FROM = a;
        TO = b;
    }

    private EnbtProbe() {}

    /**
     * The order of an attribute's modifiers is the iteration order of a HashSet of AttributeModifier, hashed by the modifier's
     * random UUID: not the same from one run to the next, so it cannot be recorded. Each Modifiers list (also in the Riding
     * chain) is sorted by (Operation, Name, Amount) before the hash; the port's list is sorted the same way.
     */
    static void canon(NbtCompound c) {
        if (c.contains("Attributes")) {
            net.minecraft.nbt.NbtList attrs = c.getList("Attributes");
            for (int i = 0; i < attrs.size(); i++) {
                NbtCompound a = (NbtCompound) attrs.get(i);
                if (!a.contains("Modifiers")) continue;
                net.minecraft.nbt.NbtList ml = a.getList("Modifiers");
                List<NbtCompound> l = new java.util.ArrayList<NbtCompound>();
                for (int j = 0; j < ml.size(); j++) l.add((NbtCompound) ml.get(j));
                java.util.Collections.sort(l, new java.util.Comparator<NbtCompound>() {
                    public int compare(NbtCompound x, NbtCompound y) {
                        int r = Integer.compare(x.getInt("Operation"), y.getInt("Operation"));
                        if (r == 0) r = x.getString("Name").compareTo(y.getString("Name"));
                        if (r == 0) r = Double.compare(x.getDouble("Amount"), y.getDouble("Amount"));
                        return r;
                    }
                });
                net.minecraft.nbt.NbtList nl = new net.minecraft.nbt.NbtList();
                for (NbtCompound m : l) nl.addElement(m);
                a.put("Modifiers", nl);
            }
        }
        if (c.contains("Riding")) canon(c.getCompound("Riding"));
    }

    /** Records {@code <op> i:tick i:networkId l:hash} for the entity (op "enbt", "nenbt", "xenbt"). */
    static void record(List<String> lines, String op, int tick, Entity e) {
        // a leash knot is never saved by its chunk (writeNbtIfNotMount is false); the port has no saved form for it
        if (e instanceof net.minecraft.entity.decoration.LeadKnotEntity) return;
        if (System.getenv("ORACLE_NOENBT") != null) return;
        NbtCompound c = new NbtCompound();
        if (e.removed || !e.writeNbt(c)) return;
        EntityNbtProbe.zeroUuids(c);
        canon(c);
        emit(lines, op, tick, e.networkId, c);
    }

    /**
     * The player's record {@code <op> i:tick i:networkId l:hash} (op "pnbt", "npnbt", "xpnbt"): the hash of
     * {@code writeNbtWithoutId} (the save data of players/NAME.dat, its Riding chain included), UUIDs zeroed (the player's own and
     * the attribute modifiers'), Modifiers sorted like the entities'. Nothing else in a player's data depends on the run: the
     * inventory, the abilities, the hunger and the effects are plain state. Writing the data renames the stacks' tags of the
     * inventory (main slots, armour) and the ender chest, like the periodic save does: the port replays it (touch_player_tags).
     */
    static void recordPlayer(List<String> lines, String op, int tick, Entity p) {
        NbtCompound c = new NbtCompound();
        p.writeNbtWithoutId(c);
        EntityNbtProbe.zeroUuids(c);
        canon(c);
        emit(lines, op, tick, p.networkId, c);
    }

    /** Whether the players' hash is recorded for this scenario: the scenario opts in, or ORACLE_PNBT is set. */
    static boolean pnbt(Scenario scn) {
        return System.getenv("ORACLE_PNBT") != null || (scn != null && scn.pnbt());
    }

    private static void emit(List<String> lines, String op, int tick, int networkId, NbtCompound c) {
        byte[] bytes;
        try {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            NbtIo.write(c, new java.io.DataOutputStream(bo));
            bytes = bo.toByteArray();
        } catch (java.io.IOException ex) {
            throw new RuntimeException(ex);
        }
        long h = 0xcbf29ce484222325L;
        for (byte b : bytes) {
            h ^= (b & 0xffL);
            h *= 0x100000001b3L;
        }
        lines.add(op + " i:" + tick + " i:" + networkId + " l:" + h);
        if (tick >= FROM && tick <= TO) lines.add(op + "full i:" + tick + " i:" + networkId + " " + ServerProbe.hex(bytes));
    }
}
