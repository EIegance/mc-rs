package oracle;

import net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.network.packet.PlayerInputPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "horseinv" (D167): the tame horse's inventory. A walled stage; a tame horse and a tame donkey. The player puts a
 * saddle on the horse by right-clicking it with one (the horse menu opens), shift-clicks the saddle and a horse armour in,
 * swaps armours, picks the saddle out and puts it back, tries items the slots refuse, closes; mounts the saddled horse and
 * opens the menu from its back (the key packet 7), dismounts; hits the armoured horse with a sword. Then a chest is put on
 * the donkey (right-click), its menu is opened by a sneak-click, items are shift-clicked into the chest slots and moved
 * around, the NBT of both is recorded ({@code entnbt}), and the donkey is killed (its items and the chest drop). Recorded:
 * {@code give}, {@code wfill}, {@code mobat}, {@code horsemod}, {@code horsehash}, {@code entnbt}.
 */
final class ScenarioHorseinv extends Scenario {
    int px, py, pz;
    int horse = -1, donkey = -1;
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
            D167.give(c, 1, 417, 1);
            D167.give(c, 2, 419, 1);
            D167.give(c, 3, 54, 2);
            D167.give(c, 4, 276, 1);
            D167.give(c, 5, 418, 1);
            D167.give(c, 6, 329, 1);
        }
        int h2 = hot(2);
        // the saddle in hand: the horse menu opens
        if (i == 8) selectSlot(c, 0);
        if (i == 10) interact(c, horse, 0);
        // shift-click the saddle, then the iron armour in
        if (i == 14) click(c, h2, 0, 1);
        if (i == 16) click(c, h2 + 1, 0, 1);
        // the armour out, swapped for the diamond one in the hotbar, in again
        if (i == 18) click(c, 1, 0, 0);
        if (i == 20) click(c, h2 + 2, 0, 0);
        if (i == 22) click(c, 1, 0, 0);
        // the saddle out and back
        if (i == 24) click(c, 0, 0, 0);
        if (i == 26) click(c, 0, 0, 0);
        // a chest on the saddle slot and on the armour slot: refused
        if (i == 28) click(c, h2 + 3, 0, 0);
        if (i == 30) click(c, 0, 0, 0);
        if (i == 32) click(c, 1, 0, 0);
        if (i == 34) click(c, h2 + 3, 0, 0);
        if (i == 36) close(c);
        // mounted with an empty hand, the menu from the saddle
        if (i == 42) selectSlot(c, 8);
        if (i == 44) interact(c, horse, 0);
        if (i == 48) action(c, 7);
        if (i == 52) close(c);
        if (i == 56) input(c, true);
        if (i == 58) input(c, false);
        // hit the armoured horse
        if (i == 64) selectSlot(c, 4);
        if (i == 68) interact(c, horse, 1);
        if (i == 80) interact(c, horse, 1);
        // the donkey: a chest from the hand, its menu through a sneak-click
        if (i == 86) donkey = D167.horse(c, c.p.x - 1.5, py, c.p.z + 0.5, 270.0F, 1, 0, true, 14.0, 0.175, 0.5).networkId;
        if (i == 88) {
            D167.give(c, 0, 264, 20);
            D167.give(c, 1, 4, 64);
            D167.give(c, 2, 280, 7);
            D167.give(c, 5, 262, 40);
            D167.give(c, 7, 418, 1);
        }
        if (i == 90) selectSlot(c, 3);
        if (i == 92) interact(c, donkey, 0);
        if (i == 96) action(c, 1);
        if (i == 98) interact(c, donkey, 0);
        int h17 = hot(17);
        if (i == 102) click(c, h17 + 6, 0, 1);
        if (i == 104) click(c, h17, 0, 1);
        if (i == 106) click(c, h17 + 1, 0, 1);
        if (i == 108) click(c, h17 + 2, 0, 1);
        if (i == 110) click(c, h17 + 5, 0, 1);
        if (i == 112) click(c, h17 + 7, 0, 1);
        // inside the chest area: a stack picked up and put down, another split
        if (i == 114) click(c, 3, 0, 0);
        if (i == 116) click(c, 9, 0, 0);
        if (i == 118) click(c, 2, 1, 0);
        if (i == 120) click(c, 12, 0, 0);
        // the saddle out into the hand slot and the armour slot refused
        if (i == 122) click(c, 0, 0, 0);
        if (i == 124) click(c, 1, 0, 0);
        if (i == 126) click(c, 0, 0, 0);
        if (i == 130) close(c);
        if (i == 134) action(c, 2);
        if (i == 136) {
            D157.dumpNbt(c, 136, HorseBaseEntity.class);
        }
        // the donkey is killed
        if (i == 140) selectSlot(c, 4);
        if (i == 142) interact(c, donkey, 1);
        if (i == 154) interact(c, donkey, 1);
        if (i == 166) interact(c, donkey, 1);
        if (i == 178) interact(c, donkey, 1);
        if (i == 190) interact(c, horse, 1);
    }
}
