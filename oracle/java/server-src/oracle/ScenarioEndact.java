package oracle;

import net.minecraft.inventory.Inventory;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "endact" (S3): the player's tools, blocks and items in the END (the dimension x action matrix), after the portal
 * journey of {@link ScenarioEndenter}. A 21 x 21 slab of glass is laid at the platform's level (the End has no ground near it) and a
 * 5 x 5 pit of obsidian (rebuilt before each test) lies six blocks east of the client. The End has water (no evaporation) but no
 * sky: water and lava buckets, ice (water where it is mined), flint and steel on obsidian, bedrock (fire that burns for ever
 * there: {@code FireBlock}) and end stone, a fire charge, saplings and bone meal, a daylight sensor (it keeps its metadata: {@code
 * DaylightDetectorBlock.updateOutputState} does nothing without a sky), a boat on water, thrown snowballs, eggs, potions, an
 * ender pearl, a fishing rod, an eye of ender, maps, a cake, a cauldron, a dispenser's water bucket, spawn eggs with breeding,
 * and TNT lit with flint and steel. Records as {@link ScenarioEnd}: {@code xsetb}, {@code held} (with an optional enchantment:
 * {@code held i:tick i:slot i:id i:count i:damage [i:ench i:level]}), {@code cset} / {@code dpin} for the dispenser, the client's packets;
 * the End's blocks around the client are dumped at the end ({@code xdump}).
 */
final class ScenarioEndact extends ScenarioEndenter {
    int fx, fy, fz;
    static final int[] START = {12, 24, 36, 48, 60, 72, 84, 96, 108, 120, 132, 144, 156, 168, 180, 200, 214};
    static final int TESTS = 17;

    void xfill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) xsetb(c, x, y, z, id, 0, 2);
    }

    void pit(Ctx c) {
        xfill(c, fx - 2, fy - 3, fz - 2, fx + 2, fy - 1, fz + 2, 49);
        xfill(c, fx - 2, fy, fz - 2, fx + 2, fy + 4, fz + 2, 0);
    }

    void aim(Ctx c, double x, double y, double z) {
        double dx = x - c.p.x, dz = z - c.p.z;
        double dy = y - (c.p.y + 1.62);
        lookYaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
        lookPitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
    }

    void useAir(Ctx c, int item, int count, int dmg) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, item, count, dmg, 0.0F, 0.0F, 0.0F));
    }

    void useBlock(Ctx c, int x, int y, int z, int face, int item, int count, int dmg) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, item, count, dmg, 0.5F, 1.0F, 0.5F));
    }

    void hand(Ctx c, int action, int x, int y, int z) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(action, x, y, z, 1));
    }

    void heldEnch(Ctx c, int slot, int id, int count, int damage, int ench, int level) {
        ItemStack s = new ItemStack(id, count, damage);
        s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[ench], level);
        c.p.inventory.items[slot] = s;
        c.lines.add("held i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:" + ench + " i:" + level);
    }

    void cont(Ctx c, int x, int y, int z, int slot, int id, int count, int damage) {
        ((Inventory) c.server.worlds[2].getBlockEntity(x, y, z)).setItem(slot, new ItemStack(id, count, damage));
        c.lines.add("cset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:0");
    }

    void pin(Ctx c, int x, int y, int z, long seed) throws Exception {
        java.lang.reflect.Field rf = Names.field(net.minecraft.block.entity.DispenserBlockEntity.class, "random");
        rf.setAccessible(true);
        rf.set(c.server.worlds[2].getBlockEntity(x, y, z), new java.util.Random(seed));
        c.lines.add("dpin i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " l:" + seed);
    }

    int animal(Ctx c, Class<?> kind, int n) {
        int seen = 0;
        for (Object o : c.server.worlds[2].entities) {
            if (kind.isInstance(o) && ++seen > n) return ((net.minecraft.entity.Entity) o).networkId;
        }
        return -1;
    }

    void endTick(Ctx c, int since) throws Exception {
        if (since == 1) {
            int bx = MathHelper.floor(c.p.x), by = MathHelper.floor(c.p.y), bz = MathHelper.floor(c.p.z);
            fx = bx + 6;
            fy = by;
            fz = bz;
            xfill(c, bx - 4, by - 1, bz - 10, bx + 16, by - 1, bz + 10, 20);
        }
        if (since == START[TESTS - 1] + 90) dumpEnd(c, c.i - 1, fx >> 4, fz >> 4, 1);
        int k = -1;
        for (int j = 0; j < TESTS; j++) if (since >= START[j]) k = j;
        if (k < 0) return;
        int ph = since - START[k];
        double cxd = fx + 0.5, czd = fz + 0.5;
        switch (k) {
            case 0: // water on the floor
                if (ph == 0) pit(c);
                if (ph == 1) aim(c, cxd, fy, czd);
                if (ph == 2) {
                    held(c, 0, 326, 1, 0);
                    useAir(c, 326, 1, 0);
                }
                break;
            case 1: // lava, then water on the lava (obsidian / cobblestone), an empty bucket takes what is left
                if (ph == 0) pit(c);
                if (ph == 1) aim(c, cxd, fy, czd);
                if (ph == 2) {
                    held(c, 0, 327, 1, 0);
                    useAir(c, 327, 1, 0);
                }
                if (ph == 6) {
                    held(c, 0, 326, 1, 0);
                    aim(c, cxd + 1.0, fy, czd);
                }
                if (ph == 7) useAir(c, 326, 1, 0);
                break;
            case 2: // an empty bucket takes a water source and a lava source
                if (ph == 0) {
                    pit(c);
                    xsetb(c, fx, fy, fz, 9, 0, 3);
                    xsetb(c, fx + 1, fy, fz, 11, 0, 3);
                }
                if (ph == 1) {
                    held(c, 0, 325, 2, 0);
                    aim(c, cxd, fy + 0.5, czd);
                }
                if (ph == 2) useAir(c, 325, 2, 0);
                if (ph == 4) aim(c, cxd + 1.0, fy + 0.5, czd);
                if (ph == 5) useAir(c, 325, 1, 0);
                break;
            case 3: // ice placed, mined with a pickaxe, mined with silk touch
                if (ph == 0) pit(c);
                if (ph == 1) held(c, 0, 79, 3, 0);
                if (ph == 2) useBlock(c, fx, fy - 1, fz, 1, 79, 3, 0);
                if (ph == 4) useBlock(c, fx + 1, fy - 1, fz, 1, 79, 2, 0);
                if (ph == 6) held(c, 0, 278, 1, 0);
                if (ph == 7) hand(c, 0, fx, fy, fz);
                if (ph == 10) hand(c, 2, fx, fy, fz);
                break;
            case 4:
                if (ph == 0) {
                    pit(c);
                    xsetb(c, fx, fy, fz, 79, 0, 3);
                }
                if (ph == 1) heldEnch(c, 0, 278, 1, 0, 33, 1);
                if (ph == 2) hand(c, 0, fx, fy, fz);
                if (ph == 5) hand(c, 2, fx, fy, fz);
                break;
            case 5: // fire: flint and steel on obsidian, bedrock, end stone; a fire charge
                if (ph == 0) {
                    pit(c);
                    xsetb(c, fx + 1, fy - 1, fz, 7, 0, 2);
                    xsetb(c, fx - 1, fy - 1, fz, 121, 0, 2);
                }
                if (ph == 1) held(c, 0, 259, 1, 0);
                if (ph == 2) useBlock(c, fx, fy - 1, fz, 1, 259, 1, 0);
                if (ph == 3) useBlock(c, fx + 1, fy - 1, fz, 1, 259, 1, 0);
                if (ph == 4) useBlock(c, fx - 1, fy - 1, fz, 1, 259, 1, 0);
                if (ph == 6) held(c, 0, 385, 2, 0);
                if (ph == 7) useBlock(c, fx, fy - 1, fz + 1, 1, 385, 2, 0);
                break;
            case 6: // a sapling on obsidian, on dirt (bone meal), a daylight sensor
                if (ph == 0) {
                    pit(c);
                    xsetb(c, fx + 1, fy - 1, fz, 3, 0, 2);
                    xsetb(c, fx + 1, fy, fz, 6, 0, 2);
                    xsetb(c, fx - 2, fy, fz - 2, 151, 7, 2);
                }
                if (ph == 1) held(c, 0, 6, 2, 0);
                if (ph == 2) useBlock(c, fx, fy - 1, fz, 1, 6, 2, 0);
                if (ph == 3) held(c, 0, 351, 6, 15);
                if (ph == 4 || ph == 6 || ph == 8) useBlock(c, fx + 1, fy, fz, 1, 351, 6, 15);
                break;
            case 7: // a boat on water
                if (ph == 0) {
                    pit(c);
                    xsetb(c, fx, fy, fz, 9, 0, 3);
                }
                if (ph == 1) held(c, 0, 333, 2, 0);
                if (ph == 2) aim(c, cxd, fy + 0.5, czd);
                if (ph == 3) useAir(c, 333, 2, 0);
                break;
            case 8: // snowballs, eggs
                if (ph == 0) pit(c);
                if (ph == 1) aim(c, cxd, fy, czd + 2.0);
                if (ph == 2) {
                    held(c, 0, 332, 16, 0);
                    useAir(c, 332, 16, 0);
                }
                if (ph == 4) useAir(c, 332, 15, 0);
                if (ph == 6) {
                    held(c, 0, 344, 16, 0);
                    useAir(c, 344, 16, 0);
                }
                if (ph == 8) useAir(c, 344, 15, 0);
                if (ph == 10) useAir(c, 344, 14, 0);
                break;
            case 9: // splash potions and a fishing rod over water
                if (ph == 0) {
                    pit(c);
                    xsetb(c, fx, fy, fz, 9, 0, 3);
                }
                if (ph == 1) aim(c, cxd, fy, czd + 1.0);
                if (ph == 2) {
                    held(c, 0, 373, 1, 16386);
                    useAir(c, 373, 1, 16386);
                }
                if (ph == 4) {
                    held(c, 0, 346, 1, 0);
                    aim(c, cxd, fy + 0.5, czd);
                }
                if (ph == 5) useAir(c, 346, 1, 0);
                if (ph == 11) useAir(c, 346, 1, 0);
                break;
            case 10: // eyes of ender, maps
                if (ph == 2) {
                    held(c, 0, 381, 2, 0);
                    useAir(c, 381, 2, 0);
                }
                if (ph == 4) useAir(c, 381, 1, 0);
                if (ph == 6) {
                    held(c, 0, 395, 1, 0);
                    useAir(c, 395, 1, 0);
                }
                if (ph == 9) useAir(c, 358, 1, 0);
                break;
            case 11: // cake, cauldron
                if (ph == 0) pit(c);
                if (ph == 2) {
                    held(c, 0, 354, 1, 0);
                    useBlock(c, fx, fy - 1, fz, 1, 354, 1, 0);
                }
                if (ph == 4) useBlock(c, fx, fy, fz, 1, -1, 0, 0);
                if (ph == 5) {
                    held(c, 0, 380, 1, 0);
                    useBlock(c, fx + 1, fy - 1, fz, 1, 380, 1, 0);
                }
                if (ph == 7) {
                    held(c, 0, 326, 1, 0);
                    useBlock(c, fx + 1, fy, fz, 1, 326, 1, 0);
                }
                break;
            case 12: // a dispenser with a water bucket and a lava bucket
                if (ph == 0) {
                    pit(c);
                    xsetb(c, fx, fy, fz, 23, 5, 2);
                }
                if (ph == 1) {
                    cont(c, fx, fy, fz, 0, 326, 1, 0);
                    cont(c, fx, fy, fz, 1, 327, 1, 0);
                    pin(c, fx, fy, fz, 5151);
                }
                if (ph == 2) xsetb(c, fx, fy + 1, fz, 152, 0, 3);
                if (ph == 6) xsetb(c, fx, fy + 1, fz, 0, 0, 3);
                if (ph == 8) xsetb(c, fx, fy + 1, fz, 152, 0, 3);
                break;
            case 13: // cows and pigs from spawn eggs, fed
                if (ph == 0) pit(c);
                if (ph == 2) {
                    held(c, 0, 383, 4, 92);
                    useBlock(c, fx - 1, fy - 1, fz, 1, 383, 4, 92);
                }
                if (ph == 3) useBlock(c, fx + 1, fy - 1, fz, 1, 383, 3, 92);
                if (ph == 5) held(c, 0, 296, 2, 0);
                if (ph == 6) interact(c, animal(c, net.minecraft.entity.living.mob.passive.animal.CowEntity.class, 0), 0);
                if (ph == 7) interact(c, animal(c, net.minecraft.entity.living.mob.passive.animal.CowEntity.class, 1), 0);
                break;
            case 14: // redstone dust, torches, a lamp on obsidian
                if (ph == 0) pit(c);
                if (ph == 2) {
                    held(c, 0, 331, 4, 0);
                    useBlock(c, fx, fy - 1, fz, 1, 331, 4, 0);
                }
                if (ph == 4) {
                    held(c, 0, 76, 4, 0);
                    useBlock(c, fx + 1, fy - 1, fz, 1, 76, 4, 0);
                }
                if (ph == 6) {
                    held(c, 0, 123, 4, 0);
                    useBlock(c, fx - 1, fy - 1, fz, 1, 123, 4, 0);
                }
                break;
            case 15: // ender pearls
                if (ph == 1) aim(c, cxd, fy, czd + 4.0);
                if (ph == 2) {
                    held(c, 0, 368, 4, 0);
                    useAir(c, 368, 4, 0);
                }
                if (ph == 8) useAir(c, 368, 3, 0);
                break;
            case 16: // TNT lit
                if (ph == 0) {
                    pit(c);
                    xsetb(c, fx + 1, fy, fz, 46, 0, 2);
                }
                if (ph == 2) {
                    held(c, 0, 259, 1, 0);
                    useBlock(c, fx + 1, fy, fz, 1, 259, 1, 0);
                }
                break;
        }
    }

    void endStep(Ctx c, int since) throws Exception {
        step(c, 0, 0, true);
    }
}
