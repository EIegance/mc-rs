package oracle;

import java.util.Random;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;

/**
 * Variant "mpsoak2" (B2, many players, in the Nether): "portal2p" on hard difficulty with players who go through p1's portal one
 * after the other while mobs hunt the ones at home. {@code probe7} walks into the portal at 112 and {@code probe8} at 127; they
 * arrive in the Nether about 80 ticks later, where p1 is already. {@code probe8} is killed 50 ticks after its arrival and
 * respawns in the overworld; {@code probe7}'s connection is lost in the Nether 30 ticks after its arrival and it joins again 30
 * ticks later (the player file says Nether: it logs in there), where it is killed after another 30 ticks (it respawns in the
 * overworld). At home {@code probe3} (joined at 60) and {@code probe4} (90) fight a wave of 100 and 200, probe4 rides a boat
 * (150) and leaves while riding (260), and joins again (300). Records as in {@link ScenarioMpsoak}.
 */
final class ScenarioMpsoak2 extends ScenarioPortal2p {
    final MpPlayers mp = new MpPlayers();
    final Random rnd = new Random(9191);
    int boat = -1;
    int arrival7 = -1, arrival8 = -1, arrival9 = -1;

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

    /** probe n walks three blocks towards the portal in 12 steps from tick {@code from}. */
    void walk(Ctx c, int n, int from) throws Exception {
        if (c.i >= from && c.i < from + 12 && mp.active[n]) {
            ServerPlayerEntity p = mp.of(c, n);
            mp.send(c, n, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z + 0.25, p.yaw, p.pitch, true));
        }
    }

    void kill(Ctx c, int n) {
        ServerPlayerEntity p = mp.of(c, n);
        boolean took = p != null && p.getHealth() > 0.0F && p.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
        c.lines.add("mpkill i:" + c.i + " i:" + n + " i:" + (took ? 1 : 0));
    }

    void place(Ctx c, int n) {
        ServerPlayerEntity p = mp.of(c, n);
        p.setPositionAndAngles(px + 0.5, py, pz + 0.5, 0.0F, 0.0F);
        c.lines.add("mpat i:" + c.i + " i:" + n + " d:" + d(p.x) + " d:" + d(p.y) + " d:" + d(p.z) + " f:" + f(p.yaw) + " f:" + f(p.pitch));
    }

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

    void before(Ctx c) throws Exception {
        // (see ScenarioMpsoak: ScenarioPortal.before leaves the probe's IO gate open for the tick)
        String gate = System.getProperty("oracle.iogate");
        super.before(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
        int i = c.i;
        if (i == 1) {
            c.world.difficulty = 3;
            c.lines.add("mpdiff i:1 i:3");
        }
        if (i == 50) {
            c.world.getData().setTimeOfDay(14000L);
            c.lines.add("mptime i:50 l:14000");
        }
        for (int n = 3; n < MpPlayers.MAX; n++) {
            if (mp.tick(c, n) && n == 3 && i >= 108 && i % 7 == 0 && i < 340) strike(c, n, mp.of(c, n));
        }
        if (i == 60) mp.login(c, 3, 3);
        if (i == 64) {
            mp.of(c, 3).inventory.items[0] = new ItemStack(267, 1, 0);
            c.lines.add("mpgive i:64 i:3 i:0 i:267 i:1 i:0");
        }
        if (i == 90) mp.login(c, 4, 4);
        if (i == 100) wave(c, MpPlayers.player(c, 3), 4, 2, 2);
        // the travellers
        if (i == 108) mp.login(c, 7, 7);
        if (i == 123) mp.login(c, 8, 8);
        if (i == 110) place(c, 7);
        if (i == 125) place(c, 8);
        walk(c, 7, 112);
        walk(c, 8, 127);
        ServerPlayerEntity p7 = mp.active[7] ? mp.of(c, 7) : null;
        if (p7 != null && p7.dimension == -1 && arrival7 < 0) arrival7 = i;
        ServerPlayerEntity p8 = mp.active[8] ? mp.of(c, 8) : null;
        if (p8 != null && p8.dimension == -1 && arrival8 < 0) arrival8 = i;
        if (arrival8 >= 0 && i == arrival8 + 50) kill(c, 8);
        if (arrival7 >= 0 && i == arrival7 + 30) mp.quit(c, 7);
        if (arrival7 >= 0 && i == arrival7 + 60) mp.login(c, 9, 7);
        ServerPlayerEntity p9 = mp.active[9] ? mp.of(c, 9) : null;
        if (p9 != null && arrival9 < 0) arrival9 = i;
        if (arrival9 >= 0 && i == arrival9 + 30) kill(c, 9);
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
        if (i == 200) wave(c, MpPlayers.player(c, 4), 3, 2, 1);
        if (i == 260) mp.quit(c, 4);
        if (i == 300) mp.login(c, 5, 4);
        if (i == 340) mp.quit(c, 3);
    }
}
