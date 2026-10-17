package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.monster.WitchEntity;
import net.minecraft.entity.projectile.PotionEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "projgone" (Q24b): a witch's splash potion whose thrower is gone when it lands (the witch is killed while the potion is
 * in the air: {@code PotionEntity.onCollision} still uses the thrower object, at the place it was removed from). Night, normal
 * difficulty, a stone platform round the player, who holds an iron sword and has Resistance III, Slowness and Poison (so the witch
 * throws a harming potion at him), his health reset to 20 every 10 ticks. Witch A 14.5 blocks south (3), witch B 9.5 blocks south and
 * 3.5 west (150): each is removed ({@code mkill}) the tick after it threw a potion. 330 ticks.
 */
final class ScenarioProjgone extends Scenario {
    int px, py, pz;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(16000L);
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 12, py, pz - 12, px + 12, py + 4, pz + 18, 0, 0);
            D172.fill(c, px - 12, py - 1, pz - 12, px + 12, py - 1, pz + 18, 1, 0);
            int[][] fx = {{11, 100000, 2}, {2, 100000, 0}, {19, 100000, 0}};
            for (int[] e : fx) {
                c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(e[0], e[1], e[2]));
                c.lines.add("effect i:2 i:" + e[0] + " i:" + e[1] + " i:" + e[2]);
            }
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
        }
        if (c.i == 3) D172.make(c, 66, px + 0.5, py, pz + 14.5, 0.0F, 1, true);
        if (c.i == 150) D172.make(c, 66, px - 3.5, py, pz + 9.5, 0.0F, 1, true);
        if (c.i >= 10 && c.i % 10 == 0) PotionUtil.setHealth(c, 20.0F);
        for (Entity e : D157.all(c, PotionEntity.class)) {
            net.minecraft.entity.living.LivingEntity who = ((PotionEntity) e).getThrower();
            if (who instanceof WitchEntity && !who.removed) {
                who.remove();
                c.lines.add("mkill i:" + c.i + " i:" + who.networkId);
            }
        }
    }
}
