package oracle;

import net.minecraft.enchantment.Enchantment;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "armed" (D152): tools and weapons in the hands of mobs and of the player (their attack damage attribute
 * modifiers). Night all along; one player holds, in the hotbar, 0 an iron sword, 1 a diamond axe, 2 a stone pickaxe,
 * 3 a diamond sword with sharpness III, 4 a stone shovel, 5 a diamond sword with smite II, 6 a wooden sword, 8 nothing.
 * <pre>
 *   2    three pigs beside the player, hit with the hand, the pickaxe, the axe and the wooden sword, then (the client
 *        jumping: two position packets off the ground) a hit while falling (a critical hit)
 *   2    a zombie holding an iron sword 5 blocks away walks up and hits the player; the player hits back with the iron
 *        sword, then the sharpness sword
 *   150  a zombie holding a stone shovel; the player hits with the shovel, then the axe
 *   280  a zombie holding a diamond sword with sharpness II (a tag); the player hits with the smite sword
 *   400  a zombie with empty hands that picks up loot, an iron sword dropped at its feet (its equipment changes in the
 *        run); it walks up to the player, who hits back with the iron sword
 * </pre>
 * Everything the probe sets is recorded: {@code amob i:tick i:kind d:x d:y d:z f:yaw i:hand i:enchId i:enchLvl i:pickup}
 * (hand -1: nothing), {@code aitem i:tick i:slot i:id i:enchId i:enchLvl} (enchId -1: none), {@code adrop i:tick i:id
 * d:x d:y d:z}, {@code ahealth i:tick f:health}; the pigs as {@code mob} (see {@link Scenario#placeMobs}).
 */
final class ScenarioArmed extends Scenario {
    static final int[][] SPOTS = {{-5, -1}, {-4, -2}, {-6, -1}, {-4, -1}, {1, -3}, {-2, -3}};
    int[] pigs;
    int zombie = -1;
    double px, py, pz;
    float yaw, pitch;

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void item(Ctx c, int slot, int id, int ench, int lvl) {
        ItemStack s = new ItemStack(id, 1, 0);
        if (ench >= 0) s.addEnchantment(Enchantment.BY_ID[ench], lvl);
        c.p.inventory.items[slot] = s;
        c.lines.add("aitem i:" + c.i + " i:" + slot + " i:" + id + " i:" + ench + " i:" + lvl);
    }

    /** A zombie on the first level spot of SPOTS (the strip north-west of the spawn point), recorded. */
    int[] zombie(Ctx c, int hand, int ench, int lvl, boolean pickup) {
        int fy = MathHelper.floor(c.p.y);
        for (int[] o : SPOTS) {
            int bx = MathHelper.floor(c.p.x) + o[0], bz = MathHelper.floor(c.p.z) + o[1];
            if (c.world.getSurfaceHeight(bx, bz) != fy) continue;
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(54, c.world);
            m.setPositionAndAngles(bx + 0.5, fy, bz + 0.5, 0.0F, 0.0F);
            if (hand >= 0) {
                ItemStack s = new ItemStack(hand, 1, 0);
                if (ench >= 0) s.addEnchantment(Enchantment.BY_ID[ench], lvl);
                m.setEquipment(0, s);
            }
            if (pickup) m.setCanPickupLoot(true);
            c.world.addEntity(m);
            zombie = m.networkId;
            c.lines.add("amob i:" + c.i + " i:54 d:" + d(bx + 0.5) + " d:" + d((double) fy) + " d:" + d(bz + 0.5) + " f:" + f(0.0F) + " i:" + hand + " i:" + ench + " i:" + lvl + " i:" + (pickup ? 1 : 0));
            return new int[]{bx, bz};
        }
        throw new RuntimeException("no level spot");
    }

    void move(Ctx c, double y, boolean ground) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(px, y, y + 1.62, pz, yaw, pitch, ground));
    }

    void before(Ctx c) throws Exception {
        int t = c.i;
        if (t == 1) {
            px = c.p.x;
            py = c.p.y;
            pz = c.p.z;
            yaw = c.p.yaw;
            pitch = c.p.pitch;
        }
        // the client's jump: two packets off the ground, then back
        if (t == 52) move(c, py + 1.0, false);
        else if (t == 53) move(c, py + 0.5, false);
        else if (t == 54) move(c, py + 0.5, false);
        else if (t == 55) move(c, py, true);
        else standStill(c);
        if (t == 1) c.world.getData().setTimeOfDay(15000L);
        if (t == 2) {
            item(c, 0, 267, -1, 0);
            item(c, 1, 279, -1, 0);
            item(c, 2, 274, -1, 0);
            item(c, 3, 276, 16, 3);
            item(c, 4, 273, -1, 0);
            item(c, 5, 276, 17, 2);
            item(c, 6, 268, -1, 0);
            pigs = placeMobs(c, 90, 90, 90);
            zombie(c, 267, -1, 0, false);
            selectSlot(c, 8);
        }
        // the pigs
        if (t == 10) interact(c, pigs[0], 1);
        if (t == 14) selectSlot(c, 2);
        if (t == 16) interact(c, pigs[0], 1);
        if (t == 20) selectSlot(c, 1);
        if (t == 22) interact(c, pigs[1], 1);
        if (t == 30) selectSlot(c, 6);
        if (t == 32) interact(c, pigs[1], 1);
        if (t == 36) interact(c, pigs[2], 1);
        if (t == 54) {
            selectSlot(c, 0);
            interact(c, pigs[2], 1);
        }
        if (t == 60) interact(c, pigs[2], 1);
        // the iron sword zombie
        if (t == 62) selectSlot(c, 0);
        if (t >= 80 && t <= 104 && t % 8 == 0) interact(c, zombie, 1);
        if (t == 106) selectSlot(c, 3);
        if (t >= 112 && t <= 144 && t % 8 == 0) interact(c, zombie, 1);
        if (t == 150) {
            c.p.setHealth(20.0F);
            c.lines.add("ahealth i:" + t + " f:" + f(20.0F));
            zombie(c, 273, -1, 0, false);
            selectSlot(c, 4);
        }
        if (t >= 205 && t <= 245 && t % 8 == 5) interact(c, zombie, 1);
        if (t == 247) selectSlot(c, 1);
        if (t >= 253 && t <= 277 && t % 8 == 5) interact(c, zombie, 1);
        if (t == 280) {
            c.p.setHealth(20.0F);
            c.lines.add("ahealth i:" + t + " f:" + f(20.0F));
            zombie(c, 276, 16, 2, false);
            selectSlot(c, 5);
        }
        if (t >= 330 && t <= 390 && t % 8 == 2) interact(c, zombie, 1);
        if (t == 400) {
            c.p.setHealth(20.0F);
            c.lines.add("ahealth i:" + t + " f:" + f(20.0F));
            int[] at = zombie(c, -1, -1, 0, true);
            double ix = at[0] + 0.5, iz = at[1] + 0.5, iy = MathHelper.floor(c.p.y);
            c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, ix, iy, iz, new ItemStack(267, 1, 0)));
            c.lines.add("adrop i:" + t + " i:267 d:" + d(ix) + " d:" + d(iy) + " d:" + d(iz));
            selectSlot(c, 0);
        }
        if (t >= 470 && t <= 520 && t % 6 == 0) interact(c, zombie, 1);
    }
}
