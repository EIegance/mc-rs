package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "redstonedoors" (D123): a wooden door, a trapdoor and a fence gate opened and closed by redstone only: a
 * wooden button on the stone behind the door, a stone button behind the trapdoor, a lever on the stone behind the gate.
 * The player flips / presses them (his click goes to the others; the door's own 1003 event from the signal goes to
 * everybody including him) and the buttons release by their ticks (30 wooden, 20 stone), closing their doors. A second
 * player watches from 40. Blocks are recorded as {@code put} / {@code fill} at i == 2.
 */
final class ScenarioRedstonedoors extends Scenario {
    int px, py, pz;

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    /** A right-click with an empty hand (the item the client holds: none) on a block face. */
    void click(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.0F));
    }

    void turn(Ctx c, float yaw) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = c.p.pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void action(Ctx c, int action) throws Exception {
        PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
        pk.id = c.p.networkId;
        pk.action = action;
        pk.data = 0;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 4, py, pz + 1, px + 4, py + 3, pz + 4, 0);
            fill(c, px - 4, py - 1, pz + 1, px + 4, py - 1, pz + 4, 1);
            fill(c, px - 4, py, pz + 4, px + 4, py + 2, pz + 4, 1);
            // the door (both halves) with a stone behind it and a wooden button on that stone's east face
            put(c, px - 3, py, pz + 2, 64, 0);
            put(c, px - 3, py + 1, pz + 2, 64, 8);
            put(c, px - 3, py, pz + 3, 1, 0);
            put(c, px - 2, py, pz + 3, 143, 1);
            // the trapdoor with a stone behind it and a stone button on that stone's east face
            put(c, px + 1, py, pz + 3, 1, 0);
            put(c, px + 1, py, pz + 2, 96, 0);
            put(c, px + 2, py, pz + 3, 77, 1);
            // the fence gate with a stone behind it and a lever on top of that stone
            put(c, px + 3, py, pz + 2, 107, 2);
            put(c, px + 3, py, pz + 3, 1, 0);
            put(c, px + 3, py + 1, pz + 3, 69, 5);
        }
        if (c.i < 2) return;
        // the lever: gate open (the signal's event reaches the player too), closed, open, closed
        if (c.i == 10 || c.i == 20 || c.i == 30 || c.i == 50) click(c, px + 3, py + 1, pz + 3, 1);
        // the wooden button: the door opens, the button releases 30 ticks later and the door closes
        if (c.i == 60) click(c, px - 2, py, pz + 3, 4);
        // the stone button: the trapdoor opens, pressed again (nothing), released 20 ticks later
        if (c.i == 100) click(c, px + 2, py, pz + 3, 4);
        if (c.i == 105) click(c, px + 2, py, pz + 3, 4);
        // everything at once
        if (c.i == 130) click(c, px - 2, py, pz + 3, 4);
        if (c.i == 132) click(c, px + 2, py, pz + 3, 4);
        if (c.i == 134) click(c, px + 3, py + 1, pz + 3, 1);
        // the door by hand while its button is held, the gate by hand while the lever is on
        if (c.i == 140) click(c, px - 3, py, pz + 2, 2);
        if (c.i == 160) click(c, px + 3, py, pz + 2, 2);
        if (c.i == 170) click(c, px + 3, py + 1, pz + 3, 1);
        if (c.i == 180) click(c, px + 3, py, pz + 2, 2);
    }
}
