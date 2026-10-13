package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "witch" (D172): witches. Night, normal difficulty, a stone platform (cleared above) round the player, who holds an
 * iron sword and has Resistance III. Two witches ({@code D172.make} mode 1: added, then initialized): one far away (14
 * blocks) that sees the player (within 16), walks into the range of 10 and throws splash potions at him (harming, or
 * slowness at 8 blocks or more, poison for a healthy target, weakness within 3 blocks), set on fire at 5 ({@code mfire
 * i:tick i:networkId i:seconds}: it drinks fire resistance on a roll); one next to the player, whom the player hits every 11
 * ticks from 60 (a hurt witch drinks healing on a roll, with the drinking speed penalty and the status event 15 rolls).
 * 420 ticks.
 */
final class ScenarioWitch extends Scenario {
    int px, py, pz;
    int far = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        // the end: every mob saved, read back and saved again (the round trip the port's NBT is checked against)
        if (c.i == 420) D157.dumpNbt(c, 879, net.minecraft.entity.living.mob.monster.WitchEntity.class);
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
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 2));
            c.lines.add("effect i:2 i:11 i:100000 i:2");
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
        }
        if (c.i == 3) {
            far = D172.make(c, 66, px + 0.5, py, pz + 14.5, 0.0F, 1, true).networkId;
            D172.make(c, 66, px + 1.5, py, pz + 1.5, 0.0F, 1, true);
        }
        if (c.i == 5) {
            Entity e = entity(c, far);
            e.setOnFireFor(8);
            c.lines.add("mfire i:5 i:" + far + " i:8");
        }
        if (c.i >= 60 && c.i % 11 == 5) {
            D172.hitNearest(this, c, net.minecraft.entity.living.mob.monster.WitchEntity.class, 5.0);
        }
    }
}
