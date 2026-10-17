package oracle;

import net.minecraft.item.ItemStack;

/**
 * Variant "blastzoo" (B3, what a blast pushes and hurts): an obsidian floor, night, the players (Resistance IV, the first in iron armour
 * with Blast Protection I, III, II, II - the largest level counts) standing still. Round about them: zombies in iron armour with
 * Blast Protection IV, with Protection II and with nothing, a skeleton in a Blast Protection III helmet, a creeper, pigs, sheep, a cow,
 * a villager, an iron golem, three minecarts (rideable, chest, furnace), a boat, items. A primed TNT goes off east of them at 46, another
 * west at 86, a TNT minecart set alight north at 126 and a moving one at 166; the mobs live or die, the carts and the boat break, the items
 * burn. Compared tick by tick, with the vectors the pool hands out.
 */
final class ScenarioBlastzoo extends ScenarioTntcarts {
    long seed() {
        return 7301L;
    }

    int count() {
        return 0;
    }

    double[] p2spot() {
        return new double[]{-2.5, 0.0, -2.5};
    }

    /** A zombie or skeleton with worn pieces, recorded as {@code mobeq}. */
    void geared(Ctx c, int kind, double dx, double dz, int[][] pieces) {
        net.minecraft.entity.living.mob.MobEntity e = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        double x = px + 0.5 + dx, z = pz + 0.5 + dz;
        e.setPositionAndAngles(x, py, z, 0.0F, 0.0F);
        StringBuilder sb = new StringBuilder();
        for (int[] pc : pieces) {
            ItemStack s = new ItemStack(pc[1], 1, 0);
            if (pc[2] >= 0) s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[pc[2]], pc[3]);
            e.setEquipment(pc[0], s);
            sb.append(" i:").append(pc[0]).append(" i:").append(pc[1]).append(" i:0 i:").append(pc[2]).append(" i:").append(pc[3]);
        }
        c.world.addEntity(e);
        c.lines.add("mobeq i:" + c.i + " i:" + kind + " d:" + D172.d(x) + " d:" + D172.d(py + 0.0) + " d:" + D172.d(z) + " f:0 i:" + pieces.length + sb);
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 2017L);
            D197.pinEnchantRandom(c, 20171L);
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 2) {
            stage(c);
            fill(c, px - 14, py, pz - 14, px + 14, py + 10, pz + 14, 0);
            fill(c, px - 14, py - 1, pz - 14, px + 14, py - 1, pz + 14, 49);
        }
        if (i == 3) {
            resist(c, 0, c.p);
            armor(c, 3, 306, 3, 1);
            armor(c, 2, 307, 3, 3);
            armor(c, 1, 308, 0, 2);
            armor(c, 0, 309, 3, 2);
        }
        if (i >= 4 && i % 3 == 0) heal1(c);
        second(c);
        // the zoo, a kind at a time (a tick each: the entities' order is the records')
        if (i == 6) {
            mob(c, 90, px + 0.5 + 3.0, py, pz + 0.5 - 3.0, 90.0F);
            mob(c, 90, px + 0.5 - 4.0, py, pz + 0.5 + 2.0, 0.0F);
            mob(c, 91, px + 0.5 + 5.0, py, pz + 0.5 + 3.0, 180.0F);
            mob(c, 91, px + 0.5 - 6.0, py, pz + 0.5 - 4.0, 0.0F);
            mob(c, 92, px + 0.5 + 2.0, py, pz + 0.5 + 6.0, 90.0F);
            mob(c, 50, px + 0.5 + 8.0, py, pz + 0.5 - 2.0, 0.0F);
            mob(c, 120, px + 0.5 - 8.0, py, pz + 0.5 + 1.0, 270.0F);
            mob(c, 99, px + 0.5 + 1.0, py, pz + 0.5 - 8.0, 0.0F);
        }
        if (i == 7) {
            cart(c, 0, px + 0.5 - 3.0, py + 0.2, pz + 0.5 + 5.0);
            cart(c, 1, px + 0.5 + 4.0, py + 0.2, pz + 0.5 - 6.0);
            cart(c, 2, px + 0.5 - 7.0, py + 0.2, pz + 0.5 - 6.0);
        }
        if (i == 8) boat(c, px + 0.5 + 6.0, py + 0.1, pz + 0.5 + 6.0);
        if (i == 9) geared(c, 54, 5.0, 5.0, new int[][]{{4, 306, 3, 4}, {3, 307, 3, 4}, {2, 308, 3, 4}, {1, 309, 3, 4}});
        if (i == 10) geared(c, 54, -5.0, 5.0, new int[][]{{4, 306, 0, 2}, {3, 307, 0, 2}});
        if (i == 11) geared(c, 54, -2.0, -6.0, new int[0][]);
        if (i == 12) geared(c, 51, 6.0, -5.0, new int[][]{{4, 306, 3, 3}});
        if (i == 13) {
            double[][] items = {{4.0, 2.0}, {-2.0, 4.0}, {6.0, -1.0}, {-6.0, -2.0}, {0.0, 7.0}, {3.0, -4.0}};
            for (double[] it : items) bitem(c, px + 0.5 + it[0], py + 0.3, pz + 0.5 + it[1], 4, 3, 0);
        }
        // the blasts
        if (i == 45) {
            heal1(c);
            PlayerEntityHeal(c);
        }
        if (i == 46) tnt(c, px + 0.5 + 6.0, py, pz + 0.5, 3, false);
        if (i == 85) {
            heal1(c);
            PlayerEntityHeal(c);
        }
        if (i == 86) tnt(c, px + 0.5 - 6.0, py, pz + 0.5 - 1.0, 3, true);
        if (i == 124) {
            heal1(c);
            PlayerEntityHeal(c);
        }
        if (i == 126) {
            cart(c, 3, px + 0.5, py, pz + 0.5 - 6.0);
            cartPut(c, px, py, pz - 6, 51, 0, 2);
        }
        if (i == 164) {
            heal1(c);
            PlayerEntityHeal(c);
        }
        if (i == 166) {
            cart(c, 3, px + 0.5 - 9.0, py, pz + 0.5 + 4.0);
            velocity(c, lastCartId(c), 0.7, 0.0, -0.3);
        }
        if (i == 168) {
            net.minecraft.entity.Entity e = entity(c, lastCartId(c));
            if (e != null) cartPut(c, net.minecraft.util.math.MathHelper.floor(e.x), py, net.minecraft.util.math.MathHelper.floor(e.z), 51, 0, 2);
        }
    }

    /** The second player healed (when there). */
    void PlayerEntityHeal(Ctx c) {
        net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
        if (p2 != null) heal2(c, p2);
    }
}
