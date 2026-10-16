package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.entity.projectile.FireballEntity;
import net.minecraft.entity.projectile.ProjectileEntity;
import net.minecraft.entity.projectile.SmallFireballEntity;
import net.minecraft.entity.projectile.WitherSkullEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "crystalhits" (P17): every kind of projectile against an ender crystal ({@code EnderCrystalEntity.hasCollision()} is
 * true, so each one finds it as its target; {@code takeDamage} of any source makes it explode, power 6). The overworld, a stage
 * of obsidian (the blasts leave it standing; the crystals float four blocks above it: a fireball's explosion is flaming, and the fire it lights on the solid blocks it reaches is drawn from the explosion's own unseeded Random, which a golden cannot repeat); the player is made invulnerable ({@code invul}) at 3. One crystal five blocks east of
 * the player and four up per round ({@code ocrystal}), 30 ticks apart, the shot at tick {@code T = 14 + 30 r}:
 * <ol start="0">
 * <li>an egg, 1 a splash potion (the potion does not hurt what it hits: the crystal stays, the probe damages it, {@code cdmg}),
 * 2 an experience bottle (as the potion), all thrown by the player at it;</li>
 * <li>3 an arrow of a plain bow, full draw (critical), 4 a burning arrow of a Flame bow ({@code chbow}), both shot by the player;
 * 5 the fishing bobber (the crystal is "hooked" and gone the next tick; the line is reeled in 22 ticks later);</li>
 * <li>6 a burning arrow with no shooter ({@code charrow}: a dispenser's, fired down at it from above);</li>
 * <li>7 a ghast's fireball shot by the player, 8 a small fireball shot by the player, 9 a small fireball with no shooter,
 * 10 a wither skull and 11 a charged one shot by a chicken that stands behind the player ({@code chchicken}), made above the crystal and
 * falling on it ({@code chproj i:tick i:kind i:shooter i:shooterNetworkId d:x d:y d:z d:ax d:ay d:az}, kind and shooter as
 * {@link ScenarioDragonskull});</li>
 * <li>12 an ender pearl at the end (the thrower is teleported to where the crystal was, the blast first).</li>
 * </ol>
 * A crystal still standing 20 ticks after its shot is damaged by the probe ({@code cdmg}; a miss in the other rounds is also
 * recorded: {@code chmiss i:round}). 400 ticks.
 */
final class ScenarioCrystalhits extends ScenarioEnd {
    static final int ROUNDS = 13;
    int px, py, pz;
    int[] crystal = new int[ROUNDS];
    int chicken = -1;

    static int tick(int r) {
        return 14 + 30 * r;
    }

    int makeCrystal(Ctx c, double x, double y, double z, float yaw) {
        Entity e = net.minecraft.entity.Entities.create(200, c.world);
        e.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.world.addEntity(e);
        c.lines.add("ocrystal i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw));
        return e.networkId;
    }

    /** The client turning to a point (the eye is 1.62 above the feet). */
    void aimAt(Ctx c, double x, double y, double z) {
        double dx = x - c.p.x, dz = z - c.p.z;
        double dy = y - (c.p.y + 1.62);
        lookYaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
        lookPitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
    }

    void use(Ctx c, int slot) throws Exception {
        click(c, -1, 255, -1, 255, c.p.inventory.items[slot]);
    }

    void give(Ctx c, int slot, int id, int count, int dmg) throws Exception {
        held(c, slot, id, count, dmg);
        selectSlot(c, slot);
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
            fill(c, px - 6, py - 4, pz - 6, px + 12, py - 2, pz + 6, 1);
            fill(c, px - 6, py - 1, pz - 6, px + 12, py - 1, pz + 6, 49);
            fill(c, px - 6, py, pz - 6, px + 12, py + 9, pz + 6, 0);
        }
        if (i == 3) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + i);
            held(c, 4, 261, 1, 0);
            held(c, 8, 262, 64, 0);
            // the Flame bow (slot 5): the probe's stack with the enchantment, replayed by the test
            ItemStack bow = new ItemStack(261, 1, 0);
            bow.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[50], 1);
            c.p.inventory.items[5] = bow;
            c.lines.add("chbow i:" + i + " i:5 i:50 i:1");
        }
        double x = px + 5 + 0.5, z = pz + 0.5, cy = py + 4;
        for (int r = 0; r < ROUNDS; r++) {
            int t = tick(r);
            if (i == t - 4 && (r == 10 || r == 11)) {
                Entity e = net.minecraft.entity.Entities.create(93, c.world);
                e.setPositionAndAngles(px - 2.5, py, pz + 0.5, 90.0F, 0.0F);
                c.world.addEntity(e);
                chicken = e.networkId;
                c.lines.add("chchicken i:" + i + " d:" + d(px - 2.5) + " d:" + d((double) py) + " d:" + d(pz + 0.5));
            }
            if (i == t - 3) crystal[r] = makeCrystal(c, x, cy, z, 20.0F * r);
            // the aim of the player's shots, one tick before the use / release
            if (i == t - 1 && (r <= 5 || r == 12)) aimAt(c, x, cy, z);
            switch (r) {
                case 0:
                    if (i == t - 2) give(c, 0, 344, 16, 0);
                    if (i == t) use(c, 0);
                    break;
                case 1:
                    if (i == t - 2) give(c, 1, 373, 1, 16388);
                    if (i == t) use(c, 1);
                    break;
                case 2:
                    if (i == t - 2) give(c, 2, 384, 16, 0);
                    if (i == t) use(c, 2);
                    break;
                case 3:
                case 4: {
                    int slot = r == 3 ? 4 : 5;
                    if (i == t - 22) selectSlot(c, slot);
                    if (i == t - 21) click(c, -1, 255, -1, 255, c.p.inventory.items[slot]);
                    if (i == t) ScenarioBow.release(c);
                    break;
                }
                case 5:
                    if (i == t - 2) give(c, 6, 346, 1, 0);
                    if (i == t || i == t + 22) use(c, 6);
                    break;
                case 6:
                    if (i == t) {
                        net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, x, cy + 3.5, z);
                        a.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
                        a.setOnFireFor(100);
                        c.world.addEntity(a);
                        c.lines.add("charrow i:" + i + " d:" + d(x) + " d:" + d(cy + 3.5) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(-1.0) + " d:" + d(0.0)
                                + " f:" + f(1.5F) + " f:" + f(1.0F) + " i:1");
                    }
                    break;
                case 7:
                case 8:
                case 9:
                case 10:
                case 11:
                    if (i == t) {
                        int kind = r == 7 ? 0 : r == 8 || r == 9 ? 1 : r == 10 ? 2 : 3;
                        int shooter = r == 9 ? 0 : r >= 10 ? 2 : 1;
                        LivingEntity who = shooter == 1 ? c.p : shooter == 2 ? (LivingEntity) entity(c, chicken) : null;
                        double y = cy + 2.5;
                        ProjectileEntity p;
                        if (kind == 0) {
                            p = new FireballEntity(c.world, who, 0.0, -1.0, 0.0);
                        } else if (kind == 1) {
                            p = shooter != 0 ? new SmallFireballEntity(c.world, who, 0.0, -1.0, 0.0) : new SmallFireballEntity(c.world, x, y, z, 0.0, -1.0, 0.0);
                        } else {
                            WitherSkullEntity w = new WitherSkullEntity(c.world, who, 0.0, -1.0, 0.0);
                            if (kind == 3) w.setCharged(true);
                            p = w;
                        }
                        if (shooter != 0) {
                            p.y = y;
                            p.x = x;
                            p.z = z;
                        }
                        c.world.addEntity(p);
                        c.lines.add("chproj i:" + i + " i:" + kind + " i:" + shooter + " i:" + (who == null ? 0 : who.networkId) + " d:" + d(x) + " d:" + d(y) + " d:" + d(z)
                                + " d:" + d(0.0) + " d:" + d(-1.0) + " d:" + d(0.0));
                    }
                    break;
                case 12:
                    if (i == t - 2) give(c, 7, 368, 16, 0);
                    if (i == t) use(c, 7);
                    break;
                default:
                    break;
            }
            // a crystal that is still there (the potion and the bottle do not hurt it) is damaged by the probe
            if (i == t + 20) {
                Entity e = entity(c, crystal[r]);
                if (e != null && !e.removed) {
                    boolean took = e.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 1.0F);
                    c.lines.add("cdmg i:" + i + " i:" + crystal[r] + " z:" + (took ? 1 : 0));
                    if (r != 1 && r != 2) c.lines.add("chmiss i:" + r);
                }
            }
        }
        step(c, 0, 0, true);
    }
}
