package oracle;

import net.minecraft.entity.living.mob.passive.VillagerEntity;
import net.minecraft.item.ItemStack;

/**
 * Variant "golemhit" (D157): a player hits a villager of a village that has an iron golem, by day. The three huts (the village centre is within the golem's 0.6-radius home of the player), six
 * villagers (the first stands a few blocks from the player), an iron golem placed at 3 among them; the player carries an
 * iron sword and a diamond sword with sharpness V ({@code aitem}) and Resistance V ({@code effect}: the golem's blows do no damage, but everything else happens:
 * hurt, knockback, sounds). At 60 (the villagers have no village yet) and 250 the player hits the first villager with the iron sword, at 260 he takes the diamond sword (sharpness V) and hits it at 264 ({@code VillagerEntity.setAttacker}: the
 * village lists the attacker and the player's reputation falls by 1, entity event 13; the last hit kills it: reputation
 * -2). The golem ({@code TrackIronGolemTargetGoal}: the nearest attacker of the village) turns on the player, hits him
 * (7 + nextInt(15), up by 0.4) every 20 ticks until it loses interest. 880 ticks.
 */
final class ScenarioGolemhit extends ScenarioVillage {
    int victim = -1;

    int huts() {
        return 3;
    }

    double[][] spots() {
        return new double[][]{{px + 1.5, pz + 0.5}, {px + 13.5, pz - 4.5}, {px + 16.5, pz + 5.5}, {px + 6.5, pz + 6.5}, {px + 10.5, pz + 7.5}, {px + 19.5, pz + 6.5}};
    }

    void extra(Ctx c) throws Exception {
        if (c.i == 2) {
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
            ItemStack sharp = new ItemStack(276, 1, 0);
            sharp.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[16], 5);
            c.p.inventory.items[1] = sharp;
            c.lines.add("aitem i:2 i:1 i:276 i:16 i:5");
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
        }
        if (c.i == 3) {
            victim = D157.first(c, VillagerEntity.class).networkId;
            D157.place(c, 99, px + 8.5, py, pz + 5.5, 270.0F);
        }
        if (c.i == 60 || c.i == 250 || c.i == 264) interact(c, victim, 1);
        if (c.i == 260) selectSlot(c, 1);
    }
}
