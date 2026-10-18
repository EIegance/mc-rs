package oracle;

import net.minecraft.entity.living.player.PlayerEntity;

/**
 * Variant "cartgone" (T2, N2): a chest minecart that the second player breaks while the first player's menu of it is open. The stage of
 * {@link ScenarioCartmenu} (a row of rails, a chest cart with stacks 2.5 blocks east and 2.5 south of the player). The menu is opened and
 * used once (8 to 25). The second player (joined at 40, put 1.5 blocks east of the first at 42) is hit by nothing; at 50 the first
 * player opens the menu again, shift-clicks a slot (53), and the second player hits the cart five times with its bare hand (56 to 60,
 * each hit preceded by the swing animation): the fifth breaks it (the contents scatter, the cart drops itself). The menu is no longer valid
 * ({@code isUseableByPlayer}: the cart is dead) and is closed at the player's next tick; the clicks the first player's client goes on
 * with (every slot of the old window picked up and put down, shift-clicked) find no window, and the old window id is closed. 200 ticks.
 */
final class ScenarioCartgone extends CartBase {
    int k = -1;
    int win = 0;

    void clickWin(Ctx c, int slot, int button, int mode) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(win, slot, button, ++PlayerProbe.interaction, mode, null));
    }

    void hit(Ctx c, PlayerEntity p2, int target) throws Exception {
        PlayerProbe.queue2(c.conn2, c.lines, c.i, new net.minecraft.network.packet.EntityAnimationPacket(p2, 1));
        net.minecraft.network.packet.PlayerInteractEntityPacket pie = new net.minecraft.network.packet.PlayerInteractEntityPacket();
        pie.playerId = p2.networkId;
        pie.targetId = target;
        pie.action = 1;
        PlayerProbe.queue2(c.conn2, c.lines, c.i, pie);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (i == 2) {
            stage(c);
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py, pz + 2, 66, 1);
        }
        if (i == 4) {
            cart(c, 1, px + 2.5, py, pz + 2.5);
            item(c, 0, 0, 4, 64, 0);
            item(c, 0, 1, 5, 32, 0);
            item(c, 0, 4, 280, 12, 0);
            item(c, 0, 9, 257, 1, 30, 32, 3);
            item(c, 0, 12, 297, 17, 0);
            named(c, 0, 12, "Rations");
            item(c, 0, 26, 264, 3, 0);
            give(c, 0, 4, 20, 0);
            give(c, 1, 5, 40, 0);
            give(c, 2, 276, 1, 0);
            k = cartId(c, 0);
        }
        if (i == 8) interact(c, k, 0);
        if (i == 11) menuClick(c, 0, 0, 1);
        if (i == 13) menuClick(c, 55, 0, 1);
        if (i == 15) menuClick(c, 1, 0, 0);
        if (i == 17) menuClick(c, 7, 0, 0);
        if (i == 25) menuClose(c);
        if (p2 != null) {
            if (i == 41) {
                PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
            }
            if (i == 42) {
                p2.setPositionAndAngles(c.p.x + 1.5, c.p.y, c.p.z, 90.0F, 0.0F);
                c.lines.add("p2at i:" + i + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
            }
            if (i >= 42) {
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeBoolean(true);
                net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue2(c.conn2, c.lines, i, mv);
            }
            if (i >= 56 && i <= 60) hit(c, p2, k);
        }
        if (i == 50) interact(c, k, 0);
        if (i == 52) win = c.p.menu.networkId;
        if (i == 53) menuClick(c, 0, 0, 1);
        // the old window's clicks: every slot picked up and put down, then shift-clicked
        if (i >= 64 && i < 64 + 2 * 63) clickWin(c, (i - 64) / 2, 0, 0);
        if (i >= 64 + 2 * 63 && i < 64 + 2 * 63 + 5) clickWin(c, i - 64 - 2 * 63, 0, 1);
        if (i == 64 + 2 * 63 + 5) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(win));
    }
}
