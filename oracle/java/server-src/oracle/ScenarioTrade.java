package oracle;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.world.village.trade.TradeOffer;
import net.minecraft.world.village.trade.TradeOffers;

/**
 * Variant "trade" (D150): trading with villagers. A farmer and a blacksmith stand beside the player, who carries emeralds
 * and what villagers buy. The player opens the farmer's menu (a right-click: the menu, then the offers as the plugin
 * message {@code MC|TrList}), and for some of its offers selects it ({@code MC|TrSel}), puts the payment into the input
 * slots, shift-clicks the result (a few times: the uses run out) and takes the payment back; the last offer's trade makes
 * the villager level up when the menu is closed (a new offer, more uses, a regeneration effect); the menu is opened again;
 * then the blacksmith's, with a few clicks that do not trade (the result slot refuses items, a number key, a drop).
 * Which offers a villager has come from its own Random, so the clicks are planned from them when its menu is open.
 *
 * <p>The static Random behind {@code Collections.shuffle(list)} (which the villagers' offers are shuffled with) is seeded
 * ({@code shuffleseed l:seed}).
 *
 * <p>Records {@code vil i:tick i:profession d:x d:y d:z f:yaw} (a villager placed), {@code give i:tick i:slot i:id i:count i:meta}
 * (the stacks the player is given).
 */
final class ScenarioTrade extends Scenario {
    static final long SHUFFLE_SEED = 20240L;
    int px, py, pz;
    int menuId = 0;
    int[] vid = new int[2];
    final Map<Integer, List<Step>> agenda = new HashMap<Integer, List<Step>>();

    abstract static class Step {
        abstract void run(Ctx c) throws Exception;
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

    /** Picks the stack of the item up and puts it into an input slot. */
    void load(Ctx c, int id, int input) throws Exception {
        int s = find(c, id);
        if (s >= 0) click(c, s, 0, 0);
        else c.lines.add("noitem i:" + c.i + " i:" + id);
    }

    /** What is on the cursor goes back where its kind is (or an empty slot). */
    void putBack(Ctx c) throws Exception {
        net.minecraft.item.ItemStack cur = c.p.inventory.getCursorItem();
        if (cur == null) return;
        // onto a stack of the same item that has room, else into an empty slot
        int s = -1;
        for (int k = 3; k < 39 && s < 0; k++) {
            ItemStack st = menuItem(c, k);
            if (st != null && st.id == cur.id && st.getMetadata() == cur.getMetadata() && st.size < st.getMaxSize()) s = k;
        }
        if (s < 0) s = firstEmpty(c);
        if (s >= 0) click(c, s, 0, 0);
    }

    /** Plans the clicks of the offers with the given indices, starting at a tick; returns the tick after. */
    int plan(Ctx c, net.minecraft.entity.living.mob.passive.VillagerEntity v, int start, int[] picks) {
        final TradeOffers offers = v.getOffers(c.p);
        c.lines.add("offers i:" + c.i + " i:" + offers.size());
        int t = start;
        for (int pick : picks) {
            final int j = pick < 0 ? offers.size() + pick : pick;
            if (j < 0 || j >= offers.size()) continue;
            final TradeOffer o = offers.get(j);
            final int primary = o.getPrimaryPayment().id;
            final int secondary = o.hasSecondaryPayment() ? o.getSecondaryPayment().id : -1;
            at(t, new Step() { void run(Ctx c) throws Exception { select(c, j); } });
            at(t + 1, new Step() { void run(Ctx c) throws Exception { load(c, primary, 0); } });
            at(t + 2, new Step() { void run(Ctx c) throws Exception { click(c, 0, 0, 0); } });
            if (secondary >= 0) {
                at(t + 3, new Step() { void run(Ctx c) throws Exception { load(c, secondary, 1); } });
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

    net.minecraft.entity.living.mob.passive.VillagerEntity villager(Ctx c, int k) {
        return (net.minecraft.entity.living.mob.passive.VillagerEntity) entity(c, vid[k]);
    }

    /** Opens villager {@code who}'s menu at tick {@code open} (the caller opened it when {@code first}), trades the picked offers, closes;
     * {@code rounds} sessions, each 50 ticks after the last; then (after the farmer's) the blacksmith's, with clicks that do not trade. */
    void session(final int who, final int open, final int[] picks, final int rounds, final int total) {
        at(open + 3, new Step() {
            void run(Ctx c) throws Exception {
                int end = plan(c, villager(c, who), c.i + 1, picks);
                at(end, new Step() { void run(Ctx c) throws Exception { close(c); } });
                if (rounds > 1) {
                    final int next = end + 50;
                    at(next, new Step() { void run(Ctx c) throws Exception { open(c, vid[who]); } });
                    session(who, next, picks, rounds - 1, total);
                } else if (who == 0) {
                    final int next = end + 10;
                    at(next, new Step() { void run(Ctx c) throws Exception { open(c, vid[1]); } });
                    session(1, next, new int[]{0, -1}, 3, total);
                } else {
                    // the last session of the blacksmith: clicks that do not trade, after its picks
                    at(end + 1, new Step() { void run(Ctx c) throws Exception { open(c, vid[1]); } });
                    at(end + 4, new Step() {
                        void run(Ctx c) throws Exception {
                            int e4 = c.i + 1;
                            // an item on the cursor onto the result slot, a number key, a drop of the result
                            at(e4, new Step() { void run(Ctx c) throws Exception { click(c, 30, 0, 0); } });
                            at(e4 + 1, new Step() { void run(Ctx c) throws Exception { click(c, 2, 0, 0); } });
                            at(e4 + 2, new Step() { void run(Ctx c) throws Exception { click(c, 30, 0, 0); } });
                            at(e4 + 3, new Step() { void run(Ctx c) throws Exception { select(c, 0); } });
                            at(e4 + 4, new Step() { void run(Ctx c) throws Exception { click(c, 31, 0, 0); } });
                            at(e4 + 5, new Step() { void run(Ctx c) throws Exception { click(c, 0, 0, 0); } });
                            at(e4 + 6, new Step() { void run(Ctx c) throws Exception { click(c, 2, 3, 2); } });
                            at(e4 + 7, new Step() { void run(Ctx c) throws Exception { click(c, 2, 0, 4); } });
                            at(e4 + 8, new Step() { void run(Ctx c) throws Exception { click(c, 0, 1, 0); } });
                            at(e4 + 10, new Step() { void run(Ctx c) throws Exception { close(c); } });
                        }
                    });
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
        }
        if (c.i == 2) {
            px = net.minecraft.util.math.MathHelper.floor(c.p.x);
            py = net.minecraft.util.math.MathHelper.floor(c.p.y);
            pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            // the stock: emeralds, what farmers and blacksmiths buy, tools to sell back
            int[][] stock = {{388, 64}, {296, 64}, {35, 64}, {365, 64}, {350, 64}, {13, 64}, {263, 64}, {265, 64}, {266, 64},
                    {264, 20}, {339, 64}, {340, 64}, {319, 64}, {363, 64}, {367, 64}, {295, 64}, {368, 16}, {361, 64},
                    {388, 64}, {388, 64}, {388, 64}};
            for (int k = 0; k < stock.length; k++) give(c, k, stock[k][0], stock[k][1], 0);
            // a farmer and a blacksmith on the nearest level spots
            int[][] spots = {{1, 0}, {0, 1}, {-1, 0}, {0, -1}, {1, 1}, {-1, 1}, {1, -1}, {-1, -1}};
            int[] profs = {0, 3};
            int fy = net.minecraft.util.math.MathHelper.floor(c.p.y);
            int k = 0;
            for (int[] o : spots) {
                if (k == profs.length) break;
                int bx = px + o[0], bz = pz + o[1];
                if (c.world.getSurfaceHeight(bx, bz) != fy) continue;
                net.minecraft.entity.living.mob.passive.VillagerEntity v = (net.minecraft.entity.living.mob.passive.VillagerEntity) net.minecraft.entity.Entities.create(120, c.world);
                v.setProfession(profs[k]);
                float yaw = 90.0F * k;
                v.setPositionAndAngles(bx + 0.5, fy, bz + 0.5, yaw, 0.0F);
                c.world.addEntity(v);
                vid[k] = v.networkId;
                c.lines.add("vil i:" + c.i + " i:" + profs[k] + " d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) fy))
                        + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)));
                k++;
            }
        }
        // the farmer: open, trade (the last offer's trade levels it up after the menu is closed), close; five times
        if (c.i == 6) {
            open(c, vid[0]);
            session(0, 6, new int[]{0, 1, 2, -1}, 5, 8);
        }
        if (c.i == 879) {
            // the villagers saved (Entity.writeNbt, uncompressed NbtIo bytes, UUIDs zeroed) and what reading that back and
            // saving again gives, as EntityNbtProbe records them
            int idx = 0;
            for (Object o : new ArrayList<Object>(c.world.entities)) {
                if (!(o instanceof net.minecraft.entity.living.mob.passive.VillagerEntity)) continue;
                net.minecraft.nbt.NbtCompound nb = new net.minecraft.nbt.NbtCompound();
                if (!((net.minecraft.entity.Entity) o).writeNbt(nb)) continue;
                EntityNbtProbe.zeroUuids(nb);
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                net.minecraft.nbt.NbtIo.write(nb, new java.io.DataOutputStream(bo));
                String again = "x:";
                net.minecraft.entity.Entity r = net.minecraft.entity.Entities.create(nb, c.world);
                if (r != null) {
                    net.minecraft.nbt.NbtCompound nb2 = new net.minecraft.nbt.NbtCompound();
                    if (r.writeNbt(nb2)) {
                        EntityNbtProbe.zeroUuids(nb2);
                        java.io.ByteArrayOutputStream bo2 = new java.io.ByteArrayOutputStream();
                        net.minecraft.nbt.NbtIo.write(nb2, new java.io.DataOutputStream(bo2));
                        again = ServerProbe.hex(bo2.toByteArray());
                    }
                }
                c.lines.add("entnbt i:879 i:" + idx + " " + ServerProbe.hex(bo.toByteArray()) + " " + again);
                idx++;
            }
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
