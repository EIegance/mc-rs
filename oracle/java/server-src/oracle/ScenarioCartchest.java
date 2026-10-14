package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "cartchest" (D194): chest minecarts with loot are saved with their chunk, reloaded from that save and saved again.
 * At 2 a stone stage is cleared and three minecarts are put on it in a row: a chest minecart with loot (an enchanted iron
 * pickaxe, a bow with two enchantments, cobblestone, lapis, a potion, a map, a named stack of bread, diamonds in the last
 * slot), an empty chest minecart and a rideable one ({@code cart}, {@code cartitem}, {@code cartname} records). At 6 the
 * chunks that hold them are recorded as the server saves them ({@code AnvilChunkStorage.writeChunkToNbt}), with the minecarts
 * as the only entities and their random UUIDs zeroed ({@code cartchunk i:tick i:cx i:cz <hex>}). At 8 each minecart is
 * written, marked removed and made again from its NBT as a loaded chunk would ({@code cartreload i:tick}); at 12 and 40 the
 * chunks are recorded again. 44 ticks; a second player joins at 40.
 */
final class ScenarioCartchest extends StageMode {
    final java.util.List<Entity> carts = new java.util.ArrayList<Entity>();
    private static java.lang.reflect.Method writeMethod;

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void cart(Ctx c, int variant, double x, double y, double z) {
        Entity e;
        if (variant == 1) e = new net.minecraft.entity.vehicle.ChestMinecartEntity(c.world, x, y, z);
        else e = new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, x, y, z);
        c.world.addEntity(e);
        carts.add(e);
        c.lines.add("cart i:" + c.i + " i:" + variant + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z));
    }

    void item(Ctx c, int cart, int slot, int id, int count, int damage, int... ench) {
        ItemStack s = new ItemStack(id, count, damage);
        StringBuilder sb = new StringBuilder("cartitem i:" + c.i + " i:" + cart + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:" + ench.length / 2);
        for (int k = 0; k < ench.length; k += 2) {
            s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[ench[k]], ench[k + 1]);
            sb.append(" i:").append(ench[k]).append(" i:").append(ench[k + 1]);
        }
        ((net.minecraft.entity.vehicle.ChestMinecartEntity) carts.get(cart)).setItem(slot, s);
        c.lines.add(sb.toString());
    }

    void named(Ctx c, int cart, int slot, String name) {
        ItemStack s = ((net.minecraft.entity.vehicle.ChestMinecartEntity) carts.get(cart)).getItem(slot);
        s.setName(name);
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < name.length(); k++) u.append(String.format("%04x", (int) name.charAt(k)));
        c.lines.add("cartname i:" + c.i + " i:" + cart + " i:" + slot + " " + u);
    }

    /** The chunk (cx, cz) as the server saves it, with the minecarts as the only entities and zeroed UUIDs. */
    void saveCartChunk(Ctx c, int cx, int cz) throws Exception {
        net.minecraft.world.chunk.WorldChunk ch = c.world.getChunkAt(cx, cz);
        NbtCompound root = new NbtCompound();
        NbtCompound level = new NbtCompound();
        root.put("Level", level);
        if (writeMethod == null) {
            writeMethod = Names.method(net.minecraft.world.chunk.storage.AnvilChunkStorage.class, "writeChunkToNbt", net.minecraft.world.chunk.WorldChunk.class, net.minecraft.world.World.class, NbtCompound.class);
        }
        writeMethod.invoke(new net.minecraft.world.chunk.storage.AnvilChunkStorage(new java.io.File("unused")), ch, c.world, level);
        NbtList all = level.getList("Entities");
        NbtList kept = new NbtList();
        for (int k = 0; k < all.size(); k++) {
            NbtCompound e = (NbtCompound) all.get(k);
            if (e.getString("id").startsWith("Minecart")) {
                EntityNbtProbe.zeroUuids(e);
                kept.addElement(e);
            }
        }
        level.put("Entities", kept);
        java.io.ByteArrayOutputStream b = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(root, new java.io.DataOutputStream(b));
        c.lines.add("cartchunk i:" + c.i + " i:" + cx + " i:" + cz + " " + ServerProbe.hex(b.toByteArray()));
    }

    void saveAll(Ctx c) throws Exception {
        for (int cx = (px - 3) >> 4; cx <= (px + 3) >> 4; cx++) {
            for (int cz = (pz + 2) >> 4; cz <= (pz + 3) >> 4; cz++) saveCartChunk(c, cx, cz);
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 194);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            cart(c, 1, px - 2.5, py, pz + 2.5);
            cart(c, 1, px + 0.5, py, pz + 2.5);
            cart(c, 0, px + 2.5, py, pz + 2.5);
            item(c, 0, 0, 257, 1, 30, 32, 3);
            item(c, 0, 3, 261, 1, 10, 48, 5, 34, 2);
            item(c, 0, 5, 4, 64, 0);
            item(c, 0, 9, 351, 7, 4);
            item(c, 0, 13, 373, 1, 8197);
            item(c, 0, 17, 358, 1, 3);
            item(c, 0, 20, 297, 17, 0);
            named(c, 0, 20, "Rations");
            item(c, 0, 26, 264, 3, 0);
        }
        if (c.i == 6 || c.i == 12 || c.i == 40) saveAll(c);
        if (c.i == 8) {
            for (int k = 0; k < carts.size(); k++) {
                Entity old = carts.get(k);
                NbtCompound n = new NbtCompound();
                old.writeNbtIfNotMount(n);
                EntityNbtProbe.zeroUuids(n);
                old.removed = true;
                Entity fresh = Entities.create(n, c.world);
                c.world.addEntity(fresh);
                carts.set(k, fresh);
            }
            c.lines.add("cartreload i:8");
        }
    }
}
