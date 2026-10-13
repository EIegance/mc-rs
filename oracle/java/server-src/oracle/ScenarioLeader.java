package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "leader" (D172): leader zombies and zombie reinforcements on hard difficulty. Night, a
 * stone platform (cleared above) round the player, who holds an iron sword and has Resistance V (no damage, the rest
 * happens). At 3 a plain zombie ({@code D172.make} mode 0: constructed, initialized, added) and a leader zombie
 * (zombies are constructed and initialized until one has the "Leader zombie bonus" max health modifier: every attempt is
 * recorded as {@code minit}, with the UUIDs of the max health modifiers the original drew) stand five and a half blocks
 * south of the player and walk to him. From 50 the player hits the nearest zombie within reach every 9 ticks: a hit
 * zombie with a target calls reinforcements on a roll of its spawnReinforcements attribute (leader bonus +0.5..0.75): new
 * zombies appear 7..40 blocks away, walk up to the player and are hit in turn. 420 ticks.
 */
final class ScenarioLeader extends Scenario {
    int px, py, pz;

    void before(Ctx c) throws Exception {
        standStill(c);
        // the end: every mob saved, read back and saved again (the round trip the port's NBT is checked against)
        if (c.i == 420) D157.dumpNbt(c, 879, net.minecraft.entity.living.mob.monster.ZombieEntity.class);
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(16000L);
            c.world.difficulty = 3;
            c.lines.add("hdiff i:1 i:3");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 26, py, pz - 26, px + 26, py + 3, pz + 26, 0, 0);
            D172.fill(c, px - 26, py - 1, pz - 26, px + 26, py - 1, pz + 26, 1, 0);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
        }
        if (c.i == 3) {
            D172.make(c, 54, px - 1.5, py, pz + 5.5, 0.0F, 0, true);
            D172.leaderZombie(c, px + 1.5, py, pz + 5.5, 0.0F);
        }
        if (c.i >= 50 && c.i % 9 == 5) {
            Entity best = null;
            double bd = 2.8 * 2.8;
            for (Entity e : D157.all(c, net.minecraft.entity.living.mob.monster.ZombieEntity.class)) {
                if (e.removed || ((net.minecraft.entity.living.LivingEntity) e).getHealth() <= 0.0F) continue;
                double dx = e.x - c.p.x, dy = e.y - c.p.y, dz = e.z - c.p.z;
                double dd = dx * dx + dy * dy + dz * dz;
                if (dd < bd) {
                    bd = dd;
                    best = e;
                }
            }
            if (best != null) interact(c, best.networkId, 1);
        }
    }
}
