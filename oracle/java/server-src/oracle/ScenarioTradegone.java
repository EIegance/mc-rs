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
 * Variant "tradegone" (T2, N2): a trader that leaves the world while its trade menu is open. The pen of {@link ScenarioTrade2} round the
 * player (emeralds and what villagers buy in the hotbar and inventory), a librarian and a farmer (adult, profession 0). The librarian's
 * menu is opened at 8 and the first offer is paid for; 9 ticks after the offers are planned (during the first offer's nine shift-clicks of the result; the offers have 7 uses, so the later ones lock) the villager is removed ({@code mkill},
 * {@code Entity.remove()}): the menu stays (the {@code IMerchant} object lives on - its customer is still the player), the rest of the
 * offers are selected and traded, every slot is picked up and put down and shift-clicked, the offers are selected (one out of range), and the
 * menu is closed. The farmer's menu goes the same way 12 ticks after.
 *
 * <p>Records as {@link ScenarioTrade2}: {@code vil}, {@code give}, {@code shuffleseed}, {@code hdiff}, D172's {@code wfill}, and {@code mkill}.
 */
final class ScenarioTradegone extends Scenario {
    static final long SHUFFLE_SEED = 20241L;
    static final int[] PROFS = {1, 0};
    static final int[][] SPOTS = {{-2, -2}, {2, 2}};
    int px, py, pz;
    int menuId = 0;
    int[] vid = new int[PROFS.length];
    int farmerAt = -1, closedAt = -1;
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
        closedAt = c.i;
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

    void load(Ctx c, int id) throws Exception {
        int s = find(c, id);
        if (s >= 0) click(c, s, 0, 0);
        else c.lines.add("noitem i:" + c.i + " i:" + id);
    }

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
            for (int k = 0; k < 9; k++) {
                at(t + 5 + k, new Step() { void run(Ctx c) throws Exception { click(c, 2, 0, 1); } });
            }
            at(t + 14, new Step() { void run(Ctx c) throws Exception { click(c, 0, 0, 0); } });
            at(t + 15, new Step() { void run(Ctx c) throws Exception { putBack(c); } });
            at(t + 16, new Step() { void run(Ctx c) throws Exception { click(c, 1, 0, 0); } });
            at(t + 17, new Step() { void run(Ctx c) throws Exception { putBack(c); } });
            t += 19;
        }
        return t;
    }

    VillagerEntity villager(Ctx c, int k) {
        return (VillagerEntity) entity(c, vid[k]);
    }

    /** After the plan: every slot picked up and put down again, every slot shift-clicked, the offers selected (one out of range). */
    int sweep(int start) {
        int t = start;
        for (int s = 0; s < 39; s++) {
            final int slot = s;
            at(t, new Step() { void run(Ctx c) throws Exception { click(c, slot, 0, 0); } });
            at(t + 1, new Step() { void run(Ctx c) throws Exception { click(c, slot, 0, 0); } });
            t += 2;
        }
        for (int s = 0; s < 39; s++) {
            final int slot = s;
            at(t, new Step() { void run(Ctx c) throws Exception { click(c, slot, 0, 1); } });
            t += 1;
        }
        for (int j = 0; j < 4; j++) {
            final int sel = j == 3 ? 9 : j;
            at(t, new Step() { void run(Ctx c) throws Exception { select(c, sel); } });
            at(t + 1, new Step() { void run(Ctx c) throws Exception { click(c, 2, 0, 1); } });
            t += 2;
        }
        return t;
    }

    /** A session of villager {@code who}: open at {@code open}, the first offer's clicks, the villager removed, the rest, the close. */
    void session(final int who, final int open) {
        at(open + 3, new Step() {
            void run(Ctx c) throws Exception {
                int end = plan(c, villager(c, who), c.i + 1);
                at(c.i + 9, new Step() {
                    void run(Ctx c) throws Exception {
                        VillagerEntity v = villager(c, who);
                        v.remove();
                        c.lines.add("mkill i:" + c.i + " i:" + v.networkId);
                    }
                });
                int done = sweep(end);
                at(done, new Step() { void run(Ctx c) throws Exception { close(c); } });
            }
        });
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) {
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
            }
        }
        if (c.i == 8) {
            at(8, new Step() { void run(Ctx c) throws Exception { open(c, vid[0]); } });
            session(0, 8);
        }
        // the farmer's session starts 12 ticks after the librarian's menu is closed
        if (farmerAt < 0 && closedAt > 0) {
            farmerAt = closedAt + 12;
            at(farmerAt, new Step() { void run(Ctx c) throws Exception { open(c, vid[1]); } });
            session(1, farmerAt);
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
