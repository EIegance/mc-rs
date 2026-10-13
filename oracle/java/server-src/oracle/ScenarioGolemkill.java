package oracle;

import net.minecraft.entity.living.mob.passive.VillagerEntity;
import net.minecraft.item.ItemStack;

/**
 * Variant "golemkill" (D157): a player ruins his reputation in a village and kills its iron golem. The three huts of "golemhit"
 * (the village centre within the golem's home of the player), six villagers (the first two children a few blocks from
 * the player), an iron golem placed at 3 ({@code mobat}); the player carries Resistance V ({@code effect}) and a diamond sword
 * with sharpness V ({@code aitem}). Bare-handed he hits the first child at 250, 262, 274, 286 and 298 (a child costs
 * 3 reputation per hit: the player is down to -15, a bad reputation: the golem's {@code TrackIronGolemTargetGoal} finds
 * him through {@code Village.getNearestPlayer} too); once the village has forgotten its attackers (300 ticks after the last hit) the golem finds him by his reputation alone; from 640 on he hits the golem every 12 ticks with the sword (slot 1,
 * {@code selectSlot} at 636) until it dies: its drops (roses, iron ingots) and, as it was not player-made, -5 reputation.
 * 880 ticks.
 */
final class ScenarioGolemkill extends ScenarioVillage {
    int child = -1;
    int golem = -1;

    int huts() {
        return 3;
    }

    double[][] spots() {
        return new double[][]{{px + 1.5, pz + 0.5}, {px + 1.5, pz - 1.5}, {px + 20.5, pz + 5.5}, {px + 6.5, pz + 6.5}, {px + 10.5, pz + 7.5}, {px + 19.5, pz + 6.5}};
    }

    void extra(Ctx c) throws Exception {
        if (c.i == 2) {
            ItemStack sharp = new ItemStack(276, 1, 0);
            sharp.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[16], 5);
            c.p.inventory.items[1] = sharp;
            c.lines.add("aitem i:2 i:1 i:276 i:16 i:5");
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
        }
        if (c.i == 3) {
            int k = 0;
            for (net.minecraft.entity.Entity e : D157.all(c, VillagerEntity.class)) {
                if (k == 0) child = e.networkId;
                if (k < 2) {
                    ((VillagerEntity) e).setBreedingAge(-24000);
                    c.lines.add("vilbaby i:3 i:" + k);
                }
                k++;
            }
            golem = D157.place(c, 99, px + 8.5, py, pz + 5.5, 270.0F).networkId;
        }
        if (c.i == 250 || c.i == 262 || c.i == 274 || c.i == 286 || c.i == 298) interact(c, child, 1);
        if (c.i == 620) {
            // the golem forgets its target (the village forgot its attackers at about 600): only the reputation is left
            ((net.minecraft.entity.living.mob.MobEntity) entity(c, golem)).setAttackTarget(null);
            c.lines.add("gtarget i:620 i:" + golem);
            // and its next roll of 1 in 20 (TrackIronGolemTargetGoal: the player of bad reputation) is a hit
            PinRandom.entity(c, entity(c, golem), 20, 0);
        }
        if (c.i == 628) PinRandom.entity(c, entity(c, golem), 0, 0);
        if (c.i == 636) selectSlot(c, 1);
        if (c.i >= 640 && (c.i - 640) % 12 == 0 && c.i < 820) interact(c, golem, 1);
    }
}
