package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.network.packet.CustomPayloadPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "crashfix": three paths of the Rust server that used to panic (a panic stops the whole server), each run against
 * the original. A: right-clicks of the top face of a block at y = 255 (the "build.tooHigh" chat message and the two block
 * updates, with a block there, with air, with a stone or nothing in the hand) and of other faces at y = 255 / 254. B: the
 * anvil's "MC|ItemName" payload with raw bytes: {@code new String(data)} uses the JVM's default charset (recorded as
 * {@code charset i:0 <hex of its name>}), {@code SharedConstants.stripInvalidChars} (the section sign, DEL, controls), the
 * 30-character limit and the empty payload; the renamed sword is taken out. C: a stack dragged over the enchanting table's
 * slot and inventory slots (left drag: shared out evenly; right drag: one each; the table's slot keeps one and the rest
 * of its share is lost).
 */
final class ScenarioCrashfix extends Scenario {
    int px, py, pz;
    int menuId = 0;

    void useAt(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 1.0F, 0.5F));
    }

    /** Right-click the top of the block at (px + dx, py, pz + 3): opens its menu. */
    void open(Ctx c, int dx) throws Exception {
        useAt(c, px + dx, py, pz + 3, 1);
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

    /** The anvil rename payload with these bytes. */
    void name(Ctx c, int... bytes) throws Exception {
        byte[] data = new byte[bytes.length];
        for (int k = 0; k < bytes.length; k++) data[k] = (byte) bytes[k];
        PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket("MC|ItemName", data));
    }

    /** {@code n} copies of the byte (or the byte pair) given. */
    static int[] repeat(int n, int... unit) {
        int[] r = new int[n * unit.length];
        for (int k = 0; k < r.length; k++) r[k] = unit[k % unit.length];
        return r;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 2, px + 7, py + 10, pz + 7, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 2, px + 7, py - 1, pz + 7, 1, 0);
            // the anvil and the enchanting table three blocks ahead; a stone block at the height limit
            PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 145, 3);
            PotionUtil.fill(c, px + 2, py, pz + 3, px + 2, py + 0, pz + 3, 116, 0);
            PotionUtil.fill(c, px + 1, 255, pz, px + 1, 255, pz, 1, 0);
            // the JVM's default charset decides what the rename payload's bytes are
            String cs = java.nio.charset.Charset.defaultCharset().name();
            c.lines.add("charset i:0 " + ServerProbe.hex(cs.getBytes()));
        }
        if (i < 3) return;

        // A: the top face of a block at y = 255
        if (i == 3) PotionUtil.give(c, 0, 1, 64, 0);
        if (i == 6) useAt(c, px + 1, 255, pz, 1);   // a stone block there
        if (i == 8) useAt(c, px, 255, pz + 1, 1);   // air there
        if (i == 10) useAt(c, px + 1, 255, pz, 0);  // the bottom face: the ordinary path
        if (i == 12) useAt(c, px + 1, 254, pz, 1);  // one below
        if (i == 14) PotionUtil.clear(c, 0);
        if (i == 15) useAt(c, px, 255, pz + 2, 1);  // an empty hand
        if (i == 16) useAt(c, px, 255, pz + 2, 2);  // another face at 255: the ordinary path

        // B: the anvil's name
        if (i == 18) {
            PotionUtil.give(c, 1, 267, 1, 0);
            c.p.addXp(30);
            c.lines.add("xplevels i:" + i + " i:30");
        }
        if (i == 20) open(c, 0);
        if (i == 24) click(c, 31, 0, 1);                                  // the sword into the anvil
        if (i == 26) name(c, 0x43, 0x61, 0x66, 0xE9);                     // "Caf" and the byte E9
        if (i == 28) name(c, 0x41, 0xA7, 0x6B, 0x42);                     // A, the section sign (A7), k, B
        if (i == 30) name(c, 0x61, 0x7F, 0x62);                           // a, DEL, b
        if (i == 32) name(c, 0x81, 0x8D, 0x61);                           // bytes Cp1252 does not define
        if (i == 34) name(c, repeat(31, 0x78));                           // 31 characters: ignored
        if (i == 36) name(c, repeat(30, 0x79));                           // 30 characters
        if (i == 38) name(c, 0x80, 0x99, 0x9F, 0xA0, 0xFF);               // the high half
        if (i == 40) name(c, 0x09, 0x0A, 0x61, 0x1F);                     // controls
        if (i == 42) name(c);                                             // no data: the empty name
        if (i == 44) name(c, 0xC3, 0xA9, 0x61);                           // the UTF-8 bytes of an e acute, a
        if (i == 46) name(c, repeat(15, 0xC3, 0xA9));                     // 30 bytes of it
        if (i == 48) name(c, repeat(16, 0xC3, 0xA9));                     // 32 bytes of it
        if (i == 50) name(c, 0x43, 0x61, 0x66, 0xE9);
        if (i == 52) click(c, 2, 0, 1);                                   // the renamed sword out
        if (i == 56) PlayerProbe.queue(c.conn, c.lines, i, new CloseInventoryMenuPacket(menuId));

        // C: dragging over the enchanting table's slot and inventory slots (slot 0 is the table's; the hotbar from 28)
        if (i == 58) PotionUtil.give(c, 2, 1, 30, 0);
        if (i == 60) open(c, 2);
        if (i == 64) click(c, 30, 0, 0);                                  // the stack to the cursor
        if (i == 66) click(c, -999, 0, 5);                                // a left drag begins
        if (i == 67) click(c, 0, 1, 5);                                   // over the table's slot
        if (i == 68) click(c, 5, 1, 5);
        if (i == 69) click(c, 6, 1, 5);
        if (i == 70) click(c, -999, 2, 5);                                // and ends
        if (i == 74) click(c, 5, 0, 0);                                   // a share to the cursor again
        if (i == 76) click(c, -999, 4, 5);                                // a right drag (one each)
        if (i == 77) click(c, 7, 5, 5);
        if (i == 78) click(c, 0, 5, 5);                                   // the table's slot is not the first
        if (i == 79) click(c, 8, 5, 5);
        if (i == 80) click(c, -999, 6, 5);
        if (i == 84) click(c, 0, 0, 1);
        if (i == 88) PlayerProbe.queue(c.conn, c.lines, i, new CloseInventoryMenuPacket(menuId));
    }
}
