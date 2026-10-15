package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.world.World;

/**
 * Variant "nethertransfer3" (D22x): every other kind of entity through a nether portal. As {@link ScenarioNethertransfer}
 * (the player stands in the Nether, away from the portal, the overworld has no player but its portal is lit) with, 40 ticks
 * after the arrival and every 12 ticks, one entity made in or flying into the overworld portal: a snowball, an ender pearl,
 * a splash potion, an experience bottle and an egg thrown at it (the throwable's ray hits the portal block: {@code
 * onPortalCollision}, no impact), an arrow shot through it, and an experience orb, a boat, a minecart, a firework rocket
 * and a falling sand block made in it. Those with a base tick change dimension in the tick after they touched the portal;
 * falling sand and TNT have no base tick and stay. Recorded as {@code oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra}
 * (kinds: 2 orb, 7 egg, 10 arrow, 11 snowball, 14 ender pearl, 16 potion (extra: its damage value), 17 experience bottle,
 * 21 falling block (extra: the block), 22 firework rocket, 41 boat, 42 minecart; extra otherwise the orb's value).
 */
final class ScenarioNethertransfer3 extends ScenarioNether {
    static final int[][] SCRIPT = {
        // kind, extra, flying (1: starts 0.4 blocks north of the portal plane and flies in, +z)
        {11, 0, 1}, {14, 0, 1}, {16, 16385, 1}, {17, 0, 1}, {7, 0, 1}, {10, 0, 1}, {2, 3, 0}, {41, 0, 0}, {42, 0, 0}, {22, 0, 0}, {21, 12, 0},
    };

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void make(Ctx c, int kind, int extra, boolean flying) {
        double x = cx + 0.5, y = py + (flying ? 1.5 : 0.1), z = flying ? cz - 0.4 : cz + 0.5;
        double vx = 0.0, vy = 0.0, vz = flying ? (kind == 10 ? 0.15 : 0.25) : 0.0;
        World w = c.world;
        Entity e;
        switch (kind) {
            case 2: e = new net.minecraft.entity.ExperienceOrbEntity(w, x, y, z, extra); break;
            case 7: e = new net.minecraft.entity.projectile.EggEntity(w); break;
            case 10: e = new net.minecraft.entity.projectile.ArrowEntity(w, x, y, z); break;
            case 11: e = new net.minecraft.entity.projectile.SnowballEntity(w, x, y, z); break;
            case 14: e = new net.minecraft.entity.projectile.EnderPearlEntity(w); break;
            case 16: e = new net.minecraft.entity.projectile.PotionEntity(w, x, y, z, new ItemStack(373, 1, extra)); break;
            case 17: e = new net.minecraft.entity.projectile.ExperienceBottleEntity(w, x, y, z); break;
            case 21: e = new net.minecraft.entity.FallingBlockEntity(w, x, y, z, extra); break;
            case 22: e = new net.minecraft.entity.FireworksEntity(w, x, y, z, new ItemStack(401, 1, 0)); break;
            case 41: e = new net.minecraft.entity.vehicle.BoatEntity(w, x, y, z); break;
            case 42: e = new net.minecraft.entity.vehicle.RideableMinecartEntity(w, x, y, z); break;
            default: throw new IllegalStateException();
        }
        if (kind == 7 || kind == 14) e.setPosition(x, y, z);
        // (an orb's constructor throws it in a random direction: Math.random draws the port repeats in its add)
        if (kind != 2) {
            e.velocityX = vx;
            e.velocityY = vy;
            e.velocityZ = vz;
        }
        w.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(vx) + " d:" + hex(vy) + " d:" + hex(vz) + " i:" + extra);
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 30) {
            // a floor under the player (else he is kicked for floating after 80 ticks)
            int bx = net.minecraft.util.math.MathHelper.floor(c.p.x), by = net.minecraft.util.math.MathHelper.floor(c.p.y), bz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            nfill(c, bx - 2, by - 1, bz - 2, bx + 2, by - 1, bz + 2, 87);
        }
        if (since == 31 || since == 33) {
            // an end portal block outside the overworld removes itself in its onAdded (flags 3, then flags 2)
            int bx = net.minecraft.util.math.MathHelper.floor(c.p.x), by = net.minecraft.util.math.MathHelper.floor(c.p.y), bz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            nsetb(c, bx + 1, by - 1, bz, 119, 0, since == 31 ? 3 : 2);
            c.lines.add("nblock i:" + c.i + " i:" + (bx + 1) + " i:" + (by - 1) + " i:" + bz + " i:" + c.server.worlds[1].getBlock(bx + 1, by - 1, bz));
        }
        if (since >= 40 && (since - 40) % 12 == 0 && (since - 40) / 12 < SCRIPT.length) {
            int[] s = SCRIPT[(since - 40) / 12];
            make(c, s[0], s[1], s[2] == 1);
        }
    }
}
