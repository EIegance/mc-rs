package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "boltmix" (D203): forced lightning bolts on the entities that have no struck-by-lightning code of their own, at difficulty
 * normal (2) in the night (15000), a flat stone stage 29 x 25 around the player (no weather: the bolts are made by the probe, {@code
 * wbolt}). {@code Item.random} is pinned (the arrow's sound). Each target is struck once, apart from the others:
 * <ul>
 * <li>20 / 24: a boat on the floor (5 fire damage: its damage becomes 50, it breaks and drops a boat); 26 / 30: a minecart; 41 / 45: a chest
 * minecart (broken: the cart and a chest drop);</li>
 * <li>60 / 61: an arrow flying, the bolt at where it is; 70 / 90: an arrow shot into the floor (stuck), the bolt on it; 100 / 102: a
 * snowball in flight, the bolt where it is;</li>
 * <li>110 / 125: an item (a stack of sticks) on the floor; 130 / 135: a zombie with fire resistance (the fire damage is refused,
 * so are the burning down damage ticks); 150 / 151: a bat with fire resistance;</li>
 * <li>170: a bolt in a pool of lava (the bolt burns for 15 seconds, which shows in nothing);</li>
 * <li>10 / 12 / 14 / 18: the player puts a painting on the east wall and an item frame on the west wall and a stick in the frame; 180:
 * a bolt on the painting (it breaks and drops its item), 195: on the frame (the frame and the stick drop); the player is hurt too;</li>
 * <li>200 / 205: a primed TNT, the bolt on it (it burns not: the fuse goes on and it blows up).</li>
 * </ul>
 * A second player joins at 40. The records are {@code hdiff}, {@code wfill}, {@code wtime}, {@code wbolt i:tick d:x d:y d:z},
 * {@code bmboat i:tick d:x d:y d:z}, {@code bmcart i:tick i:variant d:x d:y d:z}, {@code bmarrow} / {@code bmthrow i:tick d:x d:y d:z
 * d:dx d:dy d:dz f:force f:scale}, {@code bmmob i:tick i:kind d:x d:y d:z f:yaw i:effect i:duration i:amplifier}, {@code citem},
 * {@code ctnt}, {@code give} and {@code health}. 260 ticks.
 */
final class ScenarioBoltmix extends Scenario {
    int px, py, pz;
    Entity arrowFlying, arrowStuck, snowball, zombie, bat, itemEntity, tnt;
    int frameId = -1;

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:0 i:2");
    }

    void bolt(Ctx c, double x, double y, double z) {
        c.world.addGlobalEntity(new net.minecraft.entity.global.LightningBoltEntity(c.world, x, y, z));
        c.lines.add("wbolt i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z));
    }

    void boltOn(Ctx c, Entity e) {
        bolt(c, e.x, e.y, e.z);
    }

    void useOn(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack s = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, s == null ? -1 : s.id, s == null ? 0 : s.size, s == null ? 0 : s.getMetadata(), 0.5F, 1.0F, 0.5F));
    }

    /** The (first) item frame in the world. */
    net.minecraft.entity.decoration.ItemFrameEntity frame(Ctx c) {
        for (Object o : c.world.entities) {
            if (o instanceof net.minecraft.entity.decoration.ItemFrameEntity && !((Entity) o).removed) return (net.minecraft.entity.decoration.ItemFrameEntity) o;
        }
        throw new IllegalStateException("no item frame");
    }

    /** A mob with a status effect (effect -1: none), added. */
    net.minecraft.entity.living.mob.MobEntity mob(Ctx c, int kind, double x, double y, double z, int effect) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        if (effect >= 0) m.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(effect, 10000, 0));
        c.world.addEntity(m);
        c.lines.add("bmmob i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(0.0F) + " i:" + effect + " i:10000 i:0");
        return m;
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
            PotionUtil.pinItemRandom(c, 203);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 12, py, pz - 12, px + 16, py + 8, pz + 12, 0);
            fill(c, px - 12, py - 1, pz - 12, px + 16, py - 1, pz + 12, 1);
            // the walls of the painting (east) and of the frame (west), the lava pit (a basin of stone, lava inside)
            fill(c, px + 3, py, pz - 1, px + 3, py + 2, pz + 1, 1);
            fill(c, px - 3, py, pz - 1, px - 3, py + 2, pz + 1, 1);
            fill(c, px - 9, py - 3, pz + 5, px - 5, py - 1, pz + 9, 1);
            fill(c, px - 8, py - 2, pz + 6, px - 6, py - 1, pz + 8, 11);
        }
        if (i == 3) {
            PotionUtil.give(c, 0, 321, 1, 0);
            PotionUtil.give(c, 1, 389, 1, 0);
            PotionUtil.give(c, 2, 280, 1, 0);
        }
        // the painting on the east wall, the frame on the west wall, a stick in the frame
        if (i == 10) {
            selectSlot(c, 0);
        }
        if (i == 12) useOn(c, px + 3, py + 1, pz, 4);
        if (i == 14) selectSlot(c, 1);
        if (i == 16) useOn(c, px - 3, py + 1, pz, 5);
        if (i == 18) selectSlot(c, 2);
        if (i == 20) {
            frameId = frame(c).networkId;
            interact(c, frameId, 0);
        }
        if (i == 20) {
            net.minecraft.entity.vehicle.BoatEntity b = new net.minecraft.entity.vehicle.BoatEntity(c.world, px + 8.5, py, pz - 8.5);
            c.world.addEntity(b);
            c.lines.add("bmboat i:20 d:" + d(px + 8.5) + " d:" + d(py) + " d:" + d(pz - 8.5));
        }
        if (i == 24) {
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.vehicle.BoatEntity) bolt(c, ((Entity) o).x, ((Entity) o).y, ((Entity) o).z);
            }
        }
        if (i == 26) {
            net.minecraft.entity.vehicle.RideableMinecartEntity m = new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, px + 8.5, py, pz + 0.5);
            c.world.addEntity(m);
            c.lines.add("bmcart i:26 i:0 d:" + d(px + 8.5) + " d:" + d(py) + " d:" + d(pz + 0.5));
        }
        if (i == 30) {
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.vehicle.MinecartEntity) bolt(c, ((Entity) o).x, ((Entity) o).y, ((Entity) o).z);
            }
        }
        if (i == 41) {
            net.minecraft.entity.vehicle.ChestMinecartEntity m = new net.minecraft.entity.vehicle.ChestMinecartEntity(c.world, px + 8.5, py, pz + 8.5);
            c.world.addEntity(m);
            c.lines.add("bmcart i:41 i:1 d:" + d(px + 8.5) + " d:" + d(py) + " d:" + d(pz + 8.5));
        }
        if (i == 45) {
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.vehicle.ChestMinecartEntity) bolt(c, ((Entity) o).x, ((Entity) o).y, ((Entity) o).z);
            }
        }
        if (i == 60) {
            net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, px - 8.5, py + 2.0, pz - 8.5);
            a.dispense(0.4, 0.1, 0.0, 1.5F, 1.0F);
            c.world.addEntity(a);
            arrowFlying = a;
            c.lines.add("bmarrow i:60 d:" + d(px - 8.5) + " d:" + d(py + 2.0) + " d:" + d(pz - 8.5) + " d:" + d(0.4) + " d:" + d(0.1) + " d:" + d(0.0) + " f:" + f(1.5F) + " f:" + f(1.0F));
        }
        if (i == 61) boltOn(c, arrowFlying);
        if (i == 70) {
            net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, px - 8.5, py + 2.0, pz + 0.5);
            a.dispense(0.0, -0.5, 0.0, 1.5F, 1.0F);
            c.world.addEntity(a);
            arrowStuck = a;
            c.lines.add("bmarrow i:70 d:" + d(px - 8.5) + " d:" + d(py + 2.0) + " d:" + d(pz + 0.5) + " d:" + d(0.0) + " d:" + d(-0.5) + " d:" + d(0.0) + " f:" + f(1.5F) + " f:" + f(1.0F));
        }
        if (i == 90) boltOn(c, arrowStuck);
        if (i == 100) {
            net.minecraft.entity.projectile.SnowballEntity s = new net.minecraft.entity.projectile.SnowballEntity(c.world, px - 8.5, py + 1.0, pz + 10.5);
            s.dispense(0.2, 0.3, 0.0, 0.5F, 1.0F);
            c.world.addEntity(s);
            snowball = s;
            c.lines.add("bmthrow i:100 d:" + d(px - 8.5) + " d:" + d(py + 1.0) + " d:" + d(pz + 10.5) + " d:" + d(0.2) + " d:" + d(0.3) + " d:" + d(0.0) + " f:" + f(0.5F) + " f:" + f(1.0F));
        }
        if (i == 102) boltOn(c, snowball);
        if (i == 110) {
            itemEntity = new net.minecraft.entity.ItemEntity(c.world, px + 0.5, py + 1.0, pz - 10.5, new ItemStack(280, 5, 0));
            c.world.addEntity(itemEntity);
            c.lines.add("citem i:110 d:" + d(px + 0.5) + " d:" + d(py + 1.0) + " d:" + d(pz - 10.5) + " i:280 i:5 i:0");
        }
        if (i == 125) boltOn(c, itemEntity);
        if (i == 130) zombie = mob(c, 54, px + 10.5, py, pz - 10.5, 12);
        if (i == 135) boltOn(c, zombie);
        if (i == 150) bat = mob(c, 65, px - 4.5, py + 3.0, pz - 10.5, 12);
        if (i == 151) boltOn(c, bat);
        if (i == 170) bolt(c, px - 7 + 0.5, py - 1, pz + 7 + 0.5);
        if (i == 180) bolt(c, px + 2.5, py + 1, pz + 0.5);
        if (i == 195) bolt(c, px - 1.5, py + 1, pz + 0.5);
        if (i == 200) {
            D197.tnt(c, px + 14.5, py + 2.0, pz - 4.5, 40);
        }
        if (i == 205) {
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.PrimedTntEntity) bolt(c, ((Entity) o).x, ((Entity) o).y, ((Entity) o).z);
            }
        }
        if (i % 20 == 5 && i > 20) PotionUtil.setHealth(c, 20.0F);
    }

    @Override
    boolean pnbt() {
        return true;
    }
}
