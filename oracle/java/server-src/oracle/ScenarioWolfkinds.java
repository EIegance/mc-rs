package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "wolfkinds" (Q1): the owner hits one mob of each kind in turn and the tamed wolf bites it (and the mob fights back).
 * Normal difficulty, a sealed stone room (interior 13 x 4 x 13, dark) round the player (iron sword, Resistance V). At 3 the
 * wolf is tamed ({@code wtame}); every 50 ticks from 10 a mob of the next kind is placed in the arena (zombie pigman, spider,
 * slime, enderman, silverfish, blaze, witch, iron golem, snow golem, villager, ocelot, mooshroom, creeper: not attacked by the wolf), hit by the owner once, 4 ticks later (the wolf does the rest). A wolf that died is replaced by another tamed one
 * at the start of the next slot; the last mob is removed ({@code mkill}) 2 ticks before the next one arrives.
 */
final class ScenarioWolfkinds extends Scenario {
    static final int[] KINDS = {57, 52, 55, 58, 60, 61, 66, 99, 97, 120, 98, 96, 50};
    int px, py, pz;
    int wolf = -1;
    int mob = -1;

    int make(Ctx c, int kind, double x, double z, int mode) {
        return D172.make(c, kind, x, py, z, 0.0F, mode, true).networkId;
    }

    void tameWolf(Ctx c) {
        wolf = make(c, 95, px + 1.5, pz + 1.5, 2);
        net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity w = (net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity) entity(c, wolf);
        w.setTamed(true);
        w.setOwnerName(c.p.getCommandSourceName());
        w.setHealth(20.0F);
        c.lines.add("wtame i:" + c.i + " i:" + wolf);
    }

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
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
        }
        if (i == 3) tameWolf(c);
        if (i >= 50 && (i - 8) % 50 == 0 && mob >= 0) {
            // the mob of the last slot leaves the world (the wolf would still be fighting it)
            Entity old = entity(c, mob);
            if (old != null && !old.removed) {
                old.remove();
                c.lines.add("mkill i:" + i + " i:" + mob);
            }
        }
        if (i >= 10 && (i - 10) % 50 == 0 && (i - 10) / 50 < KINDS.length) {
            Entity w = entity(c, wolf);
            if (w == null || w.removed || ((LivingEntity) w).getHealth() <= 0.0F) tameWolf(c);
            mob = make(c, KINDS[(i - 10) / 50], px + 2.5, pz - 1.5, 2);
        }
        if (i >= 14 && (i - 14) % 50 == 0 && (i - 14) / 50 < KINDS.length) {
            Entity m = entity(c, mob);
            if (m != null && !m.removed && ((LivingEntity) m).getHealth() > 0.0F) interact(c, mob, 1);
        }
    }
}
