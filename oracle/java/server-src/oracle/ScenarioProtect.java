package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "protect" (D197): the protection enchantments. Every damage a living entity takes above 0 draws from the static
 * {@code EnchantmentHelper.RANDOM} ({@code modifyProtection}: the sum of the worn pieces' protection, at most 25, as
 * {@code (sum + 1) >> 1} plus {@code nextInt((sum >> 1) + 1)}, at most 20 of it counting), so the Random is pinned at 1
 * ({@code enchrandom}) with {@code Item.random} (196). A night (15000), a flat stone stage (28 x 28), the player in survival
 * with a diamond sword. Armour A (3): iron boots with feather falling IV and fire protection III, leggings with protection III
 * and projectile protection II, a chestplate with protection II and blast protection III, a helmet with projectile
 * protection IV and protection I. Events: a zombie walks up and hits (10), the player strikes back at 60, 72, 84, 96 and 108
 * until it dies; lava in the player's cell from 115 to 138 (the lava damage, the burning: fire protection shortens it and
 * counts in the damage of the fire); a primed TNT (fuse 20) 4.5 blocks east with a nether star and a diamond next to it (160:
 * the blast, the star is immune, the diamond is destroyed); two falls, 7 blocks at 200 and 9.5 at 232 (the client sends the
 * positions: feather falling counts for the fall damage); armour B at 260 (every piece with protection IV, blast protection
 * IV, projectile protection IV and fire protection IV: the sum is capped at 25 and the 20 counts); a second TNT at 262 with a
 * pig (helmet with blast protection XX: the push is cut by {@code floor(impact * 3)}) and a zombie (blast protection II) next
 * to it, lit by the player (the blast is the player's: "explosion.player"); a pig in fire protection III boots in lava (90 to
 * 93, the burning goes on) and a pig in feather falling IV boots dropped eight blocks (100); fire in the cell of the second fall (231) and of a third one, 6 blocks at 330 (329); a skeleton with a bow eight blocks west from 300 shoots at the player (projectile protection; a stuck arrow). The
 * health is set back to 20 before each event. A second player joins at 40. 420 ticks.
 */
class ScenarioProtect extends StageMode {
    /** The tick the lava under the burning pig goes (the variant {@link ScenarioProtect2} takes it away at 93). */
    int lavaOff() {
        return 135;
    }

    int zombie = -1;
    double fx, fz, fy, vy, bottom;
    boolean falling = false;

    void pos(Ctx c, double y, boolean ground) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(fx, y, y + 1.62, fz, c.p.yaw, c.p.pitch, ground));
    }

    /** The client falls from {@code h} blocks above its feet: a position up, then one per tick with gravity. */
    boolean fall(Ctx c, int start, double h) throws Exception {
        boolean sent = false;
        if (c.i == start) {
            falling = true;
            vy = 0.0;
            fy = bottom + h;
            pos(c, fy, false);
            sent = true;
        } else if (falling) {
            vy = (vy - 0.08) * 0.98;
            double ny = fy + vy;
            boolean ground = false;
            if (ny <= bottom) {
                ny = bottom;
                ground = true;
                falling = false;
            }
            fy = ny;
            pos(c, ny, ground);
            sent = true;
        }
        return sent;
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        boolean sent = false;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 196);
            D197.pinEnchantRandom(c, 1970L);
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fx = c.p.x;
            fz = c.p.z;
            bottom = c.p.y;
            fill(c, px - 14, py, pz - 14, px + 14, py + 9, pz + 14, 0);
            fill(c, px - 14, py - 1, pz - 14, px + 14, py - 1, pz + 14, 1);
        }
        if (i == 3) {
            give(c, 0, 276, 1, 0);
            armor(c, 0, 309, 2, 4, 1, 3);
            armor(c, 1, 308, 0, 3, 4, 2);
            armor(c, 2, 307, 0, 2, 3, 3);
            armor(c, 3, 306, 4, 4, 0, 1);
        }
        if (i == 10) zombie = D197.mob(c, 54, px + 3.5, py, pz + 0.5, 0.0F).networkId;
        if (i == 60 || i == 72 || i == 84 || i == 96 || i == 108) {
            Entity z = entity(c, zombie);
            if (z != null && !z.removed) interact(c, zombie, 1);
        }
        if (i == 40 || i == 112 || i == 150 || i == 160 || i == 230 || i == 258 || i == 300 || i == 328 || i == 340 || i == 380) PotionUtil.setHealth(c, 20.0F);
        // a pig in fire protection III boots stands in lava (the lava damage, the burning: ON_FIRE counts the protection)
        if (i == 80) D197.mob(c, 90, px - 5.5, py, pz - 5.5, 0.0F, D197.piece(1, 309, 0).e(1, 3));
        if (i == 90) D197.putLate(c, px - 6, py, pz - 6, 11, 0);
        if (i == lavaOff()) D197.putLate(c, px - 6, py, pz - 6, 0, 0);
        // a pig in feather falling IV boots falls eight blocks (FALL counts the protection of a mob too)
        if (i == 100) D197.mob(c, 90, px - 3.5, py + 8, pz - 3.5, 0.0F, D197.piece(0, 309, 0).e(2, 4));
        if (i == 115) D197.putLate(c, px, py, pz, 11, 0);
        if (i == 138) D197.putLate(c, px, py, pz, 0, 0);
        if (i == 160) {
            D197.tnt(c, px + 5.0, py, pz + 0.5, 20);
            D197.item(c, px + 6.5, py + 0.1, pz + 1.5, 399, 1, 0);
            D197.item(c, px + 6.0, py + 0.1, pz - 0.5, 264, 1, 0);
        }
        // fire in the cell the client lands in: the fire damage and the burning (setOnFireFor(8) shortened by fire protection)
        if (i == 231) D197.putLate(c, px, py, pz, 51, 0);
        // (the lava's burning ended before 329: the third fall lands in fire again and sets the client alight)
        if (i == 329) D197.putLate(c, px, py, pz, 51, 0);
        if (fall(c, 200, 7.0) | fall(c, 232, 9.5) | fall(c, 330, 6.0)) sent = true;
        if (i == 260) {
            for (int s = 0; s < 4; s++) armor(c, s, 309 - s, 0, 4, 3, 4, 4, 4, 1, 4);
        }
        if (i == 262) {
            D197.tnt(c, px + 5.0, py, pz - 0.5, 20, true);
            D197.mob(c, 90, px + 6.5, py, pz + 1.5, 0.0F, D197.piece(4, 298, 0).e(3, 20));
            D197.mob(c, 54, px + 6.5, py, pz - 2.5, 0.0F, D197.piece(2, 307, 0).e(3, 2).e(0, 4), D197.piece(3, 306, 0).e(0, 3));
        }
        if (i == 300) D197.mob(c, 51, px - 8.5, py, pz + 0.5, 0.0F, D197.piece(0, 261, 0));
        if (!sent) standStill(c);
        runGives(c);
        runNamedGives(c);
    }
}
