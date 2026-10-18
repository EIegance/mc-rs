package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4limbo" (B4): what the player does that left the End by a nether portal block (see {@link ScenarioB4end90}): it is in
 * the Nether's chunk map and its {@code world} is the Nether, but {@code PlayerManager.changeDimension} skipped {@code addEntity}
 * (the source dimension 1), so no entity list, tracker or {@code playerEntities} holds it. The client answers the teleport and then
 * walks, swings, places and digs blocks, drops an item, chats, jumps and clicks in its inventory, while a zombie pigman, an item and
 * a cow stand next to it.
 */
final class ScenarioB4limbo extends ScenarioB4end90 {
    int bx, by, bz;

    void limboTick(Ctx c) throws Exception {
        int s = since;
        if (s == 1) {
            bx = MathHelper.floor(c.p.x);
            by = MathHelper.floor(c.p.y);
            bz = MathHelper.floor(c.p.z);
            c.lines.add("limbo d:" + d(c.p.x) + " d:" + d(c.p.y) + " d:" + d(c.p.z));
        }
        if (s == 3) {
            held(c, 0, 4, 20, 0);
            held(c, 1, 276, 1, 0);
            held(c, 2, 297, 3, 0);
        }
        if (s == 5) {
            ent(c, -1, 57, bx + 3.5, by + 0.5, bz + 0.5, 0, 0, 0, 0);
            ent(c, -1, 92, bx - 3.5, by + 0.5, bz + 0.5, 0, 0, 0, 0);
            ent(c, -1, 1, bx + 1.5, by + 0.5, bz + 1.5, 0, 0, 0, 0);
        }
        if (s >= 10 && s < 30) {
            step(c, 0.25, 0, true);
            return;
        }
        if (s == 30) {
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.EntityAnimationPacket(c.p, 1));
        }
        if (s == 32) {
            // a block placed on the top face of the block below the feet's neighbour
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(MathHelper.floor(c.p.x) + 1, by - 1, bz, 1, 4, 20, 0, 0.5F, 1.0F, 0.5F));
        }
        if (s == 36) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, MathHelper.floor(c.p.x) + 1, by - 1, bz, 4));
        if (s >= 36 && s < 56) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.EntityAnimationPacket(c.p, 1));
        if (s == 56) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(2, MathHelper.floor(c.p.x) + 1, by - 1, bz, 4));
        if (s == 60) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(4, 0, 0, 0, 0));
        if (s == 62) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.ChatMessagePacket("hello from limbo"));
        if (s == 64) selectSlot(c, 2);
        if (s == 66) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 297, 3, 0, 0.0F, 0.0F, 0.0F));
        if (s >= 70 && s < 76) {
            // a jump: up, and back down
            net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles pk = new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y + (s < 73 ? 0.42 : 0.0), c.p.y + (s < 73 ? 0.42 : 0.0) + 1.62, c.p.z, c.p.yaw, c.p.pitch, s >= 73);
            PlayerProbe.queue(c.conn, c.lines, c.i, pk);
            return;
        }
        if (s >= 80 && s < 100) {
            step(c, 0, -0.25, true);
            return;
        }
        step(c, 0, 0, true);
    }
}
