package oracle;

import net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity;

/**
 * Variant "enddragon" (D163): the dragon fight and the way out. The {@link ScenarioEndenter} journey to the End; the player is
 * made invulnerable ({@code invul}) and given a diamond sword ({@code held}). At once the dragon is put next to the platform
 * with 8 health ({@code dmove i:tick i:networkId d:x d:y d:z f:yaw f:pitch}, {@code dhealth i:tick i:networkId f:health}: the fight
 * is shortened), put there again every 30 ticks while it lives, and the client hits whichever of its parts is within reach (a
 * part's network id follows the dragon's; the head takes the full damage, the others a quarter plus one). The dragon's death
 * lasts 200 ticks (experience orbs, the global sound, the exit portal and the egg at the end). Then the client is moved onto
 * the portal ({@code ptp i:tick d:x d:y d:z f:yaw f:pitch}: {@code networkHandler.teleport}), leaves the End (the game event of
 * the credits), and answers with the respawn request: it is back in the overworld with everything it had.
 */
final class ScenarioEnddragon extends ScenarioEndenter {
    int cx = Integer.MIN_VALUE, cz;
    int portalSeen = -1;
    boolean requested = false;

    EnderDragonEntity dragon(Ctx c) {
        for (Object o : c.server.worlds[2].entities) {
            if (o instanceof EnderDragonEntity) return (EnderDragonEntity) o;
        }
        return null;
    }

    void place(Ctx c, EnderDragonEntity d, double x, double y, double z, float yaw) {
        d.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.lines.add("dmove i:" + c.i + " i:" + d.networkId + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " f:" + f(0.0F));
    }

    int respawnTick = -1;

    void endStep(Ctx c, int since) throws Exception {
        if (!requested) {
            step(c, 0, 0, true);
            return;
        }
        if (respawnTick < 0) {
            // the respawn request goes out this tick; the credits keep the client from sending anything else
            respawnTick = c.i;
            c.lines.add("respawned i:" + c.i);
            return;
        }
        // the new player (the probe's own object is the old one): the client answers its teleport, then stands
        net.minecraft.entity.living.player.PlayerEntity np = (net.minecraft.entity.living.player.PlayerEntity) c.server.worlds[0].players.get(0);
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(np.x, np.y, np.y + 1.62, np.z, np.yaw, np.pitch, c.i > respawnTick + 1));
    }

    void endTick(Ctx c, int since) throws Exception {
        EnderDragonEntity d = dragon(c);
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
            held(c, 0, 276, 1, 0);
        }
        if (d != null && !d.removed) {
            cx = net.minecraft.util.math.MathHelper.floor(d.x);
            cz = net.minecraft.util.math.MathHelper.floor(d.z);
            if (since == 2) {
                d.setHealth(1.0F);
                c.lines.add("dhealth i:" + c.i + " i:" + d.networkId + " f:" + f(1.0F));
            }
            if (d.getHealth() > 0.0F) {
                if (since == 2 || since % 30 == 0) place(c, d, 97.5 + (since % 7), 50.5, 3.5 + (since % 5), 210.0F + since);
                if (since >= 3 && since % 2 == 0) {
                    for (net.minecraft.entity.Entity part : d.parts) {
                        double dx = part.x - c.p.x, dy = part.y - c.p.y, dz = part.z - c.p.z;
                        if (dx * dx + dy * dy + dz * dz < 30.0) {
                            interact(c, part.networkId, 1);
                            break;
                        }
                    }
                }
            }
        } else if (cx != Integer.MIN_VALUE && portalSeen < 0) {
            // the dragon's last tick made the exit portal and removed itself: the client steps onto it
            portalSeen = since;
            double x = cx + 1.5, y = 64.0, z = cz + 0.5;
            c.p.networkHandler.teleport(x, y, z, 0.0F, 0.0F);
            c.lines.add("ptp i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(0.0F) + " f:" + f(0.0F));
        }
        if (portalSeen >= 0 && !requested && c.p.dimension == 1 && since >= portalSeen + 4) {
            // the credits are over: the client asks to respawn
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeByte(1);
            net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
            cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, cs);
            requested = true;
        }
    }
}
