package oracle;

import net.minecraft.block.entity.ChestBlockEntity;
import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "chesttrap" (parity: a trapped chest, id 146, shares the chest block entity and menu with a normal chest; its open menu
 * must show every change of the container to every viewer, live). A single trapped chest S and a double one (L + R) stand in
 * the stage, each with a hopper beside it (facing it) that feeds it from a normal chest above the hopper. Player 1 opens S at 6,
 * moves a stack (9, 10), closes (12); opens S again (36, window 2) with the hopper delivering (40, 48, 56), the second player
 * (joined at 40) opens it too (44), both move stacks (46, 47, 50); the viewers close (58, 59) and open the double chest, the first
 * through L (60), the second through R (62), with deliveries (64, 72 ...), moves (66, 67, 74, 82), the server's own stacks (90)
 * and closes (96, 98). The windows' item packets over the ticks are the golden.
 */
class ScenarioChesttrap extends StageMode {
    /** The chest block under test (146, a trapped chest). */
    int kind() {
        return 146;
    }

    int menuId = 0;
    int menuId2 = 0;
    int sx, sz, lx, rx, dz;

    void chestSet(Ctx c, int x, int y, int z, int slot, int id, int count, int damage) {
        ChestBlockEntity ch = (ChestBlockEntity) c.world.getBlockEntity(x, y, z);
        ch.setItem(slot, new ItemStack(id, count, damage));
        c.lines.add("chestset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage);
    }

    void putLate(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:2");
    }

    static PlayerEntity second(Ctx c) {
        for (Object o : c.world.players) {
            if (o != c.p) return (PlayerEntity) o;
        }
        return null;
    }

    /** A click in player 1's open menu: the stack the client sees in the slot goes along. */
    void click1(Ctx c, int slot, int button, int mode) throws Exception {
        net.minecraft.inventory.slot.InventorySlot s = (net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot);
        ItemStack cur = s.getItem();
        ItemStack expect = cur == null ? null : cur.copy();
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(menuId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void click2(Ctx c, int slot, int button, int mode) throws Exception {
        PlayerEntity p2 = second(c);
        net.minecraft.inventory.slot.InventorySlot s = (net.minecraft.inventory.slot.InventorySlot) p2.menu.slots.get(slot);
        ItemStack cur = s.getItem();
        ItemStack expect = cur == null ? null : cur.copy();
        PlayerProbe.queue2(c.conn2, c.lines, c.i, ScenarioEnchant.clickPacket(menuId2, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void open1(Ctx c, int x, int z) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, py, z, 1, -1, 0, 0, 0.5F, 1.0F, 0.5F));
        menuId = menuId % 100 + 1;
    }

    void open2(Ctx c, int x, int z) throws Exception {
        PlayerProbe.queue2(c.conn2, c.lines, c.i, PlayerProbe.use(x, py, z, 1, -1, 0, 0, 0.5F, 1.0F, 0.5F));
        menuId2 = menuId2 % 100 + 1;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 196);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            sx = px - 2;
            lx = px + 1;
            rx = px + 2;
            dz = pz + 3;
            sz = pz + 3;
            put(c, sx, py, sz, kind(), 2);
            put(c, lx, py, dz, kind(), 2);
            put(c, rx, py, dz, kind(), 2);
            put(c, sx, py + 1, sz - 1, 54, 2);
            put(c, lx, py + 1, dz - 1, 54, 2);
            put(c, sx, py, sz - 1, 154, 3);
            put(c, lx, py, dz - 1, 154, 3);
        }
        if (c.i == 4) {
            chestSet(c, sx, py, sz, 0, 4, 5, 0);
            chestSet(c, lx, py, dz, 0, 3, 6, 0);
            chestSet(c, rx, py, dz, 0, 13, 8, 0);
            selectSlot(c, 8);
        }
        if (c.i >= 8 && c.i % 4 == 0 && c.i <= 98) {
            ChestBlockEntity s0 = (ChestBlockEntity) c.world.getBlockEntity(sx, py, sz);
            ChestBlockEntity l0 = (ChestBlockEntity) c.world.getBlockEntity(lx, py, dz);
            PlayerEntity q = second(c);
            c.lines.add("dbg i:" + c.i + " S " + (s0.getItem(0) == null ? "-" : s0.getItem(0).id + "x" + s0.getItem(0).size) + " " + (s0.getItem(1) == null ? "-" : s0.getItem(1).id + "x" + s0.getItem(1).size)
                    + " L " + (l0.getItem(0) == null ? "-" : l0.getItem(0).id + "x" + l0.getItem(0).size) + " " + (l0.getItem(1) == null ? "-" : l0.getItem(1).id + "x" + l0.getItem(1).size)
                    + " p1=" + c.p.x + "," + c.p.z + " p2=" + (q == null ? "none" : q.x + "," + q.z + " sneak=" + q.isSneaking()) + " S=" + sx + "," + sz + " win=" + c.p.menu.getClass().getSimpleName() + (q == null ? "" : "/" + q.menu.getClass().getSimpleName()));
        }
        // single trapped chest S, no hopper yet at work: a stack moved by its viewer
        if (c.i == 6) open1(c, sx, sz);
        if (c.i == 9) click1(c, 0, 0, 0);
        if (c.i == 10) click1(c, 1, 0, 0);
        if (c.i == 12) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(menuId));
        // the hoppers' sources are filled: they start to deliver
        if (c.i == 13) {
            chestSet(c, sx, py + 1, sz - 1, 0, 12, 6, 0);
            chestSet(c, sx, py + 1, sz - 1, 1, 12, 6, 0);
            chestSet(c, lx, py + 1, dz - 1, 0, 20, 9, 0);
            chestSet(c, lx, py + 1, dz - 1, 1, 20, 9, 0);
        }
        // S again with the hopper feeding it (40, 48, 56 in the original) and the second player (joined at 40) viewing too
        if (c.i == 36) open1(c, sx, sz);
        if (c.i == 41) {
            PlayerEntity p2 = second(c);
            PlayerProbe.queue2(c.conn2, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (c.i == 42) {
            PlayerEntity p2 = second(c);
            p2.setPositionAndAngles(c.p.x + 1.5, c.p.y, c.p.z, 90.0F, 0.0F);
            c.lines.add("p2at i:" + c.i + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
        }
        if (c.i == 44) open2(c, sx, sz);
        if (c.i == 46) click1(c, 0, 0, 0);
        if (c.i == 47) click1(c, 3, 0, 0);
        if (c.i == 50) click2(c, 1, 0, 1);
        if (c.i == 58) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(menuId));
        // the double trapped chest, fed by its hopper at 64, 72, 80, 88, 96; the first views it through L, the second through R
        if (c.i == 59) PlayerProbe.queue2(c.conn2, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(menuId2));
        if (c.i == 60) open1(c, lx, dz);
        if (c.i == 62) open2(c, rx, dz);
        // [left 0-26, right 27-53]
        if (c.i == 66) click1(c, 1, 0, 0);
        if (c.i == 67) click1(c, 40, 0, 0);
        if (c.i == 74) click2(c, 40, 0, 1);
        if (c.i == 82) click1(c, 0, 0, 1);
        if (c.i == 90) {
            chestSet(c, lx, py, dz, 5, 1, 3, 0);
            chestSet(c, rx, py, dz, 3, 2, 4, 0);
        }
        if (c.i == 96) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(menuId));
        if (c.i == 98) PlayerProbe.queue2(c.conn2, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(menuId2));
    }
}
