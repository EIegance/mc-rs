package oracle;

import net.minecraft.inventory.Inventory;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "contags" (D196): stacks with tags scatter when their container is broken ({@code onRemoved} of the chest, furnace,
 * dispenser and hopper blocks copy the stack's tag to every piece they throw; the brewing stand's does not), and a player skull
 * keeps its owner when it is broken ({@code SkullBlock.onRemoved}: the dropped item has {@code SkullOwner}). At 2 a stage is
 * cleared and a row at z + 2 holds a chest, a furnace, a dispenser, a hopper and a brewing stand, then a skull of
 * {@code Notch} and a player skull without an owner; at 4 each container gets an enchanted diamond sword in slot 0 and a stack of
 * 40 cobblestone (2 glass bottles for the brewing stand) named "Rocks" in slot 1 ({@code cset}, {@code csetname}). From 10 every
 * two ticks one of the blocks is removed by the probe (flags 2: {@code onRemoved} runs all the same) and drops its contents with
 * the container block's own Random (pinned by the oracle). Records: {@code cset i:tick i:x i:y i:z i:slot i:id i:count i:damage
 * i:n (i:ench i:level){n}}, {@code csetname i:tick i:x i:y i:z i:slot u:name}, {@code skull i:tick i:x i:y i:z i:type [u:owner]},
 * {@code putlate} (as in {@link ScenarioFarmland}). {@code Item.random} is pinned at tick 1. A second player joins at 40.
 */
final class ScenarioContags extends StageMode {
    void cset(Ctx c, int x, int z, int slot, int id, int count, int damage, int... ench) {
        ItemStack s = new ItemStack(id, count, damage);
        StringBuilder sb = new StringBuilder("cset i:" + c.i + " i:" + x + " i:" + py + " i:" + z + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:" + ench.length / 2);
        for (int k = 0; k < ench.length; k += 2) {
            s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[ench[k]], ench[k + 1]);
            sb.append(" i:").append(ench[k]).append(" i:").append(ench[k + 1]);
        }
        ((Inventory) c.world.getBlockEntity(x, py, z)).setItem(slot, s);
        c.lines.add(sb.toString());
    }

    void csetname(Ctx c, int x, int z, int slot, String name) {
        Inventory inv = (Inventory) c.world.getBlockEntity(x, py, z);
        inv.getItem(slot).setName(name);
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < name.length(); k++) u.append(String.format("%04x", (int) name.charAt(k)));
        c.lines.add("csetname i:" + c.i + " i:" + x + " i:" + py + " i:" + z + " i:" + slot + " " + u);
    }

    void skull(Ctx c, int x, int z, int type, String owner) {
        c.world.setBlockWithMetadata(x, py, z, 144, 1, 2);
        net.minecraft.block.entity.SkullBlockEntity sk = (net.minecraft.block.entity.SkullBlockEntity) c.world.getBlockEntity(x, py, z);
        sk.setSkullType(type, owner);
        StringBuilder sb = new StringBuilder("skull i:" + c.i + " i:" + x + " i:" + py + " i:" + z + " i:" + type);
        if (owner != null && !owner.isEmpty()) {
            sb.append(" u:");
            for (int k = 0; k < owner.length(); k++) sb.append(String.format("%04x", (int) owner.charAt(k)));
        }
        c.lines.add(sb.toString());
    }

    void remove(Ctx c, int x, int z) {
        c.world.setBlockWithMetadata(x, py, z, 0, 0, 2);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + py + " i:" + z + " i:0 i:0");
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) {
            PotionUtil.pinItemRandom(c, 196);
            // the brewing stand block's own Random is not among the container blocks the probe pins (6000 + the block id)
            net.minecraft.block.Block blk = net.minecraft.block.Block.BY_ID[117];
            java.lang.reflect.Field rf = null;
            for (java.lang.reflect.Field f : blk.getClass().getDeclaredFields()) {
                if (f.getType() == java.util.Random.class && !java.lang.reflect.Modifier.isStatic(f.getModifiers())) rf = f;
            }
            rf.setAccessible(true);
            ((java.util.Random) rf.get(blk)).setSeed(6000 + 117);
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            put(c, px - 3, py, pz + 2, 54, 2);
            put(c, px - 2, py, pz + 2, 61, 2);
            put(c, px - 1, py, pz + 2, 23, 2);
            put(c, px, py, pz + 2, 154, 0);
            put(c, px + 1, py, pz + 2, 117, 0);
        }
        if (c.i == 4) {
            int z = pz + 2;
            for (int k = -3; k <= 1; k++) {
                int x = px + k;
                if (k == 1) {
                    cset(c, x, z, 0, 374, 2, 0, 34, 2);
                    csetname(c, x, z, 0, "Vial");
                    cset(c, x, z, 1, 374, 2, 0);
                    csetname(c, x, z, 1, "Rocks");
                } else {
                    cset(c, x, z, 0, 276, 1, 5, 16, 5, 34, 3);
                    cset(c, x, z, 1, 4, 40, 0);
                    csetname(c, x, z, 1, "Rocks");
                }
            }
            skull(c, px + 2, z, 3, "Notch");
            skull(c, px + 3, z, 3, "");
        }
        // the blocks go, two ticks apart: chest, furnace, dispenser, hopper, brewing stand, the two skulls
        int[] xs = {px - 3, px - 2, px - 1, px, px + 1, px + 2, px + 3};
        for (int k = 0; k < xs.length; k++) {
            if (c.i == 10 + 4 * k) remove(c, xs[k], pz + 2);
        }
    }
}
