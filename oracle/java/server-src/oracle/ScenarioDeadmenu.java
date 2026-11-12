package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "deadmenu" (parity-read-player 5): the menus of a dead player close when its body is removed (death tick 20,
 * {@code LivingEntity.tickPostDeath} -> {@code remove()} -> {@code PlayerEntity.remove()}: {@code playerMenu.close}, {@code menu.close}),
 * not when it respawns. The player picks 5 cobblestone up onto its cursor and puts one in each of two crafting-grid slots (packets), opens a
 * chest two blocks away (at 10), is killed ({@code /kill}) at 20; the body goes at 40: the cursor stack and the grid fall as items and the
 * chest's viewer count goes down (a block event). The dead client's close-window packet at 50 closes the chest AGAIN (the player's
 * {@code menu} is still the chest's: the viewer count is -1, the vanilla lid glitch). It asks to respawn at 60. No second player.
 */
final class ScenarioDeadmenu extends CmdBase {
    boolean secondPlayer() {
        return false;
    }

    boolean teleported(Object handler) throws Exception {
        java.lang.reflect.Field f = Names.field(ServerPlayNetworkHandler.class, "teleported");
        f.setAccessible(true);
        return f.getBoolean(handler);
    }

    void click(Ctx c, int menu, int slot, int button, ItemStack expect) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.clickPacket(menu, slot, button, ++PlayerProbe.interaction, 0, expect));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        net.minecraft.server.entity.living.player.ServerPlayerEntity m = ScenarioDims.me(c);
        if (i > 1 && !teleported(c.conn.listener)) {
            PlayerProbe.queue(c.conn, c.lines, i, new PlayerMovePacket.PositionAndAngles(m.x, m.y, m.y + 1.62, m.z, m.yaw, m.pitch, true));
        } else {
            standStill(c);
        }
        if (i == 1) PotionUtil.pinItemRandom(c, 208);
        console(c, 3, "op probe");
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            put(c, px, py, pz + 2, 54, 2);
            give(c, 0, 4, 5, 0);
        }
        if (i == 5) click(c, 0, 36, 0, new ItemStack(4, 5, 0));
        if (i == 6) click(c, 0, 1, 1, null);
        if (i == 7) click(c, 0, 2, 1, null);
        if (i == 10) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px, py, pz + 2, 1, -1, 0, 0, 0.5F, 0.5F, 0.5F));
        chat(c, 20, "/kill");
        if (i == 50) PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.CloseInventoryMenuPacket(1));
        if (i == 60) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeByte(1);
            net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
            cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, i, cs);
        }
    }
}
