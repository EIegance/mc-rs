package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "bowench" (D203): enchanted bows. A night (15000), a flat stone stage, the player in survival; {@code Item.random}
 * (203) and {@code EnchantmentHelper.RANDOM} (2031) are pinned at 1. Bows in the hotbar: 0 power III, 1 punch II, 2 flame, 3 infinity,
 * 4 power V + punch II + flame + unbreaking III (worn down), 5 power I worn out (damage 384: the next shot breaks it); eight arrows in slot 8. Each shot
 * draws the bow (a use at T+1, a victim made four ticks before the release, the aim and the release in one tick):
 * <ul>
 * <li>10: power III at a pig, full draw; 55: punch II at a cow (knockback along the arrow); 100: flame at a pig (it burns for
 * five seconds); 145: flame at a cow (the arrow burns the target, the burning arrow itself goes out of the world on the hit);</li>
 * <li>190: infinity at a cow (the arrows stay, the arrow cannot be picked up); 235: the all-enchantments bow with a half draw at a
 * pig (unbreaking draws the player's Random);</li>
 * <li>280: flame, a steep shot into the ground at the player's feet (the burning arrow in the block: the flag, the burning down, a
 * damage mark every second; picked up again once it stopped shaking);</li>
 * <li>325: infinity with the arrows replaced by a stick while the bow is drawn (infinity still shoots, no arrow is used);</li>
 * <li>370: the worn-out power I bow at a cow (the shot breaks it);</li>
 * <li>395: flame at a block of TNT on a pillar three blocks north and five up (steeply, so the arrow passes over animals; the burning arrow primes it, the block goes, the explosion 80 ticks later hurts what is near);</li>
 * <li>481 to 549: the flame bow at a zombie close by (it burns and ignites the player when it hits), the all-enchantments bow at another (pushed);</li>
 * <li>420 to 600: two skeletons, one with a punch II bow (eight blocks west) and one with a flame bow (eight blocks north), and a
 * third with power III + punch I + flame (east), shoot at the player: a hit pushes (punch) or sets him on fire (flame); his
 * health is set to 20 now and then.</li>
 * </ul>
 * A second player joins at 40. 580 ticks (a zombie burnt to death by a skeleton's flame arrow at 592 is credited to the player by the damage tracker, which the port does not model).
 */
final class ScenarioBowench extends StageMode {
    int pending = -1;
    int[] victims = new int[16];
    int vk = 0;

    /** The use of the held bow (the stack as the player holds it). */
    static void useHeld(Ctx c) throws Exception {
        ItemStack s = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 261, 1, s == null ? 0 : s.getMetadata(), 0.0F, 0.0F, 0.0F));
    }

    /** The client turning to a point (the arrow leaves 1.52 above the shooter's feet). */
    static void aimAt(Ctx c, double x, double y, double z) throws Exception {
        double dx = x - c.p.x, dz = z - c.p.z;
        double dy = y - (c.p.y + 1.52);
        float yaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
        float pitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
        ScenarioBow.look(c, yaw, pitch);
    }

    /** A victim of an entity id east of the player. */
    int spawn(Ctx c, int kind, double dx) {
        return D197.mob(c, kind, px + dx, py, pz + 0.5, 90.0F).networkId;
    }

    /** One shot: bow slot {@code slot}, a victim of {@code kind}, a draw of {@code draw} ticks starting at {@code t}. */
    void shot(Ctx c, int t, int slot, int kind, int draw) throws Exception {
        int i = c.i;
        if (i == t) selectSlot(c, slot);
        if (i == t + 1) useHeld(c);
        if (i == t + draw - 3) victims[vk++ % 16] = spawn(c, kind, 5.5);
        if (i == t + draw + 1) {
            Entity v = entity(c, victims[(vk - 1) % 16]);
            if (v != null && !v.removed) ScenarioBow.aim(c, v);
            ScenarioBow.release(c);
            aimed = true;
        }
    }

    boolean aimed;

    void before(Ctx c) throws Exception {
        int i = c.i;
        aimed = false;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 203);
            D197.pinEnchantRandom(c, 2031L);
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 14, py, pz - 14, px + 14, py + 9, pz + 14, 0);
            fill(c, px - 14, py - 1, pz - 14, px + 14, py - 1, pz + 14, 1);
        }
        if (i == 3) {
            give(c, 0, 261, 1, 0, 48, 3);
            give(c, 1, 261, 1, 0, 49, 2);
            give(c, 2, 261, 1, 0, 50, 1);
            give(c, 3, 261, 1, 0, 51, 1);
            give(c, 4, 261, 1, 100, 48, 5, 49, 2, 50, 1, 34, 3);
            give(c, 5, 261, 1, 384, 48, 1);
            give(c, 8, 262, 8, 0);
        }
        shot(c, 10, 0, 90, 21);
        shot(c, 55, 1, 92, 21);
        shot(c, 100, 2, 90, 21);
        shot(c, 145, 2, 92, 21);
        shot(c, 190, 3, 92, 21);
        shot(c, 235, 4, 90, 12);
        // a steep shot into the ground at the feet
        if (i == 280) {
            selectSlot(c, 2);
            ScenarioBow.look(c, ScenarioBow.groundYaw(c), 80.0F);
            aimed = true;
        }
        if (i == 281) useHeld(c);
        if (i == 295) ScenarioBow.release(c);
        // infinity with the arrows gone while the bow is drawn
        if (i == 325) selectSlot(c, 3);
        if (i == 326) useHeld(c);
        if (i == 336) giveAt(337, 8, 280, 1, 0);
        if (i == 343) victims[vk++ % 16] = spawn(c, 90, 5.5);
        if (i == 347) {
            Entity v = entity(c, victims[(vk - 1) % 16]);
            if (v != null && !v.removed) ScenarioBow.aim(c, v);
            ScenarioBow.release(c);
            aimed = true;
        }
        if (i == 350) giveAt(351, 8, 262, 8, 0);
        shot(c, 370, 5, 92, 21);
        // a block of TNT three blocks north and five up and a flame arrow at it: the burning arrow primes it (the shooter is the igniter), the block goes
        if (i == 394) {
            // (on a pillar, so the zombies around the player are under the arrow's path)
            for (int k = 0; k < 5; k++) D197.putLate(c, px, py + k, pz - 3, 1, 0);
            D197.putLate(c, px, py + 5, pz - 3, 46, 0);
        }
        if (i == 395) selectSlot(c, 2);
        if (i == 396) useHeld(c);
        if (i == 416) {
            aimAt(c, px + 0.5, py + 5.5, pz - 2.0);
            aimed = true;
        }
        if (i == 417) ScenarioBow.release(c);
        if (i == 420) {
            D197.mob(c, 51, px - 5.5, py, pz + 4.5, 0.0F, D197.piece(0, 261, 0).e(49, 2));
            D197.mob(c, 51, px + 0.5, py, pz - 8.5, 0.0F, D197.piece(0, 261, 0).e(50, 1));
            D197.mob(c, 51, px - 4.5, py, pz - 6.5, 0.0F, D197.piece(0, 261, 0).e(48, 1));
        }
        // a boat south of the player and a weak flame arrow at it (8 ticks of draw): the arrow hurts it (damage 20), sets it on fire
        // for five seconds (BoatEntity.baseTick: ON_FIRE damage once a second)
        if (i == 424) {
            net.minecraft.entity.vehicle.BoatEntity b = new net.minecraft.entity.vehicle.BoatEntity(c.world, px + 0.5, py, pz + 5.5);
            c.world.addEntity(b);
            c.lines.add("addfar i:424 d:" + D197.d(px + 0.5) + " d:" + D197.d(py) + " d:" + D197.d(pz + 5.5) + " i:0 i:0 i:1");
        }
        if (i == 425) selectSlot(c, 2);
        if (i == 426) useHeld(c);
        if (i == 434) {
            aimAt(c, px + 0.5, py + 0.25, pz + 5.5);
            ScenarioBow.release(c);
            aimed = true;
        }
        // the flame bow at a zombie 1.5 blocks east: the arrow burns it (it stays close: a burning zombie that hits sets its victim on
        // fire); then the all-enchantments bow (power V, punch II, flame) at a zombie 3.5 blocks west (the arrow pushes it); the zombies
        // do not die before the scenario ends (the damage tracker, see above)
        if (i == 481) selectSlot(c, 2);
        if (i == 482) useHeld(c);
        if (i == 501) victims[vk++ % 16] = D197.mob(c, 54, px + 1.5, py, pz + 0.5, 90.0F).networkId;
        if (i == 504) {
            Entity z = entity(c, victims[(vk - 1) % 16]);
            if (z != null && !z.removed) ScenarioBow.aim(c, z);
            ScenarioBow.release(c);
            aimed = true;
        }
        if (i == 526) selectSlot(c, 4);
        if (i == 527) useHeld(c);
        if (i == 546) victims[vk++ % 16] = D197.mob(c, 54, px - 3.5, py, pz + 0.5, 270.0F).networkId;
        if (i == 549) {
            Entity z = entity(c, victims[(vk - 1) % 16]);
            if (z != null && !z.removed) ScenarioBow.aim(c, z);
            ScenarioBow.release(c);
            aimed = true;
        }
        if (i == 480) D197.mob(c, 51, px + 8.5, py, pz + 0.5, 0.0F, D197.piece(0, 261, 0).e(48, 3).e(49, 1).e(50, 1));
        // (the zombies around him hit him: a dead player drops the bows)
        if (i >= 5 && i % 15 == 0) PotionUtil.setHealth(c, 20.0F);
        if (!aimed) standStill(c);
        runGives(c);
    }
}
