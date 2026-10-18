package oracle;

/**
 * Variant "b4qride" (B4): a rider and its mount in a nether portal block change nothing ({@code PortalBlock.onEntityCollision}
 * needs {@code vehicle == null && rider == null}); the player is invulnerable (a portal takes no time). A saddled pig stands next to
 * the player, which mounts it at 6; the portal block is set in the pig's cell at 10 and stays for 60 ticks; the client then dismounts
 * (sneak, action 1) and climbs down into the portal block: alone in it, the player travels (and the pig, left behind in the portal,
 * does so too).
 */
final class ScenarioB4qride extends ScenarioB4q {
    int pig = -1;

    int portalTick() {
        return -1;
    }

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 3) pig = ent(c, 0, 320, bx + 1.5, by, bz + 0.5, 0, 0, 0, 0).networkId;
        if (i == 6) interact(c, pig, 0);
        if (i == 10) put(c, 0, bx + 1, by, bz, 90, 0, 2);
        if (i == 3) {
            watch(0, bx + 1, by - 1, bz);
            watch(0, bx + 1, by + 1, bz);
        }
        if (i == 70) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.action(me(c).networkId, 1));
        if (i >= 74 && i < 80) {
            // the dismounted player climbs down into the portal block, a quarter of a block a tick
            net.minecraft.server.entity.living.player.ServerPlayerEntity p = me(c);
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y - 0.25, p.y - 0.25 + 1.62, p.z, p.yaw, p.pitch, false));
            return true;
        }
        return false;
    }
}
