package oracle;

import java.util.Random;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.Packet;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;

/**
 * Variant "mpsoak" (B2, many players): the "portal2p" scenario (the first player lights a portal, travels to the Nether and back,
 * the second joins at 40 and stands at the spawn) with two more players in the overworld, who join, fight, die, respawn, ride and
 * leave at staggered ticks while mobs target them (500 ticks, night from 50):
 * <ul>
 * <li>60: {@code probe3} joins (an iron sword at 64), 90: {@code probe4}; each stands (an on-ground packet per tick) and its client
 *     answers its own teleports (login, respawn);
 * <li>100: zombies (the nearest one is struck by probe3 every 7 ticks), skeletons with bows and pigs round the players; 110: items
 *     dropped between them (picked up by whoever is nearest); 200 and 420: more mobs;
 * <li>150: a boat under probe4, which gets in at 152; 160: probe3's health is set to 4 (the zombies finish it; its client asks to
 *     respawn three ticks after the death and answers the teleport); 260: probe4's connection is lost while it rides (the saved
 *     player has a {@code Riding} compound); 300: probe4 joins again (the boat is made again from the file); 340: probe3 leaves; 380:
 *     probe3 joins again.
 * </ul>
 * Records ({@code mp*}, replayed by {@code common/mp.rs}; see {@link MpPlayers}): {@code mphealth i:tick i:n f:health},
 * {@code mpgive i:tick i:n i:slot i:id i:count i:damage}, {@code mpmob i:tick i:kind d:x d:y d:z f:yaw i:weapon}, {@code mpitem},
 * {@code mpboat}, {@code mptime}; a session's packets are {@code sent<n>}.
 */
final class ScenarioMpsoak extends ScenarioPortal2p {
    final MpPlayers mp = new MpPlayers();
    final Random rnd = new Random(7007);
    int boat = -1;
    int arrival7 = -1;

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void mob(Ctx c, int kind, double x, double z, int weapon) {
        double y = c.world.getSurfaceHeight(net.minecraft.util.math.MathHelper.floor(x), net.minecraft.util.math.MathHelper.floor(z));
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        float yaw = 90.0F * rnd.nextInt(4);
        m.setPositionAndAngles(x, y, z, yaw, 0.0F);
        if (weapon > 0) m.setEquipment(0, new ItemStack(weapon, 1, 0));
        c.world.addEntity(m);
        c.lines.add("mpmob i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " i:" + weapon);
    }

    void wave(Ctx c, ServerPlayerEntity around, int zombies, int skeletons, int pigs) {
        for (int k = 0; k < zombies + skeletons + pigs; k++) {
            int kind = k < zombies ? 54 : (k < zombies + skeletons ? 51 : 90);
            double a = rnd.nextDouble() * Math.PI * 2.0, r = 6.0 + rnd.nextDouble() * 6.0;
            mob(c, kind, around.x + Math.cos(a) * r, around.z + Math.sin(a) * r, kind == 51 ? 261 : (kind == 54 && rnd.nextBoolean() ? 267 : 0));
        }
    }

    void item(Ctx c, double x, double y, double z, int id, int count) {
        c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, x, y, z, new ItemStack(id, count, 0)));
        c.lines.add("mpitem i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:" + id + " i:" + count + " i:0");
    }

    /** The nearest living monster to the player within 4 blocks. */
    void strike(Ctx c, int n, ServerPlayerEntity p) throws Exception {
        Entity best = null;
        double bd = 16.0;
        for (Object o : c.world.entities) {
            Entity e = (Entity) o;
            if (!(e instanceof net.minecraft.entity.living.mob.monster.MonsterEntity) || e.removed || ((net.minecraft.entity.living.LivingEntity) e).getHealth() <= 0.0F) continue;
            double dx = e.x - p.x, dy = e.y - p.y, dz = e.z - p.z;
            double dd = dx * dx + dy * dy + dz * dz;
            if (dd < bd) {
                bd = dd;
                best = e;
            }
        }
        if (best == null) return;
        mp.send(c, n, new net.minecraft.network.packet.EntityAnimationPacket(p, 1));
        net.minecraft.network.packet.PlayerInteractEntityPacket pie = new net.minecraft.network.packet.PlayerInteractEntityPacket();
        pie.playerId = p.networkId;
        pie.targetId = best.networkId;
        pie.action = 1;
        mp.send(c, n, pie);
    }

    void give(Ctx c, int n, int slot, int id, int count) {
        ServerPlayerEntity p = mp.of(c, n);
        p.inventory.items[slot] = new ItemStack(id, count, 0);
        c.lines.add("mpgive i:" + c.i + " i:" + n + " i:" + slot + " i:" + id + " i:" + count + " i:0");
    }

    void before(Ctx c) throws Exception {
        // ScenarioPortal.before calls ChunkIo.waitUntilFinished() every tick, which opens the probe's IO gate (PlayerProbe.drainIo,
        // ChunkIo) and leaves it open for the tick: the File IO Thread then writes the first Nether unload's chunks while the
        // server thread still works on the queued-chunks set, and one tick in two captures drew one identity hash more (every later
        // tickorder shifted, then the random block ticks). The gate is closed again before the tick runs.
        String gate = System.getProperty("oracle.iogate");
        super.before(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
        int i = c.i;
        if (i == 50) {
            c.world.getData().setTimeOfDay(14000L);
            c.lines.add("mptime i:50 l:14000");
        }
        for (int n = 3; n < MpPlayers.MAX; n++) {
            if (mp.tick(c, n) && (n == 3 || n == 6)) {
                if (i >= 108 && i % 7 == 0 && (n == 3 ? i < 340 : i > 385)) strike(c, n, mp.of(c, n));
            }
        }
        if (i == 60) mp.login(c, 3, 3);
        if (i == 64) give(c, 3, 0, 267, 1);
        if (i == 90) mp.login(c, 4, 4);
        if (i == 100) wave(c, MpPlayers.player(c, 3), 4, 2, 2);
        if (i == 110) {
            ServerPlayerEntity a = MpPlayers.player(c, 3), b = MpPlayers.player(c, 4);
            for (int k = 0; k < 8; k++) {
                int[] it = {4, 280, 5, 12, 263, 296};
                item(c, (a.x + b.x) / 2 + rnd.nextInt(5) - 2, a.y + 1.0, (a.z + b.z) / 2 + rnd.nextInt(5) - 2, it[rnd.nextInt(it.length)], 1 + rnd.nextInt(8));
            }
        }
        // probe7 walks into p1's portal at 112 (three blocks ahead of the spot p1 started on), travels after 80 ticks (while p1 is in the
        // Nether too), stands there and is killed 40 ticks after the arrival: it respawns in the overworld
        if (i == 108) mp.login(c, 7, 7);
        if (i == 110) {
            ServerPlayerEntity p7 = mp.of(c, 7);
            p7.setPositionAndAngles(px + 0.5, py, pz + 0.5, 0.0F, 0.0F);
            c.lines.add("mpat i:" + i + " i:7 d:" + d(p7.x) + " d:" + d(p7.y) + " d:" + d(p7.z) + " f:" + f(p7.yaw) + " f:" + f(p7.pitch));
        }
        if (i >= 112 && i < 124 && mp.active[7]) {
            ServerPlayerEntity p7 = mp.of(c, 7);
            mp.send(c, 7, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p7.x, p7.y, p7.y + 1.62, p7.z + 0.25, p7.yaw, p7.pitch, true));
        }
        ServerPlayerEntity p7 = mp.active[7] ? mp.of(c, 7) : null;
        if (p7 != null && p7.dimension == -1 && arrival7 < 0) {
            arrival7 = i;
        }
        if (arrival7 >= 0 && i == arrival7 + 40 && p7 != null && p7.getHealth() > 0.0F) {
            boolean took = p7.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
            c.lines.add("mpkill i:" + i + " i:7 i:" + (took ? 1 : 0));
        }
        if (i == 150) {
            ServerPlayerEntity p4 = MpPlayers.player(c, 4);
            net.minecraft.entity.vehicle.BoatEntity b = new net.minecraft.entity.vehicle.BoatEntity(c.world, p4.x, p4.y, p4.z);
            c.world.addEntity(b);
            boat = b.networkId;
            c.lines.add("mpboat i:" + i + " d:" + d(p4.x) + " d:" + d(p4.y) + " d:" + d(p4.z));
        }
        if (i == 152) {
            ServerPlayerEntity p4 = MpPlayers.player(c, 4);
            net.minecraft.network.packet.PlayerInteractEntityPacket pie = new net.minecraft.network.packet.PlayerInteractEntityPacket();
            pie.playerId = p4.networkId;
            pie.targetId = boat;
            pie.action = 0;
            mp.send(c, 4, pie);
        }
        if (i == 160) {
            ServerPlayerEntity p3 = MpPlayers.player(c, 3);
            p3.setHealth(4.0F);
            c.lines.add("mphealth i:" + i + " i:3 f:" + f(4.0F));
        }
        if (i == 175) {
            // whatever the zombies did, probe3 dies now (it respawns three ticks later)
            ServerPlayerEntity p3 = MpPlayers.player(c, 3);
            boolean took = p3.getHealth() > 0.0F && p3.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
            c.lines.add("mpkill i:" + i + " i:3 i:" + (took ? 1 : 0));
        }
        if (i == 200) wave(c, MpPlayers.player(c, 4), 3, 2, 1);
        if (i == 260) mp.quit(c, 4);
        if (i == 300) mp.login(c, 5, 4);
        if (i == 340) mp.quit(c, 3);
        if (i == 380) mp.login(c, 6, 3);
        if (i == 384) give(c, 6, 0, 267, 1);
        if (i == 420) wave(c, MpPlayers.player(c, 3), 3, 2, 1);
    }
}
