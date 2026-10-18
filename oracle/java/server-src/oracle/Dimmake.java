package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.world.World;

/**
 * The entities the dimension soaks (B4, {@link ScenarioDims#ent}) make, by kind; the Rust side is {@code tests/common/mod.rs
 * add_probe_entity}. Kinds: 1 item (3 cobblestone), 2 orb (value {@code extra}), 7 egg, 10 arrow, 11 snowball, 14 ender pearl,
 * 16 splash potion (damage {@code extra}), 17 experience bottle, 20 primed TNT, 21 falling block ({@code extra}), 22 firework rocket,
 * 41 boat, 42 minecart, 320 saddled pig, 43 chest cart ({@code extra} 1: stacks), 44 furnace, 45 TNT, 46 hopper cart, any mob id ({@code extra} 1:
 * {@code setHealth(0)}). Not added to the world here.
 */
final class Dimmake {
    private Dimmake() {}

    static Entity make(World w, int kind, double x, double y, double z, double vx, double vy, double vz, int extra) {
        Entity e;
        switch (kind) {
            case 1: e = new net.minecraft.entity.ItemEntity(w, x, y, z, new ItemStack(4, 3, 0)); break;
            case 2: e = new net.minecraft.entity.ExperienceOrbEntity(w, x, y, z, extra); break;
            case 7: e = new net.minecraft.entity.projectile.EggEntity(w); break;
            case 10: e = new net.minecraft.entity.projectile.ArrowEntity(w, x, y, z); break;
            case 11: e = new net.minecraft.entity.projectile.SnowballEntity(w, x, y, z); break;
            case 14: e = new net.minecraft.entity.projectile.EnderPearlEntity(w); break;
            case 16: e = new net.minecraft.entity.projectile.PotionEntity(w, x, y, z, new ItemStack(373, 1, extra)); break;
            case 17: e = new net.minecraft.entity.projectile.ExperienceBottleEntity(w, x, y, z); break;
            case 20: e = new net.minecraft.entity.PrimedTntEntity(w, x, y, z, null); break;
            case 21: e = new net.minecraft.entity.FallingBlockEntity(w, x, y, z, extra); break;
            case 22: e = new net.minecraft.entity.FireworksEntity(w, x, y, z, new ItemStack(401, 1, 0)); break;
            case 41: e = new net.minecraft.entity.vehicle.BoatEntity(w, x, y, z); break;
            case 42: e = new net.minecraft.entity.vehicle.RideableMinecartEntity(w, x, y, z); break;
            case 43: {
                net.minecraft.entity.vehicle.ChestMinecartEntity cart = new net.minecraft.entity.vehicle.ChestMinecartEntity(w, x, y, z);
                if (extra == 1) {
                    cart.setItem(0, new ItemStack(4, 5, 0));
                    cart.setItem(13, new ItemStack(264, 2, 0));
                }
                e = cart;
                break;
            }
            case 44: e = new net.minecraft.entity.vehicle.FurnaceMinecartEntity(w, x, y, z); break;
            case 45: e = new net.minecraft.entity.vehicle.TntMinecartEntity(w, x, y, z); break;
            case 46: e = new net.minecraft.entity.vehicle.HopperMinecartEntity(w, x, y, z); break;
            case 320: {
                // a saddled pig
                net.minecraft.entity.living.mob.passive.animal.PigEntity pig = (net.minecraft.entity.living.mob.passive.animal.PigEntity) net.minecraft.entity.Entities.create(90, w);
                pig.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
                pig.setSaddled(true);
                e = pig;
                break;
            }
            default:
                e = net.minecraft.entity.Entities.create(kind, w);
                e.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
                if (extra == 1) ((net.minecraft.entity.living.LivingEntity) e).setHealth(0.0F);
                break;
        }
        if (kind == 7 || kind == 14) e.setPosition(x, y, z);
        // (the constructors of items, orbs and TNT throw them in a random direction: Math.random draws the port repeats in its add)
        boolean thrown = kind == 1 || kind == 2 || kind == 20 || (kind >= 43 && kind <= 46) || kind >= 50;
        if (!thrown) {
            e.velocityX = vx;
            e.velocityY = vy;
            e.velocityZ = vz;
        }
        return e;
    }
}
