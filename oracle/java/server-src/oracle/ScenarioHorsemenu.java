package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.network.packet.PlayerInputPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "horsemenu" (strengthens D167's horse suites; the mutants that survived D167 in horse_inv.rs / menu.rs / horses.rs
 * and are caught here): a tame adult horse with no rider, the player's hotbar. A saddle in hand opens the horse menu;
 * the saddle is shift-clicked into the saddle slot and then shifted back out (the horse slot to the player's inventory:
 * the empty slots are filled from the end); a lead is shift-clicked (refused: neither the armour slot takes a lead nor
 * the saddle slot); the menu is closed. The unsaddled horse is then right-clicked with a stick (not food, not a saddle):
 * the player is put on its back, not the menu opened; the rider dismounts by a sneak.
 * Recorded: {@code give}, {@code wfill}, {@code mobat}, {@code horsemod}, {@code horsehash}.
 */
final class ScenarioHorsemenu extends Scenario {
    int px, py, pz;
    int horse = -1;
    Object lastVehicle = null;
    boolean landNext = false;
    double[] at;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    /** The first hotbar slot of a menu with {@code n} horse slots. */
    static int hot(int n) {
        return n + 27;
    }

    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(c.p.menu.networkId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void close(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(c.p.menu.networkId));
    }

    void action(Ctx c, int action) throws Exception {
        PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
        pk.id = c.p.networkId;
        pk.action = action;
        pk.data = 0;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void input(Ctx c, boolean sneak) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
        o.writeFloat(0.0F);
        o.writeFloat(0.0F);
        o.writeBoolean(false);
        o.writeBoolean(sneak);
        PlayerInputPacket pk = new PlayerInputPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        // a mount or a dismount of the previous tick made the server teleport the player: the client answers
        Object veh = c.p.vehicle;
        if (veh != lastVehicle) {
            lastVehicle = veh;
            at = new double[]{c.p.x, c.p.y, c.p.z};
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(at[0], at[1], at[1] + 1.62, at[2], c.p.yaw, c.p.pitch, true));
            landNext = veh == null && i > 10;
        } else if (landNext) {
            landNext = false;
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(c.p.x, py, py + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        D167.hashes(c, hashed);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 6, py, pz - 6, px + 6, py + 4, pz + 6, 0, 0);
            PotionUtil.fill(c, px - 6, py - 1, pz - 6, px + 6, py - 1, pz + 6, 1, 0);
            // the walls
            PotionUtil.fill(c, px - 5, py, pz - 5, px + 5, py + 2, pz - 5, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz + 5, px + 5, py + 2, pz + 5, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz - 4, px - 5, py + 2, pz + 4, 1, 0);
            PotionUtil.fill(c, px + 5, py, pz - 4, px + 5, py + 2, pz + 4, 1, 0);
            horse = D167.horse(c, px + 2.5, py, pz + 0.5, 90.0F, 0, 0x0201, true, 40.0, 0.2, 0.6).networkId;
        }
        if (i == 4) {
            D167.give(c, 0, 329, 1);
            D167.give(c, 1, 420, 1);
            D167.give(c, 2, 280, 1);
        }
        int h2 = hot(2);
        // the saddle in hand: the horse menu opens
        if (i == 8) selectSlot(c, 0);
        if (i == 10) interact(c, horse, 0);
        // the saddle shift-clicked in, then shifted back out into the player's inventory (from the end)
        if (i == 14) click(c, h2, 0, 1);
        if (i == 16) click(c, 0, 0, 1);
        // a lead shift-clicked: no slot of the horse takes it
        if (i == 18) click(c, h2 + 1, 0, 1);
        if (i == 20) close(c);
        // a stick in hand, the horse (now unsaddled) right-clicked: the player is put on its back
        if (i == 24) selectSlot(c, 2);
        if (i == 26) interact(c, horse, 0);
        // the rider dismounts by a sneak
        if (i == 36) input(c, true);
        if (i == 38) input(c, false);
    }
}
