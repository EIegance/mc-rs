package oracle;

import net.minecraft.enchantment.Enchantment;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "nploot" (NP2b): mobs that pick up loot (canPickUpLoot) and the pickup rules of {@code MobEntity.mobTick}: an empty slot
 * takes anything of the slot, a held piece is replaced only by a better one (a sword of more damage, an armour piece of more
 * protection, a tie by the damage value or a tag), the old stack is dropped on a roll, the drop chance becomes 2. A skeleton that
 * takes a weapon runs {@code SkeletonEntity.updateAttackType} (its goal for the item in hand: the bow's ranged attack or the melee
 * one), also when its attack goal is running. Four sealed pens (3 x 3 x 3 of air, a stone roof): A a zombie with empty hands, B a
 * zombie with a pumpkin on its head, C a skeleton with a bow, D a skeleton with empty hands; and two open skeletons that see the
 * player (night, normal difficulty), E with a bow and F with empty hands, whose attack goals run when the sword / the bow drops at
 * their feet. The player is healed between volleys.
 * Records: the stage's, {@code nlmob i:tick i:kind d:x d:y d:z f:yaw i:slot i:id} (slot -1: nothing in hand; the mob picks up
 * loot) and {@code nldrop i:tick i:id i:meta i:ench i:lvl d:x d:y d:z} (an item entity at a mob's feet), {@code health i:tick f:hp}.
 */
final class ScenarioNploot extends WitherBase {
    /** {tick, id, meta, ench, level} per mob, drops at the mob's feet. */
    static final int[][][] DROPS = {
        {{14, 306, 0, -1, 0}, {18, 310, 0, -1, 0}, {22, 298, 0, -1, 0}, {26, 314, 0, -1, 0}, {30, 307, 0, -1, 0}, {34, 303, 0, -1, 0},
         {38, 311, 0, -1, 0}, {42, 308, 0, -1, 0}, {46, 312, 0, -1, 0}, {50, 301, 0, -1, 0}, {54, 309, 0, -1, 0}, {58, 86, 0, -1, 0},
         {62, 280, 0, -1, 0}, {66, 268, 0, -1, 0}, {70, 283, 0, -1, 0}, {74, 272, 0, -1, 0}, {78, 272, 10, -1, 0}, {82, 267, 0, 16, 1},
         {86, 267, 0, -1, 0}, {90, 267, 0, 16, 2}, {94, 307, 30, -1, 0}, {98, 307, 0, 0, 1}, {102, 311, 20, -1, 0}},
        {{14, 306, 0, -1, 0}, {20, 86, 0, -1, 0}, {26, 310, 0, -1, 0}, {32, 310, 5, -1, 0}},
        {{14, 272, 0, -1, 0}, {30, 261, 0, -1, 0}, {40, 267, 0, -1, 0}, {50, 310, 0, -1, 0}, {60, 280, 0, -1, 0}, {70, 276, 0, -1, 0}},
        {{14, 261, 0, -1, 0}, {40, 268, 0, -1, 0}, {60, 261, 0, -1, 0}, {80, 267, 0, 16, 3}},
        {{40, 272, 0, -1, 0}, {120, 276, 0, -1, 0}},
        {{40, 261, 0, -1, 0}, {120, 267, 0, -1, 0}},
    };
    /** {kind, slot, id}: the mobs in pen order. */
    static final int[][] MOBS = {{54, -1, -1}, {54, 4, 86}, {51, 0, 261}, {51, -1, -1}, {51, 0, 261}, {51, -1, -1}};
    final MobEntity[] mobs = new MobEntity[6];

    boolean secondPlayer() {
        return false;
    }

    void nlmob(Ctx c, int k, double x, double z) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(MOBS[k][0], c.world);
        float yaw = k >= 4 ? 90.0F : 0.0F;
        m.setPositionAndAngles(x, py, z, yaw, 0.0F);
        if (MOBS[k][1] >= 0) m.setEquipment(MOBS[k][1], new ItemStack(MOBS[k][2], 1, 0));
        m.setCanPickupLoot(true);
        c.world.addEntity(m);
        mobs[k] = m;
        c.lines.add("nlmob i:" + c.i + " i:" + MOBS[k][0] + " d:" + d(x) + " d:" + d((double) py) + " d:" + d(z) + " f:" + f(yaw)
                + " i:" + MOBS[k][1] + " i:" + MOBS[k][2]);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            difficulty(c, 2);
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 30, py, pz - 30, px + 30, py + 8, pz + 14, 0);
            fill(c, px - 30, py - 1, pz - 30, px + 30, py - 1, pz + 14, 1);
            put(c, px, py - 1, pz, 7, 0);
            for (int k = 0; k < 4; k++) {
                int bx = px - 18 + 8 * k, bz = pz - 14;
                fill(c, bx - 2, py, bz - 2, bx + 2, py + 3, bz + 2, 1);
                fill(c, bx - 1, py, bz - 1, bx + 1, py + 2, bz + 1, 0);
            }
        }
        if (i == 10) {
            for (int k = 0; k < 4; k++) nlmob(c, k, px - 18 + 8 * k + 0.5, pz - 14 + 0.5);
            nlmob(c, 4, px + 6.5, pz + 0.5);
            nlmob(c, 5, px - 6.5, pz + 4.5);
        }
        if (i >= 10) {
            for (int k = 0; k < DROPS.length; k++) {
                for (int[] dr : DROPS[k]) {
                    if (dr[0] != i) continue;
                    ItemStack s = new ItemStack(dr[1], 1, dr[2]);
                    if (dr[3] >= 0) s.addEnchantment(Enchantment.BY_ID[dr[3]], dr[4]);
                    // an open skeleton walks: its feet are where it stands now
                    double x = mobs[k].x, y = mobs[k].y, z = mobs[k].z;
                    c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, x, y, z, s));
                    c.lines.add("nldrop i:" + i + " i:" + dr[1] + " i:" + dr[2] + " i:" + dr[3] + " i:" + dr[4] + " d:" + d(x) + " d:" + d(y) + " d:" + d(z));
                }
            }
        }
        if (i == 60 || i == 120 || i == 180 || i == 240) {
            c.p.setHealth(20.0F);
            c.lines.add("health i:" + i + " f:" + f(20.0F));
        }
    }
}
