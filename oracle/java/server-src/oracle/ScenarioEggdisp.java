package oracle;

import net.minecraft.inventory.Inventory;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "eggdisp" (D196): a dispenser throws out a spawn egg with a display name (Bootstrap's spawn egg behaviour:
 * {@code spawnEntity}, then {@code setCustomName(getHoverName())} when the stack has a custom name). A dispenser facing south at
 * z + 2 holds two pig eggs named "Dispo" (the only stack: its random slot choice is {@code nextInt(1)} whatever the seed);
 * a redstone block put next to it at 8 and 30 (and removed at 20) powers it twice: a pig appears in front of it each time,
 * named after it is added. Records: {@code cset}, {@code csetname} (as in {@link ScenarioContags}), {@code putlate}.
 * {@code Item.random} is pinned at tick 1. A second player joins at 40.
 */
final class ScenarioEggdisp extends StageMode {
    void putLate(Ctx c, int x, int y, int z, int id) {
        c.world.setBlockWithMetadata(x, y, z, id, 0, 3);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:0 i:3");
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 196);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            put(c, px, py, pz + 2, 23, 3);
        }
        if (c.i == 4) {
            ItemStack s = new ItemStack(383, 2, 90);
            s.setName("Dispo");
            ((Inventory) c.world.getBlockEntity(px, py, pz + 2)).setItem(0, s);
            java.lang.reflect.Field rf = Names.field(net.minecraft.block.entity.DispenserBlockEntity.class, "random");
            rf.setAccessible(true);
            rf.set(c.world.getBlockEntity(px, py, pz + 2), new java.util.Random(7196));
            c.lines.add("dpin i:" + c.i + " i:" + px + " i:" + py + " i:" + (pz + 2) + " l:7196");
            c.lines.add("cset i:" + c.i + " i:" + px + " i:" + py + " i:" + (pz + 2) + " i:0 i:383 i:2 i:90 i:0");
            StringBuilder u = new StringBuilder("u:");
            for (int k = 0; k < "Dispo".length(); k++) u.append(String.format("%04x", (int) "Dispo".charAt(k)));
            c.lines.add("csetname i:" + c.i + " i:" + px + " i:" + py + " i:" + (pz + 2) + " i:0 " + u);
        }
        if (c.i == 8 || c.i == 30) putLate(c, px, py, pz + 1, 152);
        if (c.i == 20) putLate(c, px, py, pz + 1, 0);
    }
}
