package oracle;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

import net.minecraft.entity.living.mob.passive.VillagerEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.util.math.MathHelper;
import net.minecraft.world.village.trade.TradeOffer;
import net.minecraft.world.village.trade.TradeOffers;

/**
 * S5 (G16): villager trades of the professions {@link ScenarioTrade} does not cover. A walled pen (interior 7 x 4 x 7) round the player, who
 * carries emeralds and what villagers buy and sell back; eight villagers stand in it: professions 1 (librarian), 2 (priest), 4 (butcher), twice,
 * then two children (professions 0 and 3: the menu does not open for a child). One after the other each is opened (the menu, then the
 * offers as the plugin message {@code MC|TrList}) three times, 40-odd ticks apart; in every session each offer there is is selected
 * ({@code MC|TrSel}), paid for (the input slots), and shift-clicked three times, so that after the third session the offers are used up
 * (locked), the last offer's trade made the villager level up (a new offer, more uses) and the next session trades that one too. The static
 * Random behind {@code Collections.shuffle(list)} is seeded as in {@link ScenarioTrade} ({@code shuffleseed}).
 *
 * <p>Records: {@code vil i:tick i:profession d:x d:y d:z f:yaw}, {@code vilbaby i:tick i:index}, {@code give i:tick i:slot i:id i:count i:meta},
 * {@code offers i:tick i:n}, D172's {@code wfill}, {@code hdiff}.
 */
final class ScenarioTrade2 extends Scenario {
    static final long SHUFFLE_SEED = 20241L;
    /** The villagers' professions, in order. */
    static final int[] PROFS = {1, 2, 4, 1, 2, 4, 0, 3};
    static final int[][] SPOTS = {{-2, -2}, {0, -2}, {2, -2}, {-2, 2}, {0, 2}, {2, 2}, {-2, 0}, {2, 0}};
    static final int SESSIONS = 3;
    /** The ticks one adult villager takes at most (the sessions with up to four offers each). */
    static final int SLOT = 220;
    static final int START = 8;
    int px, py, pz;
    int menuId = 0;
    int[] vid = new int[PROFS.length];
    final Map<Integer, List<Step>> agenda = new HashMap<Integer, List<Step>>();

    abstract static class Step {
        abstract void run(Ctx c) throws Exception;
    }

    static int ticks() {
        return START + 6 * SLOT + 40 + 20;
    }

    void at(int tick, Step s) {
        List<Step> l = agenda.get(tick);
        if (l == null) {
            l = new ArrayList<Step>();
            agenda.put(tick, l);
        }
        l.add(s);
    }

    void give(Ctx c, int slot, int id, int count, int meta) {
        c.p.inventory.items[slot] = new ItemStack(id, count, meta);
        c.lines.add("give i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + meta);
    }

    ItemStack menuItem(Ctx c, int slot) {
        if (slot < 0 || slot >= c.p.menu.slots.size()) return null;
        ItemStack s = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
        return s == null ? null : s.copy();
    }

    void click(Ctx c, int slot, int button, int mode) throws Exception {
        // a click the server refused leaves the menu unsynced until the client answers (the confirmation of that click)
        if (!c.p.menu.isSynced(c.p)) {
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.InventoryMenuConfirmPacket(menuId, PlayerProbe.interaction, true));
        }
        ItemStack expect = (mode == 0 || mode == 1) ? menuItem(c, slot) : null;
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.clickPacket(menuId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void close(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId));
    }

    void open(Ctx c, int villager) throws Exception {
        interact(c, villager, 0);
        menuId = menuId % 100 + 1;
    }

    void select(Ctx c, int index) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeInt(index);
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CustomPayloadPacket("MC|TrSel", bo.toByteArray()));
    }

    /** The first menu slot (3 .. 38: the player's) holding the item, or -1. */
    int find(Ctx c, int id) {
        for (int s = 3; s < 39; s++) {
            ItemStack st = menuItem(c, s);
            if (st != null && st.id == id) return s;
        }
        return -1;
    }

    int firstEmpty(Ctx c) {
        for (int s = 3; s < 39; s++) {
            if (menuItem(c, s) == null) return s;
        }
        return -1;
    }

    /** Picks the stack of the item up. */
    void load(Ctx c, int id) throws Exception {
        int s = find(c, id);
        if (s >= 0) click(c, s, 0, 0);
        else c.lines.add("noitem i:" + c.i + " i:" + id);
    }

    /** What is on the cursor goes back where its kind is (or an empty slot). */
    void putBack(Ctx c) throws Exception {
        ItemStack cur = c.p.inventory.getCursorItem();
        if (cur == null) return;
        int s = -1;
        for (int k = 3; k < 39 && s < 0; k++) {
            ItemStack st = menuItem(c, k);
            if (st != null && st.id == cur.id && st.getMetadata() == cur.getMetadata() && st.size < st.getMaxSize()) s = k;
        }
        if (s < 0) s = firstEmpty(c);
        if (s >= 0) click(c, s, 0, 0);
    }

    /** Plans the clicks of every offer, starting at a tick; returns the tick after. */
    int plan(Ctx c, VillagerEntity v, int start) {
        final TradeOffers offers = v.getOffers(c.p);
        c.lines.add("offers i:" + c.i + " i:" + offers.size());
        int t = start;
        for (int pick = 0; pick < offers.size(); pick++) {
            final int j = pick;
            final TradeOffer o = offers.get(j);
            final int primary = o.getPrimaryPayment().id;
            final int secondary = o.hasSecondaryPayment() ? o.getSecondaryPayment().id : -1;
            at(t, new Step() { void run(Ctx c) throws Exception { select(c, j); } });
            at(t + 1, new Step() { void run(Ctx c) throws Exception { load(c, primary); } });
            at(t + 2, new Step() { void run(Ctx c) throws Exception { click(c, 0, 0, 0); } });
            if (secondary >= 0) {
                at(t + 3, new Step() { void run(Ctx c) throws Exception { load(c, secondary); } });
                at(t + 4, new Step() { void run(Ctx c) throws Exception { click(c, 1, 0, 0); } });
            }
            for (int k = 0; k < 3; k++) {
                at(t + 5 + k, new Step() { void run(Ctx c) throws Exception { click(c, 2, 0, 1); } });
            }
            at(t + 8, new Step() { void run(Ctx c) throws Exception { click(c, 0, 0, 0); } });
            at(t + 9, new Step() { void run(Ctx c) throws Exception { putBack(c); } });
            at(t + 10, new Step() { void run(Ctx c) throws Exception { click(c, 1, 0, 0); } });
            at(t + 11, new Step() { void run(Ctx c) throws Exception { putBack(c); } });
            t += 13;
        }
        return t;
    }

    VillagerEntity villager(Ctx c, int k) {
        return (VillagerEntity) entity(c, vid[k]);
    }

    /** A session of villager {@code who}: open at {@code open}, trade everything at +3, close, the next session 40 ticks later. */
    void session(final int who, final int open, final int left) {
        at(open + 3, new Step() {
            void run(Ctx c) throws Exception {
                int end = plan(c, villager(c, who), c.i + 1);
                at(end, new Step() { void run(Ctx c) throws Exception { close(c); } });
                if (left > 1) {
                    final int next = end + 40;
                    at(next, new Step() { void run(Ctx c) throws Exception { open(c, vid[who]); } });
                    session(who, next, left - 1);
                }
            }
        });
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) {
            // Collections.shuffle(list) uses a static Random that vanilla seeds from the clock: pinned
            java.lang.reflect.Field f = java.util.Collections.class.getDeclaredField("r");
            f.setAccessible(true);
            f.set(null, new java.util.Random(SHUFFLE_SEED));
            c.lines.add("shuffleseed l:" + SHUFFLE_SEED);
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 4, py - 1, pz - 4, px + 4, py + 4, pz + 4, 1, 0);
            D172.fill(c, px - 3, py, pz - 3, px + 3, py + 3, pz + 3, 0, 0);
            // the stock: emeralds, what librarians, priests and butchers buy, tools to enchant, books
            int[][] stock = {{388, 64}, {388, 64}, {388, 64}, {388, 64}, {339, 64}, {339, 64}, {340, 64}, {340, 64}, {387, 4}, {263, 64}, {319, 64},
                    {363, 64}, {267, 8}, {276, 8}, {307, 8}, {311, 8}, {258, 8}, {279, 8}, {257, 8}, {278, 8}, {388, 64}, {388, 64}, {339, 64}, {263, 64},
                    {319, 64}, {363, 64}, {340, 64}};
            for (int k = 0; k < stock.length; k++) give(c, k, stock[k][0], stock[k][1], 0);
            for (int k = 0; k < PROFS.length; k++) {
                VillagerEntity v = (VillagerEntity) net.minecraft.entity.Entities.create(120, c.world);
                v.setProfession(PROFS[k]);
                float yaw = 45.0F * k;
                double x = px + SPOTS[k][0] + 0.5, z = pz + SPOTS[k][1] + 0.5;
                v.setPositionAndAngles(x, py, z, yaw, 0.0F);
                c.world.addEntity(v);
                vid[k] = v.networkId;
                c.lines.add("vil i:" + c.i + " i:" + PROFS[k] + " d:" + Long.toHexString(Double.doubleToRawLongBits(x)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) py))
                        + " d:" + Long.toHexString(Double.doubleToRawLongBits(z)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)));
                if (k >= 6) {
                    v.setBreedingAge(-24000);
                    c.lines.add("vilbaby i:" + c.i + " i:" + k);
                }
            }
        }
        // each adult villager in its slot of SLOT ticks; the children's menus (refused) after them
        if (c.i == START) {
            for (int k = 0; k < 6; k++) {
                final int who = k;
                final int open = START + k * SLOT;
                at(open, new Step() { void run(Ctx c) throws Exception { open(c, vid[who]); } });
                session(who, open, SESSIONS);
            }
            final int childAt = START + 6 * SLOT;
            at(childAt, new Step() { void run(Ctx c) throws Exception { open(c, vid[6]); } });
            at(childAt + 20, new Step() { void run(Ctx c) throws Exception { open(c, vid[7]); } });
        }
        List<Step> steps = agenda.remove(c.i);
        if (steps != null) {
            for (Step s : steps) s.run(c);
        }
    }

    @Override
    boolean pnbt() {
        return true;
    }
}
