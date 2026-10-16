package oracle;

import net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity;

/**
 * Variant "dragonwater" (D-pending, slice 1.3b): the ender dragon's parts in water. The {@link ScenarioEndenter} journey to the End;
 * the player is made invulnerable ({@code invul}). At the third tick after the arrival a pool of still water (block 9) is made in the
 * End beside the platform ({@code xsetb}, 16 x 19 x 16: x 112..127, y 40..58, z -8..7), and from the fifth tick the dragon is put into it
 * ({@code dmove}) every 18 ticks at another place and height. Its parts are plain entities the dragon ticks: {@code Entity.baseTick} ->
 * {@code checkWaterCollisions} pushes a part in water by the flow, and a part that enters it after its first tick splashes (a sound whose
 * volume comes from the part's velocity, its own Random's floats), which puts a burning part out. The head and the body also destroy
 * the water in their boxes ({@code destroyBlocksInAABB}), which makes it flow back. At the eighth tick a block of water is made at the
 * End's origin and at the tenth a second dragon appears: its parts tick at the origin first, in water, and do not splash on that first
 * tick. 200 ticks.
 */
final class ScenarioDragonwater extends ScenarioEndenter {
    EnderDragonEntity dragon(Ctx c) {
        for (Object o : c.server.worlds[2].entities) {
            if (o instanceof EnderDragonEntity) return (EnderDragonEntity) o;
        }
        return null;
    }

    void dmove(Ctx c, EnderDragonEntity d, double x, double y, double z, float yaw) {
        d.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.lines.add("dmove i:" + c.i + " i:" + d.networkId + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " f:" + f(0.0F));
    }

    void endTick(Ctx c, int since) throws Exception {
        EnderDragonEntity d = dragon(c);
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
        }
        if (since == 3) {
            for (int x = 112; x <= 127; x++) for (int y = 40; y <= 58; y++) for (int z = -8; z <= 7; z++) xsetb(c, x, y, z, 9, 0, 2);
        }
        // a second dragon, made at tick 10: its parts stand at the origin (they are placed after they tick) in a block of water made at tick
        // 8, so its first part tick is in water - no splash on a part's first tick ({@code firstTick})
        if (since == 8) {
            for (int x = -5; x <= 5; x++) for (int y = 0; y <= 9; y++) for (int z = -5; z <= 5; z++) xsetb(c, x, y, z, 9, 0, 2);
        }
        if (since == 10) xmob(c, 63, 0.0, 100.0, 0.0, 0.0F, false);
        if (d == null || d.removed) return;
        if (since >= 5 && (since - 5) % 18 == 0) {
            int k = (since - 5) / 18;
            dmove(c, d, 117.5 + (k * 3) % 8, 46.5 + (k * 5) % 9, -3.5 + (k * 2) % 7, 20.0F + 70.0F * k);
        }
    }
}
