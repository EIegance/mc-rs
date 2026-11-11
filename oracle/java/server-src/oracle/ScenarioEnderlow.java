package oracle;

import net.minecraft.entity.Entity;

/**
 * Variant "enderlow" (playtest report: an angry enderman does not come for a player who is in a space too low for it, it "wanders"): one
 * enderman (58) outside a low tunnel, the player inside it; every Random free-running for 800 ticks (the enderman's free draws decide its
 * rolls: pick-ups find only stone and the sun is shut out by a roof).
 * A stone floor 61 x 61 with clear air above ({@code wfill}) and a stone roof 8 up round the player at 2; at 3 a tunnel along +x from px + 6
 * to px + 30 (stone walls at pz - 1 and pz + 1, roof at py + 2: one block wide, two high, too low for the 2.9 tall enderman). Per tick:
 * <ul>
 * <li>4: the player is moved into the tunnel 4.5 blocks from its mouth ({@code ptp}), the enderman (58) is made at px - 3.5 (14 blocks
 *     away, in the open);</li>
 * <li>8..30: the player looks at the enderman (the creepy sound, the sixth tick of the stare makes it angry and the player its target;
 *     the line of sight passes under the roof's mouth), then looks away; the client is healed every tick;</li>
 * <li>30..300: it has the target and cannot get to the player: what it does is the question;</li>
 * <li>300: the player steps deeper into the tunnel, 15 blocks from the enderman's side of the mouth; 450: to 27.5 (out of the 16 of its
 *     search and the 256 of its far-away count); 600: back near the mouth, and 610..640 the player stares at the enderman again.</li>
 * </ul>
 * The test compares every packet and every entity's state each tick (position, velocity, yaw to the bit) and prints a trace of the enderman.
 */
final class ScenarioEnderlow extends ScenarioLeft {
    int eid = -1;
    float lookYaw = Float.NaN, lookPitch = Float.NaN;

    boolean secondPlayer() {
        return false;
    }

    void lookAt(Ctx c, Entity e) {
        if (e == null) return;
        double dx = e.x - c.p.x, dy = (e.y + e.height / 2.0F) - (c.p.y + 1.62), dz = e.z - c.p.z;
        lookYaw = (float) (-Math.atan2(dx, dz) * 180.0 / Math.PI);
        lookPitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
    }

    void stare(Ctx c, int from, int to) {
        if (c.i >= from - 1 && c.i < to) lookAt(c, entity(c, eid));
        if (c.i == to) {
            lookYaw = c.p.yaw + 180.0F;
            lookPitch = 0.0F;
        }
    }

    void ptp(Ctx c, double x, double y, double z) {
        c.p.networkHandler.teleport(x, y, z, c.p.yaw, c.p.pitch);
        c.lines.add("ptp i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + ScenarioPvp.hexf(c.p.yaw) + " f:" + ScenarioPvp.hexf(c.p.pitch));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) {
            c.world.getData().setTimeOfDay(6000L);
            c.world.getGameRules().set("doMobSpawning", "false");
        }
        if (i == 2) level(c, 30);
        if (i == 3) {
            // no sun anywhere on the platform (an enderman in daylight teleports and drops its target)
            ScenarioPvp.fill(c, px - 30, py + 8, pz - 30, px + 30, py + 8, pz + 30, 1);
            // the tunnel: walls, then the roof
            ScenarioPvp.fill(c, px + 6, py, pz - 1, px + 30, py + 1, pz - 1, 1);
            ScenarioPvp.fill(c, px + 6, py, pz + 1, px + 30, py + 1, pz + 1, 1);
            ScenarioPvp.fill(c, px + 6, py + 2, pz - 1, px + 30, py + 2, pz + 1, 1);
        }
        if (i == 4) {
            ptp(c, px + 10.5, py, pz + 0.5);
            eid = mob(c, 58, px - 3.5, py, pz + 0.5);
        }
        if (i > 4 && c.p.getHealth() < 20.0F && c.p.getHealth() > 0.0F) {
            c.p.setHealth(20.0F);
            c.lines.add("health i:" + i + " f:" + ScenarioPvp.hexf(20.0F));
        }
        stare(c, 8, 30);
        if (i == 300) ptp(c, px + 19.5, py, pz + 0.5);
        if (i == 450) ptp(c, px + 27.5, py, pz + 0.5);
        if (i == 600) ptp(c, px + 10.5, py, pz + 0.5);
        stare(c, 610, 640);
        float yaw = Float.isNaN(lookYaw) ? c.p.yaw : lookYaw;
        float pitch = Float.isNaN(lookPitch) ? c.p.pitch : lookPitch;
        PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, yaw, pitch, true));
    }
}
