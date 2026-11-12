package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "flywater" (parity read audit, suspect 2): does flowing water push a flying player? {@code World.applyLiquidDrag} pushes
 * only {@code if (flow.length() > 0.0 && entity.hasLiquidCollision())}, and {@code PlayerEntity.hasLiquidCollision()} is
 * {@code !abilities.flying}. A one-wide stone channel (x px-3..px+6, rows pz-1 and pz+1 stone, floor from the stage) holds a water
 * source at px-2 and the flowing water it makes towards +x; the player stands in it at px (feet at the channel's floor level). At 3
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
            fill(c, px - 3, py, pz - 1, px + 6, py + 1, pz - 1, 1);
            fill(c, px - 3, py, pz + 1, px + 6, py + 1, pz + 1, 1);
            fill(c, px - 3, py, pz, px - 3, py + 1, pz, 1);
            fill(c, px + 7, py, pz, px + 7, py + 1, pz, 1);
            put(c, px - 2, py, pz, 9, 0);
        }
        if (c.i == 3) gameMode(c, 1);
        if (c.i == 5) abilities(c, 1 | 2 | 4 | 8);
        if (c.i == 25) abilities(c, 1 | 4 | 8);
    }
}
