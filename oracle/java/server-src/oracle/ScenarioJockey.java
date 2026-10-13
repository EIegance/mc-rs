package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "jockey" (D172): a spider jockey. Night, normal difficulty, a stone platform (cleared above) round the player, who
 * holds an iron sword and has Resistance V. At 3 a spider is made, added and initialized ({@code D172.make} mode 1) with the
 * 1 in 100 roll of {@code SpiderEntity.initialize} pinned ({@code PinRandom}: the skeleton that rides it is made, initialized
 * and added), another spider without the pin (a lone spider) stands a little further out. The jockey walks to the player,
 * its skeleton shoots; from 60 the player hits the nearest spider or skeleton within reach every 11 ticks: the spider dies,
 * its rider falls and fights on. 400 ticks.
 */
final class ScenarioJockey extends Scenario {
    int px, py, pz;

    void before(Ctx c) throws Exception {
        standStill(c);
        // the end: every mob saved, read back and saved again (the round trip the port's NBT is checked against)
        if (c.i == 400) D157.dumpNbt(c, 879, net.minecraft.entity.living.mob.monster.SpiderEntity.class, net.minecraft.entity.living.mob.monster.SkeletonEntity.class);
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(16000L);
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 8, py, pz - 12, px + 8, py + 3, pz + 12, 0, 0);
            D172.fill(c, px - 8, py - 1, pz - 12, px + 8, py - 1, pz + 12, 1, 0);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
        }
        if (c.i == 3) {
            PinRandom.world(c, 100, 0);
            D172.make(c, 52, px + 0.5, py, pz + 7.5, 0.0F, 1, true);
            PinRandom.world(c, 0, 0);
            D172.make(c, 52, px - 3.5, py, pz + 9.5, 0.0F, 1, true);
        }
        if (c.i >= 60 && c.i % 11 == 5) {
            D172.hitNearest(this, c, net.minecraft.entity.living.mob.MobEntity.class, 2.8);
        }
    }
}
