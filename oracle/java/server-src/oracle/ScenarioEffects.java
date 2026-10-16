package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Status effects (D148). A hungry survival player (night: a zombie later) eats, one item every 35 ticks:
 * six raw chickens (hunger, 30 %), two rotten fleshes (hunger, 80 %), a spider eye (poison), then drinks a milk bucket
 * (the effects cleared: one packet 42 each), eats two poisonous potatoes (poison, 60 %), a golden apple (regeneration II
 * and absorption) and an enchanted golden apple (regeneration V, resistance, fire resistance, absorption); a zombie
 * (placed at 465) hits through the absorption and resistance until the player kills it with an iron sword. A second
 * player (joined at 40) watches. The player's save data at the end carries the active effects.
 */
final class ScenarioEffects extends Scenario {
    int zombieId = -1;

    static void hungry(Ctx c, int level) throws Exception {
        java.lang.reflect.Field fl = Names.field(net.minecraft.entity.living.player.HungerManager.class, "foodLevel");
        fl.setAccessible(true);
        java.lang.reflect.Field hm = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
        hm.setAccessible(true);
        fl.setInt(hm.get(c.p), level);
    }

    static void give(Ctx c, int slot, int id, int count, int meta) {
        c.p.inventory.items[slot] = new ItemStack(id, count, meta);
    }

    static void use(Ctx c, int id, int count, int meta) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, id, count, meta, 0.0F, 0.0F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) c.world.getData().setTimeOfDay(15000L);
        // six raw chickens
        if (i == 2) {
            hungry(c, 4);
            give(c, 0, 365, 6, 0);
        }
        if (i >= 3 && i <= 178 && (i - 3) % 35 == 0) use(c, 365, 1, 0);
        // two rotten fleshes
        if (i == 214) {
            hungry(c, 6);
            give(c, 0, 367, 2, 0);
        }
        if (i == 215 || i == 250) use(c, 367, 1, 0);
        // a spider eye
        if (i == 286) {
            hungry(c, 8);
            give(c, 0, 375, 1, 0);
        }
        if (i == 287) use(c, 375, 1, 0);
        // milk
        if (i == 330) give(c, 0, 335, 1, 0);
        if (i == 331) use(c, 335, 1, 0);
        // two poisonous potatoes
        if (i == 365) {
            hungry(c, 8);
            give(c, 0, 394, 2, 0);
        }
        if (i == 366 || i == 401) use(c, 394, 1, 0);
        // a golden apple, an enchanted golden apple (always edible)
        if (i == 440) give(c, 0, 322, 1, 0);
        if (i == 441) use(c, 322, 1, 0);
        if (i == 475) give(c, 0, 322, 1, 1);
        if (i == 476) use(c, 322, 1, 1);
        // a zombie (a spot level with the player), an iron sword
        if (i == 465) {
            int[][] spots = {{-5, -1}, {-4, -2}, {-6, -1}, {-4, -1}, {1, -3}, {-2, -3}};
            int fy = MathHelper.floor(c.p.y);
            for (int[] o : spots) {
                int bx = MathHelper.floor(c.p.x) + o[0], bz = MathHelper.floor(c.p.z) + o[1];
                if (c.world.getSurfaceHeight(bx, bz) != fy) continue;
                net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(54, c.world);
                m.setPositionAndAngles(bx + 0.5, fy, bz + 0.5, 0.0F, 0.0F);
                c.world.addEntity(m);
                zombieId = m.networkId;
                c.lines.add("mob i:54 d:" + Long.toHexString(Double.doubleToRawLongBits(bx + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) fy))
                        + " d:" + Long.toHexString(Double.doubleToRawLongBits(bz + 0.5)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(0.0F)));
                break;
            }
        }
        if (i == 530) give(c, 1, 267, 1, 0);
        if (i == 535) selectSlot(c, 1);
        if (i == 540 || i == 542 || i == 555 || i == 570 || i == 585 || i == 598) {
            if (zombieId >= 0) interact(c, zombieId, 1);
        }
    }

    @Override
    boolean pnbt() {
        return true;
    }
}
