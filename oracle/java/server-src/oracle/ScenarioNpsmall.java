package oracle;

import net.minecraft.entity.vehicle.HopperMinecartEntity;
import net.minecraft.network.packet.MenuClickButtonPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "npsmall" (NP2): the menu and spawn guards that a client can reach. A menu click (packet 108) on the player's own
 * inventory (window 0) and on an open chest (window 1): the base {@code onButtonClick} is false, nothing changes, the listeners
 * update. A hopper minecart right-clicked while the chest is open: the hopper menu replaces it, the chest is not closed (window
 * 2). A spawn egg of a spider used on the floor twice: the first with the world Random's {@code nextInt(100)} pinned to 0 (the
 * spider's jockey: a skeleton is added, then rides the spider), the second pinned to 1 (no jockey).
 */
final class ScenarioNpsmall extends StageBase {
    int cartId;
    int chestCartId;

    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 7, py, pz - 7, px + 7, py + 3, pz + 7, 0);
            fill(c, px - 7, py - 1, pz - 7, px + 7, py - 1, pz + 7, 1);
            put(c, px + 2, py, pz + 2, 54, 2);
        }
        if (c.i < 2) return;
        // the player's own inventory (window 0): the click is refused by the base menu
        if (c.i == 4) {
            MenuClickButtonPacket bp = new MenuClickButtonPacket();
            bp.menuId = 0;
            bp.buttonId = 0;
            PlayerProbe.queue(c.conn, c.lines, c.i, bp);
        }
        // a right-click on the chest opens window 1
        if (c.i == 6) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + 2, py, pz + 2, 1, -1, 0, 0, 0.5F, 0.5F, 0.5F));
        if (c.i == 8) {
            MenuClickButtonPacket bp = new MenuClickButtonPacket();
            bp.menuId = 1;
            bp.buttonId = 0;
            PlayerProbe.queue(c.conn, c.lines, c.i, bp);
        }
        // a hopper minecart about 2.8 blocks away (within 3 blocks: vanilla's interact limit is 9 squared without a line of sight, 36 with one),
        // right-clicked while the chest is open: window 2 replaces it, the chest stays open
        if (c.i == 10) {
            HopperMinecartEntity cart = new HopperMinecartEntity(c.world, px + 1.5, py, pz - 1.5);
            c.world.addEntity(cart);
            cartId = cart.networkId;
            c.lines.add("addmc i:" + c.i + " i:5 d:" + Long.toHexString(Double.doubleToRawLongBits(px + 1.5)) + " d:"
                    + Long.toHexString(Double.doubleToRawLongBits((double) py)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(pz - 1.5)));
        }
        if (c.i == 12) interact(c, cartId, 0);
        // a chest minecart about 3 blocks away, right-clicked while the hopper's window is open: openChestMenu closes that window
        // first (CloseInventoryMenu 2), then opens window 3
        if (c.i == 16) {
            net.minecraft.entity.vehicle.ChestMinecartEntity chest = new net.minecraft.entity.vehicle.ChestMinecartEntity(c.world, px - 1.5, py, pz - 1.5);
            c.world.addEntity(chest);
            chestCartId = chest.networkId;
            c.lines.add("addmc i:" + c.i + " i:1 d:" + Long.toHexString(Double.doubleToRawLongBits(px - 1.5)) + " d:"
                    + Long.toHexString(Double.doubleToRawLongBits((double) py)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(pz - 1.5)));
        }
        if (c.i == 18) interact(c, chestCartId, 0);
        // a spider's spawn egg (383, damage 52) used on the floor: the jockey roll (nextInt(100) == 0) pinned on, then off
        if (c.i == 19) give(c, 0, 383, 1, 52);
        if (c.i == 20) {
            PinRandom.world(c, 100, 0);
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px - 2, py - 1, pz + 2, 1, 383, 1, 52, 0.5F, 0.5F, 0.5F));
        }
        if (c.i == 21) PinRandom.world(c, 0, 0);
        // the same egg again, the roll pinned to 1: no jockey
        if (c.i == 23) give(c, 0, 383, 1, 52);
        if (c.i == 24) {
            PinRandom.world(c, 100, 1);
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px - 4, py - 1, pz + 2, 1, 383, 1, 52, 0.5F, 0.5F, 0.5F));
        }
        if (c.i == 25) PinRandom.world(c, 0, 0);
    }
}
