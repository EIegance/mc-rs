package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "fireaspect" (Q1): the player's iron sword has Fire Aspect II. Normal difficulty, a sealed stone room (interior
 * 13 x 4 x 13, dark). Every 40 ticks from 10 a mob of the next kind is placed in the arena (cow, zombie, blaze: immune to
 * fire, zombie pigman: immune, skeleton, sheep, mooshroom, villager, magma cube: not burning for `isOnFire`); the player hits it at +4 (it burns for 8 seconds when
 * the blow lands), at +8 (inside the invulnerability window: the blow does not land, a mob that is not burning - a fire-immune
 * one - is put out again), and at +30. The mob of the last slot is removed ({@code mkill}) 2 ticks before the next arrives.
 */
final class ScenarioFireaspect extends Scenario {
    static final int[] KINDS = {92, 54, 61, 57, 51, 91, 96, 120, 62};
    int px, py, pz;
    int mob = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 7, py - 1, pz - 7, px + 7, py + 4, pz + 7, 1, 0);
            D172.fill(c, px - 6, py, pz - 6, px + 6, py + 3, pz + 6, 0, 0);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
            ItemStack sword = new ItemStack(267, 1, 0);
            sword.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[20], 2);
            c.p.inventory.items[0] = sword;
            c.lines.add("aitem i:2 i:0 i:267 i:20 i:2");
        }
        if (i >= 48 && (i - 8) % 40 == 0 && mob >= 0) {
            Entity old = entity(c, mob);
            if (old != null && !old.removed) {
                old.remove();
                c.lines.add("mkill i:" + i + " i:" + mob);
            }
        }
        if (i >= 10 && (i - 10) % 40 == 0 && (i - 10) / 40 < KINDS.length) {
            mob = D172.make(c, KINDS[(i - 10) / 40], px + 1.5, py, pz - 1.5, 0.0F, 2, true).networkId;
        }
        int k = i - 10;
        if (k >= 0 && k / 40 < KINDS.length && (k % 40 == 4 || k % 40 == 8 || k % 40 == 30)) {
            Entity m = entity(c, mob);
            if (m != null && !m.removed && ((net.minecraft.entity.living.LivingEntity) m).getHealth() > 0.0F) interact(c, mob, 1);
        }
    }
}
