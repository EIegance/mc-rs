package oracle;

import net.minecraft.inventory.Inventory;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "firewolf" (parity audit, combat): a dispenser's fire charge (a {@code SmallFireballEntity} without a shooter) hits a wild
 * wolf. The fireball is its own damage source's attacker ({@code DamageSource.fireball(f, null)}): not a player and not an arrow,
 * so {@code WolfEntity.takeDamage} halves the damage ({@code (amount + 1) / 2}). A dispenser facing south at z + 2 with four fire
 * charges; a redstone block next to it at 8, 30 and 52 (air at 20 and 42) pulses it three times into a corridor one block wide with a
 * wild wolf in it. A second player joins at 40.
 *
 * <p>Records: {@code wfill} (the stage, as in {@link PotionUtil#fill}; the redstone block with flags 3), {@code dset i:tick i:x
 * i:y i:z i:slot i:id i:count i:damage} and {@code dpin i:tick i:x i:y i:z l:seed} (the dispenser's own Random), {@code mobat}.
 * {@code Item.random} is pinned at tick 1.
 */
final class ScenarioFirewolf extends Scenario {
    int px, py, pz;

    void blocks(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta, int flags) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 197);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            blocks(c, px - 3, py, pz + 1, px + 3, py + 4, pz + 9, 0, 0, 2);
            blocks(c, px - 3, py - 1, pz + 1, px + 3, py - 1, pz + 9, 1, 0, 2);
            // the corridor of the wolf: walls at x - 1 and x + 1 from the dispenser's row to a wall at the end
            blocks(c, px - 1, py, pz + 2, px - 1, py + 2, pz + 8, 1, 0, 2);
            blocks(c, px + 1, py, pz + 2, px + 1, py + 2, pz + 8, 1, 0, 2);
            blocks(c, px - 1, py, pz + 9, px + 1, py + 2, pz + 9, 1, 0, 2);
            blocks(c, px, py, pz + 2, px, py, pz + 2, 23, 3, 2);
        }
        if (c.i == 4) {
            ((Inventory) c.world.getBlockEntity(px, py, pz + 2)).setItem(0, new ItemStack(385, 4, 0));
            java.lang.reflect.Field rf = Names.field(net.minecraft.block.entity.DispenserBlockEntity.class, "random");
            rf.setAccessible(true);
            rf.set(c.world.getBlockEntity(px, py, pz + 2), new java.util.Random(7197));
            c.lines.add("dpin i:" + c.i + " i:" + px + " i:" + py + " i:" + (pz + 2) + " l:7197");
            c.lines.add("dset i:" + c.i + " i:" + px + " i:" + py + " i:" + (pz + 2) + " i:0 i:385 i:4 i:0");
            D157.place(c, 95, px + 0.5, py, pz + 5.5, 0.0F);
        }
        if (c.i == 8 || c.i == 30 || c.i == 52) blocks(c, px, py, pz + 1, px, py, pz + 1, 152, 0, 3);
        if (c.i == 20 || c.i == 42) blocks(c, px, py, pz + 1, px, py, pz + 1, 0, 0, 3);
    }
}
