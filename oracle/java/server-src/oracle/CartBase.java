package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;

/**
 * The shared part of the minecart-variant scenarios (cartfur, carttnt, carttnt2, carthop, cartmenu: D230), on top of
 * {@link StageMode}. Minecarts of any variant are made by the probe ({@code cart i:tick i:variant d:x d:y d:z}, replayed by
 * {@code stage/carts.rs}) or placed by the client's minecart items; their slots ({@code cartitem}), names
 * ({@code cartname}, {@code cartcname}), the furnace cart's fuel ({@code cartfuel}), item entities ({@code cartitemat}) and
 * saves ({@code cartchunk}, {@code cartreloadall}) are recorded in the formats of {@code ScenarioCartchest} plus the
 * ones documented at each helper.
 */
abstract class CartBase extends StageMode {
    final java.util.List<Entity> carts = new java.util.ArrayList<Entity>();
    private static java.lang.reflect.Method writeMethod;

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String units(String name) {
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < name.length(); k++) u.append(String.format("%04x", (int) name.charAt(k)));
        return u.toString();
    }

    /** A block set at any tick, recorded as {@code putlate i:tick i:x i:y i:z i:id i:meta i:flags}. */
    void putLate(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    /** A block's metadata set at any tick with {@code setBlockMetadata} (no remove / add of the block): {@code cartmeta i:tick i:x i:y i:z i:meta i:flags}. */
    void metaLate(Ctx c, int x, int y, int z, int meta, int flags) {
        c.world.setBlockMetadata(x, y, z, meta, flags);
        c.lines.add("cartmeta i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + meta + " i:" + flags);
    }

    /**
     * A block set at any tick, replayed in file order with {@code cartmeta} (unlike {@code putlate}, which the stage driver replays
     * before the minecart records of the tick): {@code cartput i:tick i:x i:y i:z i:id i:meta i:flags}.
     */
    void cartPut(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("cartput i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    /** A redstone block (flags 3: the rails around update and take its power), at tick {@code c.i}. */
    void power(Ctx c, int x, int y, int z) {
        putLate(c, x, y, z, 152, 0, 3);
    }

    /** A minecart of the variant made by the probe: {@code cart i:tick i:variant d:x d:y d:z}. */
    Entity cart(Ctx c, int variant, double x, double y, double z) {
        Entity e = net.minecraft.entity.vehicle.MinecartEntity.create(c.world, x, y, z, variant);
        c.world.addEntity(e);
        carts.add(e);
        c.lines.add("cart i:" + c.i + " i:" + variant + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z));
        return e;
    }

    /** A stack in an inventory minecart made by the probe: {@code cartitem i:tick i:cart i:slot i:id i:count i:damage i:n ..}. */
    void item(Ctx c, int cart, int slot, int id, int count, int damage, int... ench) {
        ItemStack s = new ItemStack(id, count, damage);
        StringBuilder sb = new StringBuilder("cartitem i:" + c.i + " i:" + cart + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:" + ench.length / 2);
        for (int k = 0; k < ench.length; k += 2) {
            s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[ench[k]], ench[k + 1]);
            sb.append(" i:").append(ench[k]).append(" i:").append(ench[k + 1]);
        }
        ((net.minecraft.inventory.Inventory) carts.get(cart)).setItem(slot, s);
        c.lines.add(sb.toString());
    }

    /** The stack in a slot of an inventory minecart named: {@code cartname i:tick i:cart i:slot u:name}. */
    void named(Ctx c, int cart, int slot, String name) {
        ((net.minecraft.inventory.Inventory) carts.get(cart)).getItem(slot).setName(name);
        c.lines.add("cartname i:" + c.i + " i:" + cart + " i:" + slot + " " + units(name));
    }

    /** A minecart's custom name: {@code cartcname i:tick i:cart u:name}. */
    void cartName(Ctx c, int cart, String name) {
        ((net.minecraft.entity.vehicle.MinecartEntity) carts.get(cart)).setCustomName(name);
        c.lines.add("cartcname i:" + c.i + " i:" + cart + " " + units(name));
    }

    /** A named stack given to the player: {@code givenamed} (replayed by the stage driver). */
    void giveNamed(Ctx c, int slot, int id, int count, String name) {
        ItemStack s = new ItemStack(id, count, 0);
        s.setName(name);
        c.p.inventory.items[slot] = s;
        c.lines.add("givenamed i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:0 " + units(name));
    }

    /** A furnace cart's fuel and push set: {@code cartfuel i:tick i:networkId i:fuel d:pushX d:pushZ}. */
    void fuel(Ctx c, int networkId, int fuel, double pushX, double pushZ) throws Exception {
        Entity e = entity(c, networkId);
        java.lang.reflect.Field f = Names.field(net.minecraft.entity.vehicle.FurnaceMinecartEntity.class, "fuel");
        f.setAccessible(true);
        f.setInt(e, fuel);
        ((net.minecraft.entity.vehicle.FurnaceMinecartEntity) e).pushX = pushX;
        ((net.minecraft.entity.vehicle.FurnaceMinecartEntity) e).pushZ = pushZ;
        c.lines.add("cartfuel i:" + c.i + " i:" + networkId + " i:" + fuel + " d:" + hex(pushX) + " d:" + hex(pushZ));
    }

    /**
     * A stack (named when {@code name} is not null) in slot 0 of the dispenser at (x, y, z) and its Random pinned to a seed:
     * {@code dpin i:tick i:x i:y i:z l:seed}, {@code cset i:tick i:x i:y i:z i:slot i:id i:count i:damage i:0}, {@code csetname}.
     */
    void dispenserItem(Ctx c, int x, int y, int z, int id, int count, String name, long seed) throws Exception {
        net.minecraft.inventory.Inventory inv = (net.minecraft.inventory.Inventory) c.world.getBlockEntity(x, y, z);
        inv.setItem(0, new ItemStack(id, count, 0));
        java.lang.reflect.Field rf = Names.field(net.minecraft.block.entity.DispenserBlockEntity.class, "random");
        rf.setAccessible(true);
        rf.set(c.world.getBlockEntity(x, y, z), new java.util.Random(seed));
        c.lines.add("dpin i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " l:" + seed);
        c.lines.add("cset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:0 i:" + id + " i:" + count + " i:0 i:0");
        if (name != null) {
            inv.getItem(0).setName(name);
            c.lines.add("csetname i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:0 " + units(name));
        }
    }

    /** A stack in a chest: {@code chestset i:tick i:x i:y i:z i:slot i:id i:count i:meta}. */
    void chestItem(Ctx c, int x, int y, int z, int slot, int id, int count, int meta) {
        ((net.minecraft.inventory.Inventory) c.world.getBlockEntity(x, y, z)).setItem(slot, new ItemStack(id, count, meta));
        c.lines.add("chestset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " i:" + id + " i:" + count + " i:" + meta);
    }

    /** A minecart's velocity set: {@code cartvel i:tick i:networkId d:vx d:vy d:vz}. */
    void velocity(Ctx c, int networkId, double vx, double vy, double vz) {
        Entity e = entity(c, networkId);
        e.velocityX = vx;
        e.velocityY = vy;
        e.velocityZ = vz;
        c.lines.add("cartvel i:" + c.i + " i:" + networkId + " d:" + hex(vx) + " d:" + hex(vy) + " d:" + hex(vz));
    }

    /** The network id of the last minecart of the world's entity list (-1: none). */
    int lastCartId(Ctx c) {
        int id = -1;
        for (Object o : c.world.entities) {
            if (o instanceof net.minecraft.entity.vehicle.MinecartEntity && !((Entity) o).removed) id = ((Entity) o).networkId;
        }
        return id;
    }

    /** An item entity: {@code cartitemat i:tick d:x d:y d:z i:id i:count i:meta}. */
    void itemAt(Ctx c, double x, double y, double z, int id, int count, int meta) {
        c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, x, y, z, new ItemStack(id, count, meta)));
        c.lines.add("cartitemat i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + id + " i:" + count + " i:" + meta);
    }

    /** The network id of the k-th minecart of the world's entity list (-1: none). */
    int cartId(Ctx c, int k) {
        int n = 0;
        for (Object o : c.world.entities) {
            if (o instanceof net.minecraft.entity.vehicle.MinecartEntity && n++ == k) return ((Entity) o).networkId;
        }
        return -1;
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

    /** Every minecart of the world written, removed and made again from its NBT: {@code cartreloadall i:tick}. */
    void reloadAll(Ctx c) {
        java.util.List<Entity> all = new java.util.ArrayList<Entity>();
        for (Object o : c.world.entities) {
            if (o instanceof net.minecraft.entity.vehicle.MinecartEntity && !((Entity) o).removed) all.add((Entity) o);
        }
        for (Entity old : all) {
            NbtCompound n = new NbtCompound();
            old.writeNbtIfNotMount(n);
            EntityNbtProbe.zeroUuids(n);
            old.removed = true;
            Entity fresh = Entities.create(n, c.world);
            c.world.addEntity(fresh);
        }
        c.lines.add("cartreloadall i:" + c.i);
    }

    /** The chunks that hold the stage's rails (x px-8..px+8, z pz-4..pz+9). */
    void saveAll(Ctx c) throws Exception {
        for (int cx = (px - 8) >> 4; cx <= (px + 8) >> 4; cx++) {
            for (int cz = (pz - 4) >> 4; cz <= (pz + 9) >> 4; cz++) saveCartChunk(c, cx, cz);
        }
    }

    /** A click in the open menu; modes 0 and 1 carry the stack the client sees in the slot. */
    void menuClick(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(c.p.menu.networkId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void menuClose(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(c.p.menu.networkId));
    }

    /** The stage: stone floor and cleared air px-8..px+8 by pz-4..pz+9 (the rails are the scenario's). */
    void stage(Ctx c) {
        px = net.minecraft.util.math.MathHelper.floor(c.p.x);
        py = net.minecraft.util.math.MathHelper.floor(c.p.y);
        pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
        fill(c, px - 8, py, pz - 4, px + 8, py + 6, pz + 9, 0);
        fill(c, px - 8, py - 1, pz - 4, px + 8, py - 1, pz + 9, 1);
    }
}
