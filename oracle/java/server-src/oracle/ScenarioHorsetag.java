package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "horsetag" (parity read 2026-11-12, animals rows 1 and 2): the held item's own {@code interact} on a horse, and the
 * lead's {@code isTameable}. A pen with a wild horse A, a tame adult horse B, a wild zombie horse C, a wild horse D and a tame
 * skeleton horse E. The hotbar: a name tag named "Hector" (slot 0), an unnamed name tag (1), leads (2), a stick (3).
 * Name tag on A (names it, no anger), on B (names it, the player is not put on its back), on C (an angry horse: its
 * interactMob is false, the item names it); the unnamed tag on A (the horse is angered). A stick on D (it rears), the lead on D one
 * tick later (a rearing horse is tameable: tied), the lead on C (refused) and on A and B (tied), then on E (a tame skeleton horse: refused, the player is put on its back; a sneak dismounts).
 * Recorded: {@code give}, {@code givenbt}, {@code wfill}, {@code mobat}, {@code horsemod}, {@code horsehash}.
 */
final class ScenarioHorsetag extends Scenario {
    int px, py, pz;
    Object lastVehicle = null;
    boolean landNext = false;
    int a = -1, b = -1, cz = -1, d = -1, e = -1;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    void nbt(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        net.minecraft.nbt.NbtCompound t = new net.minecraft.nbt.NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void input(Ctx c, boolean sneak) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
        o.writeFloat(0.0F);
        o.writeFloat(0.0F);
        o.writeBoolean(false);
        o.writeBoolean(sneak);
        net.minecraft.network.packet.PlayerInputPacket pk = new net.minecraft.network.packet.PlayerInputPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        // a mount or a dismount of the previous tick made the server teleport the player: the client answers
        Object veh = c.p.vehicle;
        if (veh != lastVehicle) {
            lastVehicle = veh;
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            landNext = veh == null && i > 10;
        } else if (landNext) {
            landNext = false;
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, py, py + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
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
            PotionUtil.fill(c, px - 5, py, pz - 5, px + 5, py + 2, pz - 5, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz + 5, px + 5, py + 2, pz + 5, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz - 4, px - 5, py + 2, pz + 4, 1, 0);
            PotionUtil.fill(c, px + 5, py, pz - 4, px + 5, py + 2, pz + 4, 1, 0);
            a = D167.horse(c, px + 2.5, py, pz + 0.5, 90.0F, 0, 0, false, 20.0, 0.2, 0.6).networkId;
            b = D167.horse(c, px - 2.5, py, pz + 0.5, 270.0F, 0, 0, true, 20.0, 0.2, 0.6).networkId;
            cz = D167.horse(c, px + 0.5, py, pz + 2.5, 180.0F, 3, 0, false, 40.0, 0.2, 0.6).networkId;
            d = D167.horse(c, px + 0.5, py, pz - 2.5, 0.0F, 0, 0, false, 20.0, 0.2, 0.6).networkId;
            e = D167.horse(c, px - 2.5, py, pz + 2.5, 225.0F, 4, 0, true, 40.0, 0.2, 0.6).networkId;
        }
        if (i == 4) {
            ItemStack tag = new ItemStack(421, 4, 0);
            tag.setName("Hector");
            nbt(c, 0, tag);
            D167.give(c, 1, 421, 2);
            D167.give(c, 2, 420, 8);
            D167.give(c, 3, 280, 1);
        }
        if (i == 8) selectSlot(c, 0);
        if (i == 10) interact(c, a, 0);
        if (i == 12) interact(c, b, 0);
        if (i == 14) interact(c, cz, 0);
        if (i == 16) selectSlot(c, 1);
        if (i == 18) interact(c, a, 0);
        if (i == 20) selectSlot(c, 3);
        if (i == 22) interact(c, d, 0);
        if (i == 23) selectSlot(c, 2);
        if (i == 24) interact(c, d, 0);
        if (i == 26) interact(c, cz, 0);
        if (i == 28) interact(c, a, 0);
        if (i == 30) interact(c, b, 0);
        // the refused lead on the tame skeleton horse falls through: the player is put on its back; a sneak dismounts
        if (i == 32) interact(c, e, 0);
        if (i == 40) input(c, true);
        if (i == 42) input(c, false);
    }
}
