package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variants "deaths1", "deaths2" and "deaths3" (S2): fourteen deaths in a row at difficulty easy, normal and hard, each followed by
 * the respawn. Every round (70 ticks) the client is teleported to the middle of the arena (it answers the teleport), health 20 and
 * food 20, then health 3 (the fall and the blast: 20) and the cause: {@code /kill}; a fall of 50 blocks (the distance, hurt by the next on-ground packet); a wall (suffocation); a
 * primed TNT at the feet; a creeper; a zombie; a skeleton; a cactus; a fire; lava; the wither effect (V); an instant damage potion effect
 * (harming IV: magic); a lightning bolt; a falling anvil. The death messages (chat, the combat tracker's: {@code death.attack.*},
 * {@code death.fell.*}), the statistics and the hurt packets of each, and the respawn packet; the dead client sends position packets.
 */
abstract class ScenarioDeaths extends ScenarioDead {
    static final int T0 = 60;
    static final int ROUND = 70;
    static final int ROUNDS = 14;

    void food(Ctx c, int level) throws Exception {
        java.lang.reflect.Field fl = Names.field(net.minecraft.entity.living.player.HungerManager.class, "foodLevel");
        fl.setAccessible(true);
        java.lang.reflect.Field hm = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
        hm.setAccessible(true);
        fl.setInt(hm.get(me(c)), level);
        c.lines.add("food i:" + c.i + " i:" + level);
    }

    void health(Ctx c, float hp) {
        me(c).setHealth(hp);
        c.lines.add("bhealth i:" + c.i + " f:" + D172.f(hp));
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            stage(c);
            give(c, 0, 267, 1, 0);
        }
        console(c, 3, "op probe");
        chat(c, 5, "/difficulty " + difficulty());
        if (i < T0 || i >= T0 + ROUND * ROUNDS) return;
        int k = (i - T0) / ROUND;
        int t = (i - T0) % ROUND;
        if (t == 0) {
            // (the blast of an earlier round may have dug the floor: the client would fall, this one does not move by itself)
            for (int x = px - 3; x <= px + 3; x++) {
                for (int z = pz - 3; z <= pz + 3; z++) D197.putLate(c, x, py - 1, z, 1, 0);
            }
            tp(c, px + 0.5, py, pz + 0.5);
            health(c, 20.0F);
            food(c, 20);
        }
        if (t == 3) health(c, k == 1 || k == 3 ? 20.0F : k == 2 || k == 7 || k == 8 ? 1.0F : 3.0F);
        if (t == 5) cause(c, k);
        if (t == 60) respawnPacket(c, 1);
        if (t == 63) {
            net.minecraft.server.entity.living.player.ServerPlayerEntity m = me(c);
            confirm = new double[]{m.x, m.y, m.z, m.yaw, m.pitch};
            confirmAt = i + 1;
        }
    }

    void cause(Ctx c, int k) throws Exception {
        switch (k) {
            case 0: chat(c, c.i, "/kill"); break;
            case 1:
                // (this client does not move by itself: the fall is the fall distance it brings down, hurt by the next on-ground packet)
                me(c).fallDistance = 50.0F;
                c.lines.add("fall i:" + c.i + " f:" + D172.f(50.0F));
                break;
            case 2: tp(c, px + 7.9, py + 1, pz + 0.5); break;
            case 3: D197.tnt(c, px + 0.5, py, pz + 0.5, 2); break;
            case 4: mob(c, 50, px + 1.5, py, pz + 0.5, 90.0F); break;
            case 5: mob(c, 54, px + 1.5, py, pz + 0.5, 90.0F); break;
            case 6: mob(c, 51, px + 0.5, py, pz + 5.5, 180.0F); break;
            case 7: tp(c, px - 1.5, py, pz + 8.5); break;
            case 8: tp(c, px + 4.5, py, pz + 8.5); break;
            case 9: tp(c, px - 3.5, py + 0.1, pz + 8.5); break;
            case 10: console(c, c.i, "effect probe 20 30 4"); break;
            case 11: console(c, c.i, "effect probe 7 1 3"); break;
            case 12: bolt(c, px + 0.5, py, pz + 0.5); break;
            case 13:
                D197.putLate(c, px, py + 4, pz, 145, 0);
                break;
            default: break;
        }
    }
}

final class ScenarioDeaths1 extends ScenarioDeaths {
    int difficulty() {
        return 1;
    }
}

final class ScenarioDeaths2 extends ScenarioDeaths {
    int difficulty() {
        return 2;
    }
}

final class ScenarioDeaths3 extends ScenarioDeaths {
    int difficulty() {
        return 3;
    }
}
