package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * S5 (G13): Bane of Arthropods (and Smite on an arthropod). Normal difficulty, a sealed stone room (interior 13 x 4 x 13), the player with
 * Resistance V. Every 50 ticks a mob (spider, cave spider, silverfish, zombie) is placed beside him (the last cycle's entities removed
 * first: {@code mkill}) and hit at +3, +15 and +27 while it lives with a wooden sword (slot 0) enchanted with Bane of Arthropods level 0
 * to 5 (+2.5 per level on an arthropod, nothing on the others): the damage shows in its health, the death in the drops.
 * Records: {@code give i:tick i:slot i:id i:count i:damage i:n (i:ench i:level){n}} and D172's.
 */
final class ScenarioBane extends Scenario {
    /** {kind, enchantment, level}. */
    static final int[][] CYCLES = {
        {52, 18, 0}, {52, 18, 1}, {52, 18, 2}, {52, 18, 3}, {52, 18, 4}, {52, 18, 5},
        {59, 18, 0}, {59, 18, 2}, {59, 18, 5}, {60, 18, 0}, {60, 18, 5}, {54, 18, 5}, {52, 17, 5},
    };
    static final int PERIOD = 50;
    int px, py, pz;
    int mob = -1;

    static int ticks() {
        return 10 + CYCLES.length * PERIOD + 10;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            PotionUtil.pinItemRandom(c, 643L);
            D197.pinEnchantRandom(c, 6431L);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 7, py - 1, pz - 7, px + 7, py + 4, pz + 7, 1, 0);
            D172.fill(c, px - 6, py, pz - 6, px + 6, py + 3, pz + 6, 0, 0);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
        }
        int k = (i - 10) / PERIOD;
        int d = (i - 10) % PERIOD;
        if (i >= 10 && k < CYCLES.length) {
            int[] cy = CYCLES[k];
            if (d == 0) {
                for (Object o : new java.util.ArrayList<Object>(c.world.entities)) {
                    Entity e = (Entity) o;
                    if (e.removed || e instanceof net.minecraft.entity.living.player.PlayerEntity) continue;
                    e.remove();
                    c.lines.add("mkill i:" + i + " i:" + e.networkId);
                }
                ItemStack sword = new ItemStack(268, 1, 0);
                if (cy[2] > 0) sword.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[cy[1]], cy[2]);
                c.p.inventory.items[0] = sword;
                c.lines.add("give i:" + i + " i:0 i:268 i:1 i:0 i:" + (cy[2] > 0 ? 1 : 0) + (cy[2] > 0 ? " i:" + cy[1] + " i:" + cy[2] : ""));
                MobEntity m = D172.make(c, cy[0], px + 1.5, py, pz - 1.5, 0.0F, 2, true);
                mob = m.networkId;
            }
            if ((d == 3 || d == 15 || d == 27)) {
                Entity m = entity(c, mob);
                if (m != null && !m.removed && ((LivingEntity) m).getHealth() > 0.0F) interact(c, mob, 1);
            }
        }
    }
}
