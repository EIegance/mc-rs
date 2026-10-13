package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.network.packet.CustomPayloadPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "beacon" (D164): a beacon over a pyramid that grows from one layer to four (iron, gold, diamond and emerald
 * blocks). Every 80 ticks it measures the pyramid and gives its primary (and secondary) effect to the players in range;
 * the effects are chosen through the beacon menu (a payment item shift-clicked in, then the {@code MC|Beacon} payload with
 * the two effect ids: speed at one layer, resistance at two, a strength that two layers do not allow (nothing is chosen),
 * strength at three, regeneration with speed at four, speed twice (amplifier 1), haste). A block set above the beacon
 * takes its sky access away (it goes inactive: no more effects). A second player (joined at 40) is in range too. Gives
 * are recorded as {@code give}, levels as {@code xplevels}, blocks as {@code wfill}.
 */
final class ScenarioBeacon extends Scenario {
    static final int OPEN = 1, CLICK = 2, CLOSE = 3, SET = 4, PAYLOAD = 5, LAYER = 6, ROOF = 7;
    /** The first hotbar slot of a 1 + 36 slot menu. */
    static final int H = 28;
    /** The materials of the layers. */
    static final int[] LAYER_BLOCK = {42, 41, 57, 133};

    int px, py, pz, bx, by, bz;
    int menuId = 0;
    final List<int[]> script = new ArrayList<int[]>();

    void add(int tick, int op, int a, int b, int c) {
        script.add(new int[]{tick, op, a, b, c});
    }

    ScenarioBeacon() {
        // single payment items in the hotbar
        add(4, SET, 0, 265, 1);
        add(4, SET, 1, 388, 1);
        add(4, SET, 2, 266, 1);
        add(4, SET, 3, 264, 1);
        add(4, SET, 4, 265, 1);
        add(4, SET, 5, 265, 1);
        add(4, SET, 6, 266, 1);
        add(4, SET, 7, 388, 1);
        add(4, SET, 8, 264, 1);
        // one layer is there from the start; the menu is used once the pyramid has been measured
        add(100, OPEN, 0, 0, 0);
        add(104, CLICK, H, 0, 1);
        add(106, PAYLOAD, 1, 0, 0);
        add(110, CLOSE, 0, 0, 0);
        // the second layer: strength is not allowed with two layers (nothing is chosen, the payment is used up all the
        // same), then resistance
        add(112, LAYER, 2, 0, 0);
        add(200, OPEN, 0, 0, 0);
        add(204, CLICK, H + 1, 0, 1);
        add(206, PAYLOAD, 5, 0, 0);
        add(210, CLOSE, 0, 0, 0);
        add(212, OPEN, 0, 0, 0);
        add(214, CLICK, H + 2, 0, 1);
        add(216, PAYLOAD, 11, 0, 0);
        add(220, CLOSE, 0, 0, 0);
        // the third layer: strength
        add(222, LAYER, 3, 0, 0);
        add(300, OPEN, 0, 0, 0);
        add(304, CLICK, H + 3, 0, 1);
        add(306, PAYLOAD, 5, 0, 0);
        add(310, CLOSE, 0, 0, 0);
        // the fourth layer: speed with regeneration as the second effect (regeneration cannot be the first)
        add(312, LAYER, 4, 0, 0);
        add(400, OPEN, 0, 0, 0);
        add(404, CLICK, H + 4, 0, 1);
        add(406, PAYLOAD, 1, 10, 0);
        add(410, CLOSE, 0, 0, 0);
        // speed twice: amplifier 1; the payment shift-clicked out again first (nothing was used: the slot is empty)
        add(480, OPEN, 0, 0, 0);
        add(484, CLICK, H + 5, 0, 1);
        add(486, PAYLOAD, 1, 1, 0);
        add(490, CLOSE, 0, 0, 0);
        // haste with resistance
        add(560, OPEN, 0, 0, 0);
        add(564, CLICK, H + 6, 0, 1);
        add(566, PAYLOAD, 3, 11, 0);
        add(570, CLOSE, 0, 0, 0);
        // a payload without a payment in the slot does nothing
        add(572, OPEN, 0, 0, 0);
        add(574, PAYLOAD, 1, 1, 0);
        add(576, CLOSE, 0, 0, 0);
        // the sky is shut out
        add(640, ROOF, 0, 0, 0);
    }

    void open(Ctx c) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(bx, by, bz, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 1.0F, 0.5F));
        menuId = menuId % 100 + 1;
    }

    /** A click in the open menu; modes 0 and 1 carry the stack the client sees in the slot. */
    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(menuId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void layer(Ctx c, int n) {
        // the n-th layer below the beacon: a (2n + 1) square
        PotionUtil.fill(c, bx - n, by - n, bz - n, bx + n, by - n, bz + n, LAYER_BLOCK[n - 1], 0);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            bx = px + 3;
            by = py + 2;
            bz = pz + 3;
            // the sky above the beacon is clear, the pyramid area cleared
            PotionUtil.fill(c, bx - 5, py, bz - 5, bx + 5, py + 40, bz + 5, 0, 0);
            PotionUtil.fill(c, bx, py + 41, bz, bx, 250, bz, 0, 0);
            PotionUtil.fill(c, bx, by, bz, bx, by, bz, 138, 0);
            layer(c, 1);
        }
        if (c.i < 2) return;
        for (int[] s : script) {
            if (s[0] != c.i) continue;
            switch (s[1]) {
                case OPEN: open(c); break;
                case CLICK: click(c, s[2], s[3], s[4]); break;
                case CLOSE: PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId)); break;
                case SET: PotionUtil.give(c, s[2], s[3], s[4], 0); break;
                case PAYLOAD: {
                    java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                    java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
                    o.writeInt(s[2]);
                    o.writeInt(s[3]);
                    PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket("MC|Beacon", bo.toByteArray()));
                    break;
                }
                case LAYER: layer(c, s[2]); break;
                case ROOF: PotionUtil.fill(c, bx, by + 2, bz, bx, by + 2, bz, 1, 0); break;
                default: throw new IllegalStateException();
            }
        }
    }
}
