package oracle;

/**
 * Variant "flywater" (parity read audit, suspect 2): does flowing water push a flying player? {@code World.applyLiquidDrag} pushes
 * only {@code if (flow.length() > 0.0 && entity.hasLiquidCollision())}, and {@code PlayerEntity.hasLiquidCollision()} is
 * {@code !abilities.flying}. A one-cell stone shaft around the player (stone on the four sides up to py+3, a lid at py+4) is made at 3;
 * at 4 the player becomes creative, at 6 the flying flag arrives (PlayerAbilitiesPacket, as the client's double jump); at 9 a water
 * source is put at py+3 and falling water (metadata 8, next to solid sides: {@code LiquidBlock.getFlow} adds (0, -6, 0)) below it, in
 * the player's cell too; at 30 the flag is withdrawn (creative, not flying). The blocks of the box and the player's state (velocity
 * included) are compared every tick ({@link EdgeBase}, pstate).
 */
final class ScenarioFlywater extends EdgeBase {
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
        begin(c);
        int i = c.i;
        if (i == 2) stage(c);
        if (i == 3) {
            for (int x = px - 1; x <= px + 1; x++) {
                for (int z = pz - 1; z <= pz + 1; z++) {
                    for (int y = py; y <= py + 3; y++) {
                        if (x != px || z != pz) cartPut(c, x, y, z, 1, 0, 3);
                    }
                    cartPut(c, x, py + 4, z, 1, 0, 3);
                }
            }
        }
        if (i == 4) {
            c.p.setGameMode(net.minecraft.world.WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:" + i + " i:1");
        }
        if (i == 6) abilities(c, 1 | 2 | 4 | 8);
        if (i == 9) {
            cartPut(c, px, py + 3, pz, 9, 0, 3);
            cartPut(c, px, py + 2, pz, 8, 8, 3);
            cartPut(c, px, py + 1, pz, 8, 8, 3);
            cartPut(c, px, py, pz, 8, 8, 3);
        }
        if (i == 30) abilities(c, 1 | 4 | 8);
        runSched(c);
    }
}
