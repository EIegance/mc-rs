package oracle;

import net.minecraft.enchantment.Enchantment;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "anvilhelm" (B4c): {@link ScenarioAnvilmobs} with helmets. An anvil that falls on a living entity wearing a helmet
 * ({@code LivingEntity.takeDamage}: {@code getEquipment(4).takeDamageAndBreak((int)(amount * 4.0F + random.nextFloat() * amount * 2.0F), this)},
 * then the blow is {@code amount * 0.75F}) wears the helmet before the invulnerability timer is looked at, so a second anvil whose damage
 * is ignored still wears it. Each mob stands in its own one-block shaft with a different helmet (new, worn out so it breaks, with
 * Unbreaking, a pumpkin that cannot be worn out); the player wears a damaged leather helmet with Unbreaking and has an anvil over its
 * head. Anvils at tick 10 (seven blocks up), 24 (five blocks up) on every shaft and over the player at 70 and 86 (after its spawn protection).
 * Records: {@code mhelm i:tick i:networkId i:id i:damage i:enchId i:enchLvl}, {@code phelm} (the same for the player's helmet).
 */
final class ScenarioAnvilhelm extends Scenario {
    // kind, helmet id, damage, enchantment id (-1: none), level
    static final int[][] MOBS = {
        {54, 298, 0, -1, 0}, {51, 306, 0, -1, 0}, {90, 310, 0, 34, 3}, {120, 314, 70, -1, 0}, {57, 306, 160, -1, 0},
        {65, 306, 0, -1, 0}, {92, 86, 0, -1, 0}, {95, 298, 54, -1, 0}, {91, 302, 0, 34, 1}, {50, 298, 20, 34, 2},
    };
    int px, py, pz;
    int[] nid = new int[MOBS.length];

    int sx(int k) {
        return px - 26 + 4 * k;
    }

    int sz(int k) {
        return pz + 4;
    }

    ItemStack helmet(int[] m) {
        ItemStack s = new ItemStack(m[1], 1, m[2]);
        if (m[3] >= 0) s.addEnchantment(Enchantment.BY_ID[m[3]], m[4]);
        return s;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 30, py, pz, px + 30, py + 12, pz + 16, 0, 0);
            PotionUtil.fill(c, px - 30, py - 1, pz, px + 30, py - 1, pz + 16, 1, 0);
            for (int k = 0; k < MOBS.length; k++) {
                int x = sx(k), z = sz(k);
                PotionUtil.fill(c, x - 1, py, z - 1, x + 1, py + 9, z + 1, 1, 0);
                PotionUtil.fill(c, x, py, z, x, py + 9, z, 0, 0);
            }
        }
        if (c.i == 6) {
            for (int k = 0; k < MOBS.length; k++) {
                nid[k] = D157.place(c, MOBS[k][0], sx(k) + 0.5, py, sz(k) + 0.5, 15.0F * k).networkId;
            }
        }
        if (c.i == 7) {
            for (int k = 0; k < MOBS.length; k++) {
                net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) entity(c, nid[k]);
                m.setEquipment(4, helmet(MOBS[k]));
                c.lines.add("mhelm i:" + c.i + " i:" + nid[k] + " i:" + MOBS[k][1] + " i:" + MOBS[k][2] + " i:" + MOBS[k][3] + " i:" + MOBS[k][4]);
            }
            ItemStack s = new ItemStack(298, 1, 30);
            s.addEnchantment(Enchantment.BY_ID[34], 1);
            c.p.inventory.armor[3] = s;
            c.lines.add("phelm i:" + c.i + " i:298 i:30 i:34 i:1");
        }
        if (c.i == 10) {
            for (int k = 0; k < MOBS.length; k++) PotionUtil.fill(c, sx(k), py + 7, sz(k), sx(k), py + 7, sz(k), 145, 0);
        }
        // (the player is protected for the first 60 ticks after the login)
        if (c.i == 70) PotionUtil.fill(c, px, py + 7, pz, px, py + 7, pz, 145, 0);
        if (c.i == 24) {
            for (int k = 0; k < MOBS.length; k++) PotionUtil.fill(c, sx(k), py + 5, sz(k), sx(k), py + 5, sz(k), 145, 0);
        }
        if (c.i == 86) PotionUtil.fill(c, px, py + 5, pz, px, py + 5, pz, 145, 0);
    }
}
