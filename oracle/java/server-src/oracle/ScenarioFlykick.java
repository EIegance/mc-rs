package oracle;

/**
 * Variant "flykick" (S4, suites worldflykick with the default {@code allow-flight=false} and worldflykick1 with {@code true}):
 * {@code ServerPlayNetworkHandler.handlePlayerMove} counts the ticks a survival player hangs in the air with nothing under it
 * ({@code floatingTime}) and kicks it past 80 with "Flying is not enabled on this server" unless {@code isFlightEnabled()} (or it may
 * fly). At 5 the client reports a position 20 blocks higher (the vertical jump is not checked), then it stays there, not on the ground, for
 * the rest of the run.
 */
final class ScenarioFlykick extends Scenario {
    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i < 5) {
            standStill(c);
        } else if (i == 5) {
            PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y + 20.0, c.p.y + 21.62, c.p.z, c.p.yaw, c.p.pitch, false));
        } else {
            PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, false));
        }
    }
}
