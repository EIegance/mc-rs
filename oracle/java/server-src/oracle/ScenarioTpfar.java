package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "tpfar" (D230, play-test 2 items 3 and 9): {@code /tp} far from the spawn area, into terrain nobody has generated. The
 * operator (console {@code op probe}) is a creative flier (game mode at 4, the flying flag at 6: the server would otherwise let
 * the player fall) and teleports at 8 to (px + 500, 140, pz), at 120 to (px - 900, 140, pz + 700) and at 230 to (px, 140, pz +
 * 1500). Each teleport makes the original generate and populate the 21 x 21 chunks round the new position in one tick
 * ({@code PlayerManager.updateMountedMovingPlayer} -> the chunk watchers' {@code loadChunk}), then send them five a tick; sand and
 * gravel that the population left without support is ticked ({@code FallingBlock}: a falling-block entity, or at once when the
 * 65 x 65 x 65 area is not loaded). The packets of both connections and every entity's state are compared. A second player
 * stays at the spawn from 40.
 */
final class ScenarioTpfar extends CmdBase {
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    void before(Ctx c) throws Exception {
        start(c);
        // (population makes horses: the tracker's attribute set iterates in the order of the identity hashes)
        D167.hashes(c, hashed);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
        }
        console(c, 3, "op probe");
        chat(c, 4, "/gamemode 1");
        if (i == 6) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream out = new java.io.DataOutputStream(bo);
            out.writeByte(1 | 2 | 4 | 8);
            out.writeFloat(0.05F);
            out.writeFloat(0.1F);
            net.minecraft.network.packet.Packet ab = new net.minecraft.network.packet.PlayerAbilitiesPacket();
            ab.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, ab);
        }
        chat(c, 8, "/tp probe " + (px + 500) + " 140 " + pz);
        chat(c, 120, "/tp probe " + (px - 900) + " 140 " + (pz + 700));
        chat(c, 230, "/tp probe " + px + " 140 " + (pz + 1500));
    }
}
