package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.monster.EndermanEntity;

/**
 * Variant "enderman" (T6, N8): endermen with {@code World.random} and every Random free-running for 2000 ticks. A stone platform 61 x 61
 * with clear air above ({@code wfill}) round the player at 2; eight gardens of 9 x 9 cells, a block of one kind in every cell with both offsets even (pillars with lanes between)
 * (grass, sand, gravel, TNT in the north row under a roof of stone; pumpkin, flowers on dirt, melon, clay in the south row in the open),
 * two endermen (58) in each at 4 ({@code cmob}); daylight (6000 at 1). Per tick the endermen pick blocks up (1 in 20 ticks, a random
 * cell within 2 horizontally and 3 up), put them down again (1 in 2000), teleport in the sun (the open row), look at nothing; the
 * client is a vulnerable player standing still, healed every tick ({@code health i:tick f:20}: the blows of an angry enderman do
 * not kill it) and the scenario:
 * <ul>
 * <li>300..335, 600..611, 1600..1611: the client looks at one enderman ({@code lookAt}: the client's yaw and pitch) for 12 ticks (the
 *     first time 36): the stare (the creepy sound every tick, the sixth makes it angry and the player its target; the first time it
 *     comes up to the player and teleports away while looked at), then away for the rest;</li>
 * <li>60..300 in rounds of 40 ticks every enderman picks a block up whenever one is in reach, then puts it down at the first spot that
 *     takes it ({@code epin}: their Randoms pinned, as PinRandom does for a villager's golem);</li>
 * <li>340: the server moves the player far from the angry one ({@code ptp}): the target is out of reach, 30 ticks later it teleports
 *     beside the player ({@code teleportTo(target)}), at 410 to the other end of the platform (the far-away count starts again), back at 520;</li>
 * <li>700..760 the player wears a pumpkin ({@code garmor}): a stare at 710..729 does nothing;</li>
 * <li>900 and 1500: the first enderman that carries a block is saved ({@code writeNbt}), removed and read back ({@code
 *     Entities.create(nbt)}), recorded as {@code dnbt i:tick x:bytes} after {@code mkill};</li>
 * <li>1100..1400 rain (the open row is hurt and teleports), at 1500 night (15000: {@code wtime i:tick l:dayTime}).</li>
 * </ul>
 */
final class ScenarioEnderman extends ScenarioLeft {
    static final int[] KINDS = {2, 12, 13, 46, 86, 37, 103, 82};
    int[][] ids = new int[8][2];
    int extra = -1;
    float lookYaw = Float.NaN, lookPitch = Float.NaN;
    double homeX, homeY, homeZ;

    boolean secondPlayer() {
        return false;
    }

    int gx(int g) {
        return px + new int[]{-18, -6, 6, 18}[g % 4];
    }

    int gz(int g) {
        return pz + (g < 4 ? -12 : 12);
    }

    void cell(Ctx c, int x, int y, int z, int id) {
        ScenarioPvp.fill(c, x, y, z, x, y, z, id);
    }

    void lookAt(Ctx c, Entity e) {
        if (e == null) return;
        double dx = e.x - c.p.x, dy = (e.y + e.height / 2.0F) - (c.p.y + 1.62), dz = e.z - c.p.z;
        lookYaw = (float) (-Math.atan2(dx, dz) * 180.0 / Math.PI);
        lookPitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
    }

    void stare(Ctx c, int from, int to, int nid) {
        if (c.i == from - 1) lookAt(c, entity(c, nid));
        if (c.i >= from && c.i < to) lookAt(c, entity(c, nid));
        if (c.i == to) {
            // away: the other way, level
            lookYaw = c.p.yaw + 180.0F;
            lookPitch = 0.0F;
        }
    }

    void reload(Ctx c) throws Exception {
        for (Object o : c.world.entities) {
            if (!(o instanceof EndermanEntity)) continue;
            EndermanEntity e = (EndermanEntity) o;
            if (e.removed || e.getCarriedBlock() == 0) continue;
            net.minecraft.nbt.NbtCompound tag = new net.minecraft.nbt.NbtCompound();
            if (!e.writeNbt(tag)) throw new IllegalStateException("no saved form");
            tag.putLong("UUIDMost", 1234L);
            tag.putLong("UUIDLeast", 5678L);
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            net.minecraft.nbt.NbtIo.write(tag, new java.io.DataOutputStream(bo));
            int old = e.networkId;
            e.remove();
            c.lines.add("mkill i:" + c.i + " i:" + old);
            Entity fresh = net.minecraft.entity.Entities.create(tag, c.world);
            c.world.addEntity(fresh);
            c.lines.add("dnbt i:" + c.i + " i:0 " + ServerProbe.hex(bo.toByteArray()));
            return;
        }
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) {
            c.world.getData().setTimeOfDay(6000L);
            c.world.getGameRules().set("doMobSpawning", "false");
        }
        if (i == 2) level(c, 30);
        if (i == 3) {
            // a roof of stone over the lane where the enderman of the long stare will stand (no sun there)
            ScenarioPvp.fill(c, px + 3, py + 4, pz - 2, px + 8, py + 4, pz + 3, 1);
            for (int g = 0; g < 8; g++) {
                int x0 = gx(g), z0 = gz(g);
                if (KINDS[g] == 37) ScenarioPvp.fill(c, x0 - 4, py - 1, z0 - 4, x0 + 4, py - 1, z0 + 4, 3);
                for (int dx = -4; dx <= 4; dx++) {
                    for (int dz = -4; dz <= 4; dz++) {
                        if (((dx | dz) & 1) == 0) cell(c, x0 + dx, py, z0 + dz, KINDS[g]);
                    }
                }
                if (g < 4) ScenarioPvp.fill(c, x0 - 5, py + 5, z0 - 5, x0 + 5, py + 5, z0 + 5, 1);
            }
        }
        if (i == 4) {
            for (int g = 0; g < 8; g++) {
                ids[g][0] = mob(c, 58, gx(g) + 1.5, py, gz(g) + 0.5);
                ids[g][1] = mob(c, 58, gx(g) - 0.5, py, gz(g) + 0.5);
            }
            homeX = c.p.x;
            homeY = c.p.y;
            homeZ = c.p.z;
        }
        // the client is healed
        if (i > 4 && c.p.getHealth() < 20.0F && c.p.getHealth() > 0.0F) {
            c.p.setHealth(20.0F);
            c.lines.add("health i:" + i + " f:" + ScenarioPvp.hexf(20.0F));
        }
        if (i == 299) extra = mob(c, 58, px + 5.5, py, pz + 0.5);
        stare(c, 300, 336, extra);
        stare(c, 600, 612, ids[4][0]);
        stare(c, 710, 730, ids[5][1]);
        stare(c, 1600, 1612, ids[1][1]);
        if (i == 340) ptp(c, px + 27.5, py, pz + 0.5);
        if (i == 410) ptp(c, px - 27.5, py, pz + 0.5);
        if (i >= 60 && i <= 300 && (i - 60) % 40 == 0) pins(c, i);
        if (i == 520) ptp(c, homeX, homeY, homeZ);
        if (i == 700) armor(c, 86);
        if (i == 760) armor(c, 0);
        if (i == 900 || i == 1500) reload(c);
        if (i == 1100) weather(c, true);
        if (i == 1400) weather(c, false);
        if (i == 1500) {
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1500 l:15000");
        }
        // the client's packet
        float yaw = Float.isNaN(lookYaw) ? c.p.yaw : lookYaw;
        float pitch = Float.isNaN(lookPitch) ? c.p.pitch : lookPitch;
        PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, yaw, pitch, true));
    }

    /** The rolls pinned, in rounds of 40 ticks from 60 to 300: every enderman picks up a block when it can (nextInt(20) is 0), then puts it
     * down at the first spot that will take it (nextInt(2000) is 0), and so on; recorded as {@code epin}. */
    void pins(Ctx c, int i) throws Exception {
        for (int g = 0; g < 8; g++) {
            for (int k = 0; k < 2; k++) {
                Entity e = entity(c, ids[g][k]);
                if (e == null) continue;
                int phase = (i - 60) / 40;
                PinRandom.entity(c, e, i == 300 ? 0 : phase % 2 == 0 ? 20 : 2000, 0);
            }
        }
    }

    void ptp(Ctx c, double x, double y, double z) {
        c.p.networkHandler.teleport(x, y, z, c.p.yaw, c.p.pitch);
        c.lines.add("ptp i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + ScenarioPvp.hexf(c.p.yaw) + " f:" + ScenarioPvp.hexf(c.p.pitch));
    }

    void armor(Ctx c, int id) {
        c.p.inventory.armor[3] = id == 0 ? null : new net.minecraft.item.ItemStack(id, 1, 0);
        c.lines.add("garmor i:" + c.i + " i:3 i:" + id);
    }

    void weather(Ctx c, boolean on) {
        c.world.getData().setRaining(on);
        c.world.getData().setRainTime(100000);
        c.lines.add("wweather i:" + c.i + " i:" + (on ? 1 : 0) + " i:100000");
    }
}
