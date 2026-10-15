package oracle;

import net.minecraft.util.math.MathHelper;
import net.minecraft.world.WorldSettings;

/**
 * Variant "endcreative" (D238): a CREATIVE player WALKS into an end portal. The player is made creative at tick 3; at tick 5 a
 * 2 x 3 patch of end portal blocks is put one cell east of the standing player (a stone floor under it); the client walks
 * 0.5 blocks east at ticks 6 and 7. The second packet's {@code player.move(dx, dy, dz)} (the player's own tick, before it,
 * only falls) touches the portal block: {@code ServerPlayerEntity.changeDimension(1)} teleports (100, 50, 0), carries the
 * player to the End and returns into {@code ServerPlayNetworkHandler.handlePlayerMove}, which goes on with the world it read
 * before the move ({@code var2}): a survivor is sent back by "moved wrongly" (the teleport target is the End's), a creative player
 * is not, so {@code updatePositionAndAngles(packet x, y, z)} puts it at the OVERWORLD coordinates of the packet inside the End
 * and {@code PlayerManager.move} of the End's chunk map follows.
 *
 * <p>The client that never answers the platform teleports (the Rust client of the play-test did not): it goes on with its own
 * place, a free fall from the portal in a world with no floor there (the End's void: x 268, z 200 is far from the island), so
 * {@code teleported} stays false: the handler's {@code teleport} to the platform repeats every 20 ticks (the server's player is
 * put at (100, 49, 0), the chunk watchers of the End's player manager stay around the overworld coordinates, the platform's
 * chunks are not watched any more), and every other packet is ignored. The player is invulnerable from the arrival (the void and
 * the ender dragon do not decide the run).
 */
final class ScenarioEndcreative extends ScenarioEndenter {
    static final double TX = 254.5, TZ = 263.5;
    double cx, cy, cz, cvy;

    void script(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) {
            standStill(c);
            c.lines.add("viewdist i:4");
            return;
        }
        if (i == 2) {
            // far from the origin, so that the End chunks the player's manager has around the platform and around the overworld
            // coordinates overlap little (and the unload queue has the order the live game had)
            double x = TX, y = c.p.y, z = TZ;
            c.p.networkHandler.teleport(x, y, z, 0.0F, 0.0F);
            c.lines.add("ptp i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(0.0F) + " f:" + f(0.0F));
        }
        if (i == 3) {
            c.p.setGameMode(WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:" + i + " i:1");
        }
        if (i == 5) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 5, py - 3, pz - 5, px + 5, py - 1, pz + 5, 1);
            fill(c, px - 5, py, pz - 5, px + 5, py + 4, pz + 5, 0);
            for (int x = px + 1; x <= px + 2; x++) for (int z = pz - 1; z <= pz + 1; z++) setb(c, x, py, z, 119, 0, 2);
        }
        int dim = c.p.dimension;
        if (dim != lastDim) {
            lastDim = dim;
            arrival = i;
            // (the server put the player at the packet's overworld place: that is where the client believes it is)
            cx = c.p.x;
            cy = c.p.y;
            cz = c.p.z;
            cvy = 0.0;
        }
        if (arrival >= 0 && dim == 1) {
            endTick(c, i - arrival);
            endStep(c, i - arrival);
            return;
        }
        step(c, i == 6 || i == 7 ? 0.5 : 0, 0, true);
    }

    /** The client falls (gravity 0.08, drag 0.98) and sends its place every tick, whatever the server says. */
    void endStep(Ctx c, int since) throws Exception {
        cvy = (cvy - 0.08) * 0.98;
        cy += cvy;
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(cx, cy, cy + 1.62, cz, 0.0F, 0.0F, false));
    }

    void endTick(Ctx c, int since) throws Exception {
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
        }
    }
}
