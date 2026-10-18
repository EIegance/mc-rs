package oracle;

import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "diffmatrix" (S2): the same script of 400 ticks at four difficulties in turn (easy, normal, peaceful, hard; the world's
 * {@code difficulty} is set between ticks as {@code wdiff}), in a stone arena. Each round:
 * <ol>
 * <li>0: the difficulty, health 20 and food 20; a fire is lit at the foot of a planks wall ({@code FireBlock}: the chance to catch
 *     and to spread has {@code difficulty * 7} in it); a zombie and a villager in a sealed pen (the zombie's attacks on the villager, its
 *     conversion when it dies: never on easy, half of the time on normal, always on hard).</li>
 * <li>2: a zombie, a cave spider, a creeper and a skeleton around the player (the blows' damage scaling: none on peaceful, half and one
 *     on easy, full on normal, a half more on hard; the cave spider's poison: 7 seconds on normal, 15 on hard, none on easy; the
 *     creeper's blast; the skeleton's arrows: spread {@code 14 - 4 * difficulty} and the damage's bonus); on peaceful every monster is
 *     removed in its first tick.</li>
 * <li>100: the mobs go, health 10.5 (3 on normal, 1.5 on hard) and food 0: the starvation every 80 ticks (it stops at 10 on easy, at 1 on
 *     normal, kills on hard); 280: health 6 and food 20 (the natural regeneration every 80 ticks; on peaceful every 20 ticks and food
 *     comes back; in the second round with {@code naturalRegeneration} off).</li>
 * </ol>
 * The last round ends with the player starved to death on hard.
 */
final class ScenarioDiffmatrix extends WitherBase {
    static final int B = 50;
    static final int L = 400;
    static final int[] LEVELS = {1, 2, 0, 3};

    final java.util.List<MobEntity> alive = new java.util.ArrayList<MobEntity>();

    boolean secondPlayer() {
        return false;
    }

    boolean pnbt() {
        return true;
    }

    MobEntity add(Ctx c, int kind, double x, double y, double z, float yaw) {
        MobEntity m = mob(c, kind, x, y, z, yaw);
        alive.add(m);
        return m;
    }

    /** Every mob of the world goes (recorded as bkill). */
    void killAll(Ctx c) {
        for (Object o : new java.util.ArrayList<Object>(c.world.entities)) {
            if (o instanceof MobEntity && !((MobEntity) o).removed) kill(c, (MobEntity) o);
        }
        alive.clear();
    }

    void kill(Ctx c, MobEntity m) {
        if (m.removed || entity(c, m.networkId) == null) return;
        m.removed = true;
        c.lines.add("bkill i:" + c.i + " i:" + m.networkId);
    }

    void health(Ctx c, float hp) {
        c.p.setHealth(hp);
        c.lines.add("bhealth i:" + c.i + " f:" + D172.f(hp));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 2101);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            arena(c);
            // the pen of the zombie and the villager: interior x - 6 .. x - 4, z + 6 .. z + 8, walls two high
            fill(c, px - 7, py, pz + 5, px - 3, py + 2, pz + 9, 1);
            fill(c, px - 6, py, pz + 6, px - 4, py + 2, pz + 8, 0);
        }
        int s = (i - B) / L;
        int t = (i - B) % L;
        if (i < B || s >= LEVELS.length) return;
        if (t == 0) {
            killAll(c);
            difficulty(c, LEVELS[s]);
            health(c, 20.0F);
            setFood(c, 20);
        }
        if (t == 3) {
            // the fire: a planks wall x + 3 .. x + 5 at z - 2, a fire on the floor in front of it
            for (int x = px + 2; x <= px + 6; x++) {
                for (int y = py; y <= py + 3; y++) {
                    putLate(c, x, y, pz - 2, 0, 0);
                    putLate(c, x, y, pz - 1, 0, 0);
                }
            }
            for (int x = px + 3; x <= px + 5; x++) {
                for (int y = py; y <= py + 2; y++) putLate(c, x, y, pz - 2, 5, 0);
            }
            putLate(c, px + 4, py, pz - 1, 51, 0);
            add(c, 54, px - 5 + 0.5, py, pz + 7 + 0.5, 0.0F);
            add(c, 120, px - 5 + 0.5, py, pz + 6 + 0.5, 0.0F);
        }
        if (t == 5) {
            add(c, 54, px + 0.5, py, pz + 2.5, 180.0F);
            add(c, 59, px - 2.5, py, pz + 0.5, 270.0F);
            add(c, 50, px + 3.5, py, pz + 1.5, 90.0F);
        }
        if (t == 6) {
            // (with a bow in hand: a skeleton that was not initialized fights with its arms, and the arrows are the point)
            alive.add(D197.mob(c, 51, px + 0.5, py, pz + 7.5, 180.0F, D197.piece(0, 261, 0)));
        }
        if (t == 60 || t == 85) health(c, 20.0F);
        if (t == 100) {
            // the monsters go; the pen stays (a villager that became a zombie, or died)
            java.util.Iterator<MobEntity> it = alive.iterator();
            int k = 0;
            while (it.hasNext()) {
                MobEntity m = it.next();
                if (k++ >= 2) {
                    kill(c, m);
                    it.remove();
                }
            }
            // (easy: 10.5 stops at 9.5; normal: 3 stops at 1; hard: 1.5 dies)
            health(c, LEVELS[s] == 3 ? 1.5F : LEVELS[s] == 2 ? 3.0F : 10.5F);
            setFood(c, 0);
        }
        if (t == 280 && s < LEVELS.length - 1) {
            health(c, 6.0F);
            setFood(c, 20);
            if (s == 1) console(c, i, "gamerule naturalRegeneration false");
        }
        if (t == 399 && s == 1) console(c, i, "gamerule naturalRegeneration true");
    }
}
