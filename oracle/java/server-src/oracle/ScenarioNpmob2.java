package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtDouble;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "npmob2" (NP6, T10b): clicks in the horse menu that opens over a dead chested donkey. As {@link ScenarioNpmob}'s donkey: a tame
 * adult donkey with a chest (two stacks in its 17 slots) is made next to the player, who sneaks and hits it with a diamond sword until it
 * dies ({@code die} clears the chest flag and keeps the 17 slots) and then opens its menu with a right-click: 2 menu slots (saddle, armour)
 * over an inventory of 17. Then the client works the menu, one click at a time: the saddle from the first hotbar slot onto the cursor, into the
 * saddle slot (the donkey's inventory changes under the menu: {@code onInventoryChanged}), back onto the cursor, back into the hotbar slot, and the
 * menu is shut by the server. Every click is a window click of the menu; the 36 player slots follow the 2 horse slots, whatever the donkey's inventory holds.
 * A live tame horse follows at 30: its menu (2 slots over 2) is opened at 33 and the saddle is shift-clicked into the saddle slot and out again.
 * Records: {@code npmnbt}, {@code horsehash}, the stage's {@code fill}, {@code put}, {@code give}, {@code itemrandom}, {@code clientpkt}.
 */
final class ScenarioNpmob2 extends CmdBase {
    int donkey = -1, donkeyAt = -1, openedAt = -1, horse2 = -1;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    @Override
    boolean secondPlayer() {
        return false;
    }

    void action(Ctx c, int action) throws Exception {
        PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
        pk.id = c.p.networkId;
        pk.action = action;
        pk.data = 0;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    boolean dead(Ctx c, int nid) {
        Entity e = entity(c, nid);
        return e == null || ((LivingEntity) e).getHealth() <= 0.0F;
    }

    /** A window click on the menu with network id {@code win} (1, then 2: the ids the player's menus get), with the stack the client expects in the slot. */
    void click(Ctx c, int win, int slot, int button, int mode, ItemStack expect) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(win, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    /** The NBT of a horse as the temporary one writes it, at a position. */
    NbtCompound horse(Ctx c, double x, double y, double z) {
        Entity t = Entities.create(100, c.world);
        NbtCompound n = new NbtCompound();
        t.writeNbt(n);
        // (the temporary horse's random UUID)
        EntityNbtProbe.zeroUuids(n);
        NbtList pos = new NbtList("Pos");
        pos.addElement(new NbtDouble("", x));
        pos.addElement(new NbtDouble("", y));
        pos.addElement(new NbtDouble("", z));
        n.put("Pos", pos);
        return n;
    }

    NbtCompound stack(int id, int count) {
        return new ItemStack(id, count, 0).writeNbt(new NbtCompound());
    }

    /** {@code Entities.create(nbt)} and {@code addEntity}; the network id. */
    int add(Ctx c, NbtCompound n) throws Exception {
        Entity e = Entities.create(n, c.world);
        c.world.addEntity(e);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        NbtIo.write(n, new java.io.DataOutputStream(bo));
        c.lines.add("npmnbt i:" + c.i + " " + ServerProbe.hex(bo.toByteArray()));
        D167.hashes(c, hashed);
        return e.networkId;
    }

    void before(Ctx c) throws Exception {
        // ChunkIo.waitUntilFinished() opens the probe's IO gate (PlayerProbe.drainIo) and leaves it open for the tick: the File IO
        // Thread then writes the queued saves while the server thread works, and the identity-hash order of the ticking set depends
        // on the machine's load (see ScenarioBoatride.before). The gate is closed again after the tick's setup, as ScenarioDims.before does.
        String gate = System.getProperty("oracle.iogate");
        beforeInner(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
    }

    void beforeInner(Ctx c) throws Exception {
        net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE.waitUntilFinished();
        int i = c.i;
        standStill(c);
        if (i == 1) PotionUtil.pinItemRandom(c, 6002);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 12, py - 1, pz - 12, px + 12, py - 1, pz + 12, 1);
            fill(c, px - 12, py, pz - 12, px + 12, py + 8, pz + 12, 0);
            give(c, 2, 276, 1, 0);
            give(c, 0, 329, 1, 0);
        }
        // the donkey: 2.5 blocks east of the player
        if (i == 10) {
            NbtCompound n = horse(c, c.p.x + 2.5, py, c.p.z);
            n.putBoolean("Tame", true);
            n.putInt("Type", 1);
            n.putBoolean("ChestedHorse", true);
            n.putFloat("HealF", 6.0F);
            NbtList items = new NbtList("Items");
            NbtCompound a = stack(264, 3);
            a.putByte("Slot", (byte) 2);
            items.addElement(a);
            NbtCompound b = stack(296, 5);
            b.putByte("Slot", (byte) 9);
            items.addElement(b);
            n.put("Items", items);
            donkey = add(c, n);
            donkeyAt = i;
        }
        if (donkeyAt >= 0) {
            int t = i - donkeyAt;
            if (t == 2) {
                action(c, 1);
                selectSlot(c, 2);
            }
            if (t >= 4 && (t - 4) % 11 == 0 && !dead(c, donkey)) interact(c, donkey, 1);
            if (t >= 5 && openedAt < 0 && dead(c, donkey)) {
                // (the menu is shut by the next tick's player update: the donkey is dead, {@code canInteractWith} is false; the server handles this
                // tick's packets in order after the tick, so the clicks go in the same tick as the right-click)
                interact(c, donkey, 0);
                openedAt = i;
                // the saddle in the first hotbar slot (window slot 2 + 27): onto the cursor, into the saddle slot, back onto the cursor, back
                click(c, 1, 29, 0, 0, new ItemStack(329, 1, 0));
                click(c, 1, 0, 0, 0, null);
                click(c, 1, 0, 0, 0, new ItemStack(329, 1, 0));
                click(c, 1, 29, 0, 0, null);
            }
        }
        // a tame adult horse that lives: its menu has 2 slots over an inventory of 2, and stays open. The saddle is shift-clicked in (the player's
        // slot to the saddle slot) and out (the horse's slot to the player's, from the end), all in the tick of the right-click as above.
        if (i == 30) {
            NbtCompound n = horse(c, c.p.x - 2.5, py, c.p.z);
            n.putBoolean("Tame", true);
            horse2 = add(c, n);
        }
        if (i == 33) {
            interact(c, horse2, 0);
            click(c, 2, 29, 0, 1, new ItemStack(329, 1, 0));
            click(c, 2, 0, 0, 1, new ItemStack(329, 1, 0));
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(2));
        }
    }
}
