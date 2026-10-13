package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "endcrystal" (D163): ender crystals, in the overworld (the End is not needed for them). Four crystals on obsidian
 * pillars capped with bedrock, made as {@code EndPillarFeature} makes them ({@code setPositionAndAngles(x + 0.5, y + height,
 * z + 0.5, yaw, 0)}; recorded as {@code ocrystal i:tick d:x d:y d:z f:yaw}): A and B ten blocks east of the player and four
 * apart, C eight blocks west, D twelve blocks south. Every crystal sets fire in its block each tick it is not there. The
 * client throws a snowball at A (tick 30): the crystal takes the hit and explodes (power 6, destructive), and B, within 12 blocks,
 * takes the blast and explodes inside it. The client walks west, is made invulnerable ({@code invul i:tick}, so that the
 * blast does not kill it) and punches C (tick 100). D is damaged by the probe ({@code cdmg i:tick i:networkId}, tick 130).
 */
final class ScenarioEndcrystal extends ScenarioEnd {
    int px, py, pz;
    int a = -1, b = -1, cc = -1, dd = -1;
    boolean invul = false;

    int crystal(Ctx c, double x, double y, double z, float yaw) {
        Entity e = net.minecraft.entity.Entities.create(200, c.world);
        e.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.world.addEntity(e);
        c.lines.add("ocrystal i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw));
        return e.networkId;
    }

    void pillar(Ctx c, int x, int z) {
        for (int y = py - 1; y <= py + 1; y++) setb(c, x, y, z, 49, 0, 2);
        setb(c, x, py + 2, z, 7, 0, 2);
    }

    void script(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) {
            standStill(c);
            return;
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 16, py - 4, pz - 3, px + 16, py - 1, pz + 16, 1);
            fill(c, px - 16, py, pz - 3, px + 16, py + 8, pz + 16, 0);
            pillar(c, px + 10, pz);
            pillar(c, px + 10, pz + 4);
            setb(c, px - 8, py, pz, 7, 0, 2);
            pillar(c, px, pz + 12);
            a = crystal(c, px + 10.5F, py + 2, pz + 0.5F, 20.0F);
            b = crystal(c, px + 10.5F, py + 2, pz + 4.5F, 110.0F);
            cc = crystal(c, px - 8 + 0.5F, py, pz + 0.5F, 200.0F);
            dd = crystal(c, px + 0.5F, py + 2, pz + 12.5F, 290.0F);
            held(c, 0, 332, 16, 0);
        }
        if (i == 29) {
            Entity ea = entity(c, a);
            double dx = ea.x - c.p.x, dy = (ea.y + 0.9) - (c.p.y + 1.62), dz = ea.z - c.p.z;
            lookYaw = (float) (-Math.atan2(dx, dz) * 180.0 / Math.PI);
            lookPitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
        }
        if (i == 30 || i == 36) click(c, -1, 255, -1, 255, new ItemStack(332, 16 - (i == 36 ? 1 : 0), 0));
        double dx = 0;
        if (i >= 60 && i < 84) {
            lookYaw = 90.0F;
            lookPitch = 0.0F;
            dx = -0.25;
        }
        if (i == 99) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + i);
            Entity ec = entity(c, cc);
            if (ec != null) lookAt(c, ec);
        }
        if (i == 100 || i == 103) {
            Entity ec = entity(c, cc);
            if (ec != null) lookAt(c, ec);
            interact(c, cc, 1);
        }
        if (i == 130) {
            Entity ed = entity(c, dd);
            if (ed != null) {
                boolean took = ed.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 1.0F);
                c.lines.add("cdmg i:" + i + " i:" + dd + " z:" + (took ? 1 : 0));
            }
        }
        step(c, dx, 0, true);
    }
}
