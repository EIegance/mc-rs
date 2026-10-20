package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.world.World;

/**
 * Variant "np7endtail2" (NP7, T10b): what the rest of the move of a mob that crossed an end portal does to it in the End, case by case
 * (the cases {@link ScenarioNp7endtail} lets cover each other: its pig that meets the fire is pricked by the cactus as well, and the second
 * hurt of the same size is refused by the invulnerability window). As there: the {@link ScenarioEndenter} journey to the End (the player stays
 * on the platform, invulnerable), a patch of end portal blocks in the overworld; from the arrival on:
 * <ul>
 * <li>10: a zombie pigman with 1 health and a full diamond armour (armour value 20) over the cactus that the End has at the cell its box
 *     covers: {@code takeDamage(CACTUS, 1)} is softened by the armour to 0.2 (it survives and is hurt); damage that ignores the armour would kill it;</li>
 * <li>18: a pig on a column of its own (no cactus) while the End has fire at (100, 50, 0): the fire source check of the rest of its move meets
 *     the fire and hurts it ({@code takeFireDamage(1)}), the only hurt it gets;</li>
 * <li>30, 31: a pig at the corner where four cells meet, over the portal layer: end portal blocks on one diagonal, a water source and a lava
 *     source on the other. The lava sets it on fire (15 s) and hurts it, the water makes it {@code inWater}; the End has no fire where it
 *     ends up, so the rest of its move is {@code isWet() && fire > 0}: the fire is put out with the fizz.</li>
 * </ul>
 * Recorded as {@code oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra} (extra 2: health 1, diamond armour), {@code setb}, {@code xsetb}.
 */
final class ScenarioNp7endtail2 extends ScenarioEndenter {
    void make(Ctx c, int kind, double x, double y, double z, int extra) {
        World w = c.world;
        Entity e = net.minecraft.entity.Entities.create(kind, w);
        e.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
        if (extra == 2) {
            LivingEntity l = (LivingEntity) e;
            l.setHealth(1.0F);
            l.setEquipment(1, new ItemStack(313, 1, 0));
            l.setEquipment(2, new ItemStack(312, 1, 0));
            l.setEquipment(3, new ItemStack(311, 1, 0));
            l.setEquipment(4, new ItemStack(310, 1, 0));
        }
        w.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(0.0) + " d:" + d(0.0) + " i:" + extra);
    }

    void endTick(Ctx c, int since) throws Exception {
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
        }
        if (since == 2) {
            // the patch of end portal blocks, a floor under it, air over it
            fill(c, px + 6, py - 4, pz + 6, px + 12, py - 2, pz + 12, 1);
            fill(c, px + 6, py, pz + 6, px + 12, py + 6, pz + 12, 0);
            fill(c, px + 6, py - 1, pz + 6, px + 12, py - 1, pz + 12, 1);
            fill(c, px + 7, py - 1, pz + 7, px + 11, py - 1, pz + 11, 119);
        }
        if (since == 3) xsetb(c, px + 9, py, pz + 9, 81, 0, 2);
        if (since == 10) make(c, 57, px + 9.5, py - 0.6, pz + 9.5, 2);
        if (since == 17) xsetb(c, 100, 50, 0, 51, 0, 2);
        if (since == 18) make(c, 90, px + 7.5, py - 0.6, pz + 7.5, 0);
        if (since == 20) xsetb(c, 100, 50, 0, 0, 0, 2);
        // water and lava on the diagonal of the corner (px + 11, pz + 11), set a tick before the pig so that neither has flowed
        if (since == 30) {
            setb(c, px + 11, py - 1, pz + 10, 9, 0, 2);
            setb(c, px + 10, py - 1, pz + 11, 11, 0, 2);
        }
        if (since == 31) make(c, 90, px + 11.0, py - 0.6, pz + 11.0, 0);
    }
}
