package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "witchgone": a witch whose attack target left the world. Night, normal difficulty, an open stone platform far
 * from the player (more than the witch's follow range of 16, so no player goal ever takes over). A witch at 30 blocks and
 * a cow 14 blocks beyond it: at 4 the probe sets the cow as the witch's attack target ({@code atarget i:tick i:witch
 * i:target}), at 30 the cow is removed ({@code mkill}: {@code remove}, dropped by the world's next pass), the witch
 * (ProjectileAttackGoal keeps its own reference) walks on into the range of 10 and throws at the cow that is gone (the
 * port panicked: "a witch attacking None"). 200 ticks.
 */
final class ScenarioWitchgone extends Scenario {
    int px, py, pz;
    int witch = -1, cow = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(16000L);
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 12, py, pz + 20, px + 12, py + 4, pz + 60, 0, 0);
            D172.fill(c, px - 12, py - 1, pz + 20, px + 12, py - 1, pz + 60, 1, 0);
        }
        if (c.i == 3) {
            witch = D172.make(c, 66, px + 0.5, py, pz + 30.5, 0.0F, 1, true).networkId;
            cow = D172.make(c, 92, px + 0.5, py, pz + 44.5, 0.0F, 2, true).networkId;
        }
        if (c.i == 4) {
            ((MobEntity) entity(c, witch)).setAttackTarget((net.minecraft.entity.living.LivingEntity) entity(c, cow));
            c.lines.add("atarget i:4 i:" + witch + " i:" + cow);
        }
        if (c.i == 30) {
            Entity e = entity(c, cow);
            e.remove();
            c.lines.add("mkill i:30 i:" + cow);
        }
    }
}
