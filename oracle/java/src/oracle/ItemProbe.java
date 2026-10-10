package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.Writer;
import java.util.Random;

import net.minecraft.block.Block;
import net.minecraft.block.entity.ChestBlockEntity;
import net.minecraft.enchantment.Enchantment;
import net.minecraft.item.Item;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.util.WeightedPicker;
import net.minecraft.world.gen.feature.DungeonFeature;
import net.minecraft.world.gen.structure.LootEntry;

/**
 * Golden data for items, enchantments and loot (suite items), from the original's static registries.
 *
 * item <id> <maxStackSize> <maxDamage> <hasCustomData>        every registered Item.BY_ID entry
 * enchant <index> <id> <minLevel> <maxLevel> <weight>          Enchantment.ALL in order
 * dungeonloot <index> <item> <damage> <min> <max> <weight>     DungeonFeature.LOOT_ENTRIES
 * chest <seed> <nbt> <next>  a fresh ChestBlockEntity (x, y, z 0, no world) after LootEntry.addLoot(random, dungeon
 *                           entries + Item.ENCHANTED_BOOK.createLoot(random), chest, 8) with new Random(seed), as
 *                           DungeonFeature does; the chest's writeNbt as uncompressed NBT (NbtIo.write); next: the
 *                           Random's nextLong() after
 */
final class ItemProbe {

    private final Writer out;

    ItemProbe(Writer out) {
        this.out = out;
    }

    private void rec(String line) throws IOException {
        out.write(line);
        out.write('\n');
    }

    private static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder(b.length * 2);
        for (byte x : b) sb.append(Character.forDigit(x >> 4 & 15, 16)).append(Character.forDigit(x & 15, 16));
        return sb.toString();
    }

    void items() throws Exception {
        Names.init(Block.class);
        for (int id = 0; id < Item.BY_ID.length; id++) {
            Item it = Item.BY_ID[id];
            if (it == null) continue;
            rec("item i:" + id + " i:" + it.getMaxStackSize() + " i:" + it.getMaxDamage() + " z:" + (it.hasCustomData() ? 1 : 0));
        }
        for (int i = 0; i < Enchantment.ALL.length; i++) {
            Enchantment e = Enchantment.ALL[i];
            rec("enchant i:" + i + " i:" + e.id + " i:" + e.getMinLevel() + " i:" + e.getMaxLevel() + " i:" + e.getType());
        }
        LootEntry[] loot = (LootEntry[]) Names.field(DungeonFeature.class, "LOOT_ENTRIES").get(null);
        for (int i = 0; i < loot.length; i++) {
            net.minecraft.item.ItemStack s = (net.minecraft.item.ItemStack) Names.field(LootEntry.class, "item").get(loot[i]);
            int min = Names.field(LootEntry.class, "minItemChance").getInt(loot[i]);
            int max = Names.field(LootEntry.class, "maxItemChance").getInt(loot[i]);
            rec("dungeonloot i:" + i + " i:" + s.id + " i:" + s.getMetadata() + " i:" + min + " i:" + max + " i:"
                    + Names.field(WeightedPicker.Entry.class, "weight").getInt(loot[i]));
        }
        Random seeds = new Random(77L);
        for (int k = 0; k < 400; k++) {
            long seed = seeds.nextLong();
            Random r = new Random(seed);
            LootEntry[] entries = LootEntry.addAll(loot, Item.ENCHANTED_BOOK.createLoot(r));
            ChestBlockEntity chest = new ChestBlockEntity();
            LootEntry.addLoot(r, entries, chest, 8);
            NbtCompound nbt = new NbtCompound();
            chest.writeNbt(nbt);
            ByteArrayOutputStream bo = new ByteArrayOutputStream();
            NbtIo.write(nbt, new DataOutputStream(bo));
            rec("chest l:" + seed + " x:" + hex(bo.toByteArray()) + " l:" + r.nextLong());
        }
    }
}
