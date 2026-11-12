package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "flywater" (parity read audit, suspect 2): does flowing water push a flying player? {@code World.applyLiquidDrag} pushes
 * only {@code if (flow.length() > 0.0 && entity.hasLiquidCollision())}, and {@code PlayerEntity.hasLiquidCollision()} is
 * {@code !abilities.flying}. The player stands in a one-cell stone shaft (floor from the stage) that holds a water source at the top
 * and falling water below it (a waterfall: the flow's vertical push is observable on a standing player). At 3
 * the player becomes creative, at 5 the flying flag arrives (PlayerAbilitiesPacket, as the client's double jump), at 25 the flag
 * is withdrawn (creative, not flying). The player's state (velocity included) is compared every tick (pstate).
 */
final class ScenarioFlywater extends StageMode {
    void abilities(Ctx c, int flags) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream out = new java.io.DataOutputStream(bo);
        out.writeByte(flags);
        out.writeFloat(0.05F);
        out.writeFloat(0.1F);
        net.minecraft.network.packet.Packet ab = new net.minecraft.network.packet.PlayerAbilitiesPacket();
        ab.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, ab);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 8, py, pz - 4, px + 8, py + 6, pz + 4, 0);
            fill(c, px - 8, py - 1, pz - 4, px + 8, py - 1, pz + 4, 1);
            // a one-cell shaft around the player: stone on the four sides up to py+3, a stone lid, a water source at py+3 and falling water
            // (metadata 8, next to solid sides: `LiquidBlock.getFlow` adds (0, -6, 0)) below it, in the player's cell too
            fill(c, px - 1, py, pz - 1, px + 1, py + 3, pz + 1, 1);
            fill(c, px - 1, py + 4, pz - 1, px + 1, py + 4, pz + 1, 1);
            fill(c, px, py, pz, px, py + 3, pz, 0);
            put(c, px, py + 3, pz, 9, 0);
            put(c, px, py + 2, pz, 8, 8);
            put(c, px, py + 1, pz, 8, 8);
            put(c, px, py, pz, 8, 8);
        }
        if (c.i == 3) gameMode(c, 1);
        if (c.i == 5) abilities(c, 1 | 2 | 4 | 8);
        if (c.i == 25) abilities(c, 1 | 4 | 8);
    }
}
