package oracle;

import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "npdmg2" (NP3, the damage matrix, mobs against mobs): sixteen sealed pens (5 x 5 x 3 of air in stone, a stone roof; 6
 * high for the wither) on a stone stage north of the players, in three rows, each with two mobs made at tick 10 by their entity ids
 * (not initialized) that meet through their own AI, in the night (15000) at difficulty normal, mobGriefing off, a second player 10
 * blocks south of the first.
 * <ul>
 * <li>an iron golem (its {@code ActiveTargetGoal} on monsters) and a skeleton, a creeper (the golem's blows make it the creeper's
 * revenge target: it swells and blows up beside the golem), a spider and a cave spider (the old AI: the golem becomes their walk
 * target and they bite it; the cave spider poisons), a witch (its revenge target: potions thrown at a golem), a zombie pigman, a
 * silverfish and a blaze (small fireballs at the golem), a slime, a magma cube, an enderman (teleports out of the pen when hit), a
 * skeleton with a bow (arrows at the golem) and a wither (skulls: 8 damage and the wither effect on the golem);</li>
 * <li>a snow golem (snowballs: 0 damage, 3 to a blaze) and a blaze, a zombie, a skeleton.</li>
 * </ul>
 * Records: the stage's and {@code npmob i:tick i:kind d:x d:y d:z f:yaw i:bow} (a mob made by its entity id and added). 300 ticks.
 */
final class ScenarioNpdmg2 extends WitherBase {
    /** {first kind, second kind, special: 1 a bow skeleton, 2 a wither (a tall pen)}. */
    static final int[][] PENS = {{99, 51, 0}, {99, 50, 0}, {99, 52, 0}, {99, 59, 0}, {99, 66, 0}, {99, 57, 0}, {99, 60, 0}, {99, 61, 0},
        {97, 61, 0}, {97, 54, 0}, {97, 51, 0}, {99, 55, 0}, {99, 62, 0}, {99, 58, 0}, {99, 51, 1}, {99, 64, 2}};

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String hexf(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    int bx(int k) {
        return px - 20 + 8 * (k % 6);
    }

    int bz(int k) {
        return pz - 12 - 10 * (k / 6);
    }

    /** A mob made by its entity id (a bow in its hand when {@code bow}) and added, in the record order the test replays. */
    void npmob(Ctx c, int kind, double x, double y, double z, float yaw, boolean bow) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, yaw, 0.0F);
        if (bow) m.setEquipment(0, new net.minecraft.item.ItemStack(261, 1, 0));
        c.world.addEntity(m);
        c.lines.add("npmob i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + hexf(yaw) + " i:" + (bow ? 1 : 0));
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 1) {
            difficulty(c, 2);
            c.world.getGameRules().set("mobGriefing", "false");
            c.lines.add("rule i:1 i:0");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 42) {
            net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
            p2.setPositionAndAngles(c.p.x, c.p.y, c.p.z + 10.0, 0.0F, 0.0F);
            c.lines.add("p2at i:42 d:" + hex(p2.x) + " d:" + hex(p2.y) + " d:" + hex(p2.z) + " f:" + hexf(p2.yaw) + " f:" + hexf(p2.pitch));
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 26, py, pz - 40, px + 26, py + 10, pz + 14, 0);
            fill(c, px - 26, py - 1, pz - 40, px + 26, py - 1, pz + 14, 1);
            put(c, px, py - 1, pz, 7, 0);
            for (int k = 0; k < PENS.length; k++) {
                int h = PENS[k][2] == 2 ? 6 : 3;
                fill(c, bx(k) - 3, py, bz(k) - 3, bx(k) + 3, py + h, bz(k) + 3, 1);
                fill(c, bx(k) - 2, py, bz(k) - 2, bx(k) + 2, py + h - 1, bz(k) + 2, 0);
            }
        }
        if (i == 10) {
            for (int k = 0; k < PENS.length; k++) {
                double ax = bx(k) + 0.5 - 1.5, bxx = bx(k) + 0.5 + 1.5, z = bz(k) + 0.5;
                npmob(c, PENS[k][0], ax, py, z, 270.0F, false);
                npmob(c, PENS[k][1], bxx, py, z, 90.0F, PENS[k][2] == 1);
            }
        }
    }
}
