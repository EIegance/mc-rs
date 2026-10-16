package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.network.packet.PlayerInputPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "horseundead" (REVIEW_2026-10-15 3.1: the menu of a zombie or skeleton horse): a tame zombie horse (type 3), a tame
 * skeleton horse (type 4) and a wild zombie horse in a pen. The player's hotbar: a saddle, an iron horse armour, a chest, a stick.
 * A saddle opens the zombie horse's menu (two slots, no armour slot for it: the horse armour is refused, the saddle goes in and
 * out by shift-click); the menu is closed. A chest and then a stick right-clicked on it put the player on its back (no chest
 * for an undead horse); a sneak dismounts. A sneaking player right-clicking the skeleton horse opens its menu; a saddle opens it
 * as well, a horse armour mounts it. The wild zombie horse is right-clicked with a saddle, a hand and a horse armour: it is
 * angry and nothing happens.
 * Recorded: {@code give}, {@code wfill}, {@code mobat}, {@code horsemod}, {@code horsehash}.
 */
final class ScenarioHorseundead extends Scenario {
    int px, py, pz;
    int zombie = -1, skeleton = -1, wild = -1;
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

    /** The client's entity action: 1 starts sneaking, 2 stops. */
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
            zombie = D167.horse(c, px + 2.5, py, pz + 0.5, 90.0F, 3, 0, true, 40.0, 0.2, 0.6).networkId;
        }
        // the skeleton horse and the wild zombie horse come next to the player, where the zombie horse's ride left it
        if (i == 34) {
            skeleton = D167.horse(c, c.p.x - 1.5, py, c.p.z, 270.0F, 4, 0, true, 40.0, 0.2, 0.6).networkId;
            wild = D167.horse(c, c.p.x, py, c.p.z + 2.5, 180.0F, 3, 0, false, 40.0, 0.2, 0.6).networkId;
        }
        if (i == 4) {
            D167.give(c, 0, 329, 1);
            D167.give(c, 1, 417, 1);
            D167.give(c, 2, 54, 1);
            D167.give(c, 3, 280, 1);
        }
        int h2 = hot(2);
        // the saddle in hand: the zombie horse's menu opens
        if (i == 8) selectSlot(c, 0);
        if (i == 10) interact(c, zombie, 0);
        // the saddle shift-clicked in; the horse armour refused (no armour slot for it); the saddle shifted back out
        if (i == 14) click(c, h2, 0, 1);
        if (i == 16) click(c, h2 + 1, 0, 1);
        if (i == 18) click(c, 0, 0, 1);
        if (i == 20) close(c);
        // a chest in hand: the player is put on the zombie horse's back
        if (i == 22) selectSlot(c, 2);
        if (i == 24) interact(c, zombie, 0);
        // the rider dismounts by a sneak
        if (i == 30) input(c, true);
        if (i == 32) input(c, false);
        // a sneaking player (stick in hand) right-clicks the skeleton horse: its menu opens
        if (i == 36) selectSlot(c, 3);
        if (i == 38) action(c, 1);
        if (i == 40) interact(c, skeleton, 0);
        if (i == 44) close(c);
        if (i == 46) action(c, 2);
        // the saddle: the skeleton horse's menu opens, the saddle goes in by shift-click
        if (i == 48) D167.give(c, 0, 329, 1);
        if (i == 50) selectSlot(c, 0);
        if (i == 52) interact(c, skeleton, 0);
        if (i == 56) click(c, h2, 0, 1);
        if (i == 60) close(c);
        // the horse armour: the player is put on the skeleton horse's back, a sneak dismounts
        if (i == 62) selectSlot(c, 1);
        if (i == 64) interact(c, skeleton, 0);
        if (i == 70) input(c, true);
        if (i == 72) input(c, false);
        // the wild zombie horse: a saddle, a hand, a horse armour (angry: nothing happens)
        if (i == 76) selectSlot(c, 0);
        if (i == 78) interact(c, wild, 0);
        if (i == 80) selectSlot(c, 5);
        if (i == 82) interact(c, wild, 0);
        if (i == 84) selectSlot(c, 1);
        if (i == 86) interact(c, wild, 0);
    }
}
