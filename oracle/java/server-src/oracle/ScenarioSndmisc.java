package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "sndmisc" (SNDAUDIT): the server-sent sounds no other oracle reached: a donkey, a mule, a zombie horse and a skeleton horse hurt and
 * killed (their own hurt, death and angry names), a ghast hurt and killed ("mob.ghast.scream"), a wet wolf that shakes ("mob.wolf.shake"), a tame
 * ocelot in love (its ambient sound is "mob.cat.purr"), a chicken whose egg is due ("mob.chicken.plop"). A walled pen round the player, who stands
 * still with a diamond sword (hit twice at 10 ticks' distance), a second player watching from 40. 300 ticks.
 *
 * Records: {@code mobat} / {@code horsemod} (the stage), {@code sndset i:tick i:networkId i:what i:value} (what 1: the wolf is wet, 2: the chicken's
 * egg cooldown, 3: the ocelot is tame and in love for value ticks, 4: the ghast has value health).
 */
final class ScenarioSndmisc extends Scenario {
    int px, py, pz;
    int[] horses = new int[4];
    int ghast = -1, wolf = -1, ocelot = -1, chicken = -1;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    void set(Ctx c, int nid, int what, int value) {
        c.lines.add("sndset i:" + c.i + " i:" + nid + " i:" + what + " i:" + value);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        D167.hashes(c, hashed);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 6, py, pz - 6, px + 6, py + 4, pz + 6, 0, 0);
            PotionUtil.fill(c, px - 6, py - 1, pz - 6, px + 6, py - 1, pz + 6, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz - 5, px + 5, py + 2, pz - 5, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz + 5, px + 5, py + 2, pz + 5, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz - 4, px - 5, py + 2, pz + 4, 1, 0);
            PotionUtil.fill(c, px + 5, py, pz - 4, px + 5, py + 2, pz + 4, 1, 0);
        }
        if (i == 3) D167.give(c, 0, 276, 1);
        if (i == 4) {
            double[][] at = {{2.5, 0.5}, {-1.5, 0.5}, {0.5, 2.5}, {0.5, -1.5}};
            int[] types = {1, 2, 3, 4};
            for (int k = 0; k < 4; k++) {
                horses[k] = D167.horse(c, px + at[k][0], py, pz + at[k][1], 90.0F * k, types[k], 0, false, 9.0, -1.0, -1.0).networkId;
            }
            ghast = D157.place(c, 56, px + 0.5, py + 2, pz + 2.5, 0.0F).networkId;
            wolf = D157.place(c, 95, px - 3.5, py, pz - 3.5, 0.0F).networkId;
            ocelot = D157.place(c, 98, px + 3.5, py, pz - 3.5, 0.0F).networkId;
            chicken = D157.place(c, 93, px - 3.5, py, pz + 3.5, 0.0F).networkId;
        }
        if (i == 5) {
            selectSlot(c, 0);
            ((net.minecraft.entity.living.LivingEntity) entity(c, ghast)).setHealth(14.0F);
            set(c, ghast, 4, 14);
            net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity w = (net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity) entity(c, wolf);
            java.lang.reflect.Field wf = Names.field(net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity.class, "wet");
            wf.setAccessible(true);
            wf.set(w, true);
            set(c, wolf, 1, 1);
            net.minecraft.entity.living.mob.passive.animal.ChickenEntity ch = (net.minecraft.entity.living.mob.passive.animal.ChickenEntity) entity(c, chicken);
            ch.layEggCooldown = 30;
            set(c, chicken, 2, 30);
            net.minecraft.entity.living.mob.passive.animal.tameable.OcelotEntity oc = (net.minecraft.entity.living.mob.passive.animal.tameable.OcelotEntity) entity(c, ocelot);
            oc.setTamed(true);
            oc.setOwnerName("probe");
            java.lang.reflect.Field lf = Names.field(net.minecraft.entity.living.mob.passive.animal.AnimalEntity.class, "inLoveTimer");
            lf.setAccessible(true);
            lf.set(oc, 600);
            set(c, ocelot, 3, 600);
        }
        // two hits (more than the 10 ticks of the invulnerability apart) on each horse and the ghast
        int[] targets = {horses[0], horses[1], horses[2], horses[3]};
        for (int k = 0; k < targets.length; k++) {
            if (i == 20 + 4 * k || i == 60 + 4 * k) {
                Entity e = entity(c, targets[k]);
                if (e != null && !e.removed) interact(c, targets[k], 1);
            }
        }
        // the ghast first and quickly: it would shoot at the player
        if (i == 6 || i == 17) {
            Entity e = entity(c, ghast);
            if (e != null && !e.removed) interact(c, ghast, 1);
        }
    }
}
