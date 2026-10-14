package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.network.packet.CustomPayloadPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "beaconjump" (D196): a beacon's jump boost. A two-layer iron pyramid (the second layer allows jump boost as the
 * primary effect); at 100 the client opens the beacon, shift-clicks an emerald in and sends the {@code MC|Beacon} payload
 * with jump boost (8) at 106. From about tick 160 the beacon gives the player jump boost I, which takes one block off
 * every fall ({@code LivingEntity.takeFallDamage}: {@code ceil(distance - 3 - (amplifier + 1))}). At 200 the client falls
 * into a 7-deep pit (damage 3 instead of 4), at 220 it jumps 4.2 blocks above the floor and falls (1 instead of 2), at 240
 * 3.5 blocks (none instead of 1). {@code Item.random} is not drawn. A second player joins at 40 (in range too).
 */
final class ScenarioBeaconjump extends Scenario {
    static final int D = 7;
    int px, py, pz, bx, by, bz;
    int menuId = 0;
    double fx, fy, fz, vy, bottom;
    boolean falling = false;
    final int[] trialTick = {200, 220, 240};
    final double[] trialH = {-1.0, 4.2, 3.5};

    void pos(Ctx c, double y, boolean ground) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(fx, y, y + 1.62, fz, c.p.yaw, c.p.pitch, ground));
    }

    void click(Ctx c, int slot, int mode) throws Exception {
        ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
        ItemStack expect = cur == null ? null : cur.copy();
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(menuId, slot, 0, ++PlayerProbe.interaction, mode, expect));
    }

    void before(Ctx c) throws Exception {
        boolean sent = false;
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            bx = px + 3;
            by = py + 2;
            bz = pz + 3;
            PotionUtil.fill(c, bx - 5, py, bz - 5, bx + 5, py + 40, bz + 5, 0, 0);
            PotionUtil.fill(c, bx, py + 41, bz, bx, 250, bz, 0, 0);
            PotionUtil.fill(c, bx, by, bz, bx, by, bz, 138, 0);
            PotionUtil.fill(c, bx - 1, by - 1, bz - 1, bx + 1, by - 1, bz + 1, 42, 0);
            PotionUtil.fill(c, bx - 2, by - 2, bz - 2, bx + 2, by - 2, bz + 2, 42, 0);
            fx = c.p.x;
            fy = c.p.y;
            fz = c.p.z;
            bottom = py - D;
        }
        if (c.i == 199) {
            // the pit under the client, walled in stone (dug late: a client hanging in the air for 80 ticks is kicked)
            PotionUtil.fill(c, px - 1, py - D - 1, pz - 1, px + 1, py - 1, pz + 1, 1, 0);
            PotionUtil.fill(c, px, py - D, pz, px, py - 1, pz, 0, 0);
        }
        if (c.i == 4) PotionUtil.give(c, 0, 388, 1, 0);
        if (c.i == 100) {
            ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(bx, by, bz, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 1.0F, 0.5F));
            menuId = menuId % 100 + 1;
        }
        if (c.i == 104) click(c, 28, 1);
        if (c.i == 106) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
            o.writeInt(8);
            o.writeInt(0);
            PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket("MC|Beacon", bo.toByteArray()));
        }
        if (c.i == 110) PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId));
        // the client falls into the pit (a standing client otherwise)
        for (int k = 0; k < trialTick.length; k++) {
            if (c.i == trialTick[k]) {
                falling = true;
                vy = 0.0;
                if (trialH[k] > 0) {
                    fy = bottom + trialH[k];
                    pos(c, fy, false);
                    sent = true;
                }
            }
        }
        if (falling && !sent) {
            vy = (vy - 0.08) * 0.98;
            double ny = fy + vy;
            boolean ground = false;
            if (ny <= bottom) {
                ny = bottom;
                ground = true;
                falling = false;
            }
            fy = ny;
            pos(c, ny, ground);
            sent = true;
        }
        if (!sent) standStill(c);
    }
}
