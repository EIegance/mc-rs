package oracle;

import net.minecraft.entity.living.mob.monster.boss.WitherEntity;

/**
 * Variant "cartwither" (parity read audit, suspect 5): {@code MinecartEntity.push} lets a living pusher board a moving empty rideable
 * cart ({@code entity.startRiding(this)}), but {@code WitherEntity.startRiding} only sets {@code this.vehicle = null}. A summoned
 * wither (immobile for 220 ticks) stands at px+4.5; at 5 an empty rideable minecart at px+6.0 is given velocity -0.3 towards it. A
 * cow (pushed the same way, it does board) stands at px+4.5, pz+4.5 with a second cart at px+6.0, pz+4.5 as the control. The
 * blocks of the box and every entity's state are compared every tick ({@link EdgeBase}). 40 ticks.
 */
final class ScenarioCartwither extends EdgeBase {
    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) stage(c);
        if (i == 4) {
            double x = px + 4.5, y = py, z = pz + 0.5;
            WitherEntity w = new WitherEntity(c.world);
            w.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
            w.onSummoned();
            c.world.addEntity(w);
            c.lines.add("wsummon i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)) + " i:1");
            double cx = px + 4.5, cy = py, cz = pz + 4.5;
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(92, c.world);
            m.setPositionAndAngles(cx, cy, cz, 0.0F, 0.0F);
            c.world.addEntity(m);
            c.lines.add("wmob i:" + c.i + " i:92 d:" + hex(cx) + " d:" + hex(cy) + " d:" + hex(cz) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)));
        }
        if (i == 5) {
            cart(c, 0, px + 6.0, py, pz + 0.5);
            velocity(c, lastCartId(c), -0.3, 0.0, 0.0);
            cart(c, 0, px + 6.0, py, pz + 4.5);
            velocity(c, lastCartId(c), -0.3, 0.0, 0.0);
        }
        runSched(c);
    }
}
