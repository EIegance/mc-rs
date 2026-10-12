package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "doors": right-clicks on a wooden door (both halves), an iron door, a trapdoor, a fence gate (the player
 * turns between clicks), a lever (on a redstone lamp, beside redstone dust that touches the wooden door), a stone and a
 * wooden button (the stone one on a lamp); a second player watches from 40. At 130 the player sneaks with stone in
 * hand: the clicks place stone instead of switching.
 *
 * <p>Every block set is recorded as {@code put i:x i:y i:z i:id i:meta} (and {@code fill} for the clearing), in order,
 * so the Rust test sets the same blocks at i == 2.
 */
final class ScenarioDoors extends Scenario {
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
            c.p.inventory.items[1] = new ItemStack(1, 5, 0);
            // a cleared stage with a stone floor and a stone wall behind (south of) the row of things
            fill(c, px - 4, py, pz + 1, px + 4, py + 3, pz + 4, 0);
            fill(c, px - 4, py - 1, pz + 1, px + 4, py - 1, pz + 4, 1);
            fill(c, px - 4, py, pz + 4, px + 4, py + 2, pz + 4, 1);
            put(c, px - 2, py, pz + 4, 123, 0);
            put(c, px + 2, py, pz + 4, 123, 0);
            // row z + 2: a wooden door, an iron door, a trapdoor, a fence gate
            put(c, px - 3, py, pz + 2, 64, 0);
            put(c, px - 3, py + 1, pz + 2, 64, 8);
            put(c, px - 1, py, pz + 2, 71, 1);
            put(c, px - 1, py + 1, pz + 2, 71, 9);
            put(c, px + 1, py, pz + 3, 1, 0);
            put(c, px + 1, py, pz + 2, 96, 0);
            put(c, px + 3, py, pz + 2, 107, 2);
            // row z + 3: dust, a lever on the lamp, a stone button on the other lamp, a wooden button on stone
            put(c, px - 3, py, pz + 3, 55, 0);
            put(c, px - 2, py, pz + 3, 69, 4);
            put(c, px + 2, py, pz + 3, 77, 4);
            put(c, px + 4, py, pz + 3, 143, 4);
        }
        if (c.i < 2) return;
        // the wooden door: the lower half, then the upper
        if (c.i == 10) click(c, px - 3, py, pz + 2, 2);
        if (c.i == 14) click(c, px - 1, py, pz + 2, 2);
        if (c.i == 16) click(c, px - 1, py + 1, pz + 2, 2);
        if (c.i == 18) click(c, px + 1, py, pz + 2, 2);
        // the gate: the player faces south (yaw 0), then north (180), then west (90)
        if (c.i == 22) click(c, px + 3, py, pz + 2, 2);
        if (c.i == 24) turn(c, 180.0F);
        if (c.i == 26) click(c, px + 3, py, pz + 2, 2);
        if (c.i == 28) click(c, px + 3, py, pz + 2, 2);
        if (c.i == 30) click(c, px - 3, py + 1, pz + 2, 2);
        // watched by the second player from here on
        if (c.i == 44) click(c, px + 1, py, pz + 2, 2);
        if (c.i == 46) click(c, px - 3, py, pz + 2, 2);
        if (c.i == 48) click(c, px + 3, py, pz + 2, 2);
        if (c.i == 50) turn(c, 90.0F);
        if (c.i == 52) click(c, px + 3, py, pz + 2, 2);
        if (c.i == 54) click(c, px + 3, py, pz + 2, 2);
        if (c.i == 56) turn(c, -135.0F);
        if (c.i == 58) click(c, px + 3, py, pz + 2, 2);
        // the lever: on (the lamp lights, the dust powers the wooden door), off, on
        if (c.i == 60 || c.i == 64 || c.i == 68) click(c, px - 2, py, pz + 3, 2);
        if (c.i == 80) click(c, px - 3, py + 1, pz + 2, 2);
        // the buttons: pressed, pressed again (nothing), released by their ticks (20, 30)
        if (c.i == 90 || c.i == 95) click(c, px + 2, py, pz + 3, 2);
        if (c.i == 100 || c.i == 104) click(c, px + 4, py, pz + 3, 2);
        if (c.i == 110) click(c, px - 1, py, pz + 2, 2);
        // a click on plain stone with an empty hand
        if (c.i == 112) click(c, px + 1, py, pz + 3, 2);
        // sneaking with stone in hand: the clicks are placements, not switches
        if (c.i == 130) selectSlot(c, 1);
        if (c.i == 131) action(c, 1);
        if (c.i == 133) click(c, px - 3, py + 1, pz + 2, 1);
        if (c.i == 135) click(c, px + 3, py, pz + 2, 1);
        if (c.i == 137) action(c, 2);
        if (c.i == 139) click(c, px - 2, py, pz + 3, 2);
        if (c.i == 141) click(c, px + 3, py, pz + 2, 2);
    }
}
