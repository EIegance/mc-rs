package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;
import net.minecraft.world.World;

/**
 * Variant "endtransfer" (D22x): entities touching an end portal block. The {@link ScenarioEndenter} journey to the End (the
 * player stays on the platform, invulnerable); from 10 ticks after the arrival, every 8 ticks, one entity is made on a patch of
 * end portal blocks in the overworld (5 x 5 blocks, 8 to 12 blocks away from where the journey began, no player near): an item,
 * a pig, an experience orb, a boat, a minecart, a firework rocket, a falling sand block, primed TNT and an arrow shot across
 * the patch. {@code EndPortalBlock.onEntityCollision} (no vehicle, no rider) calls {@code changeDimension(1)} in the middle of
 * the entity's move: the End's forced spawn point (100, 50, 0), the End's {@code PortalForcer} (the platform), a copy from the
 * NBT. Recorded as {@code oent} (see ScenarioNethertransfer3; kinds also 1 item (3 cobblestone), 20 primed TNT, 90 pig).
 */
final class ScenarioEndtransfer extends ScenarioEndenter {
    static final int[][] SCRIPT = {{1, 0, 0}, {90, 0, 0}, {2, 3, 0}, {41, 0, 0}, {42, 0, 0}, {22, 0, 0}, {21, 12, 0}, {20, 0, 0}, {10, 0, 1}, {2, 3, 2}, {22, 0, 2}, {1, 0, 2}};

    void script(Ctx c) throws Exception {
        super.script(c);
    }

    void make(Ctx c, int kind, int extra, int mode) {
        boolean flying = mode == 1;
        double x = px + 9.5, y = py + (flying ? 1.5 : mode == 2 ? -0.6 : 0.2), z = flying ? pz + 7.5 : pz + 9.5;
        double vx = 0.0, vy = 0.0, vz = flying ? 0.15 : 0.0;
        World w = c.world;
        Entity e;
        switch (kind) {
            case 1: e = new net.minecraft.entity.ItemEntity(w, x, y, z, new ItemStack(4, 3, 0)); break;
            case 2: e = new net.minecraft.entity.ExperienceOrbEntity(w, x, y, z, extra); break;
            case 10: e = new net.minecraft.entity.projectile.ArrowEntity(w, x, y, z); break;
            case 20: e = new net.minecraft.entity.PrimedTntEntity(w, x, y, z, null); break;
            case 21: e = new net.minecraft.entity.FallingBlockEntity(w, x, y, z, extra); break;
            case 22: e = new net.minecraft.entity.FireworksEntity(w, x, y, z, new ItemStack(401, 1, 0)); break;
            case 41: e = new net.minecraft.entity.vehicle.BoatEntity(w, x, y, z); break;
            case 42: e = new net.minecraft.entity.vehicle.RideableMinecartEntity(w, x, y, z); break;
            case 90:
                e = net.minecraft.entity.Entities.create(90, w);
                e.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
                break;
            default: throw new IllegalStateException();
        }
        // (the constructors of items, orbs and TNT throw them in a random direction: Math.random draws the port repeats in its add)
        if (kind != 1 && kind != 2 && kind != 20 && kind != 90) {
            e.velocityX = vx;
            e.velocityY = vy;
            e.velocityZ = vz;
        }
        w.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(vx) + " d:" + d(vy) + " d:" + d(vz) + " i:" + extra);
    }

    void endTick(Ctx c, int since) throws Exception {
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
        }
        if (since == 2) {
            // the patch of end portal blocks, a floor under it, air over it
            fill(c, px + 6, py - 4, pz + 6, px + 12, py - 2, pz + 12, 1);
            fill(c, px + 6, py, pz + 6, px + 12, py + 6, pz + 12, 0);
            fill(c, px + 6, py - 1, pz + 6, px + 12, py - 1, pz + 12, 1);
            fill(c, px + 7, py - 1, pz + 7, px + 11, py - 1, pz + 11, 119);
        }
        if (since >= 10 && (since - 10) % 8 == 0 && (since - 10) / 8 < SCRIPT.length) {
            int[] s = SCRIPT[(since - 10) / 8];
            make(c, s[0], s[1], s[2]);
        }
    }
}
