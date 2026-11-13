package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "falltile" (parity audit parity-read-blocks, suspect 1): falling blocks of any block id, made from save data the way
 * {@code /summon FallingSand {TileID:..,Data:..,Time:..,TileEntityData:..}} makes them. The landing of {@code FallingBlockEntity.tick}:
 * the block placed with its metadata when {@code canPlace(block, .., 1)} (the block's own {@code canBePlaced}) and nothing to fall
 * through, {@code TileEntityData} merged into a placed block entity, and else the item dropped with {@code getDropItemMetadata(metadata)}.
 * A stone-floor stage; at 6 fourteen blocks fall 6 blocks, each at its own x (2 apart), z = pz + 4: stone; red wool (Data 14);
 * red wool onto a slab (does not place: drops wool of damage 14); a cactus onto stone (cannot be placed: drops); a torch; stained clay
 * (11) onto a slab; a chest with items in TileEntityData; a log (Data 9) onto a slab (drops damage 1); a cactus onto sand (placed); a
 * dragon egg; the locked chest (95); stone with TileEntityData (ignored); lapis ore onto a slab (drops damage 4); quartz block (Data 4)
 * onto a slab (drops damage 2). {@code exent i:tick i:idx i:add hex-in hex-saved-again} as in "exoticnbt". 90 ticks.
 */
final class ScenarioFalltile extends Scenario {
    int px, py, pz, idx;

    static byte[] bytes(NbtCompound n) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        return bo.toByteArray();
    }

    void exent(Ctx c, NbtCompound nb) throws Exception {
        nb.putLong("UUIDMost", 0L);
        nb.putLong("UUIDLeast", 0L);
        byte[] in = bytes(nb);
        Entity e = Entities.create(nb, c.world);
        if (e == null) throw new IllegalStateException("no entity from " + nb);
        NbtCompound back = new NbtCompound();
        if (!e.writeNbt(back)) throw new IllegalStateException("not saved");
        back.putLong("UUIDMost", 0L);
        back.putLong("UUIDLeast", 0L);
        int id = idx++;
        c.lines.add("exent i:" + c.i + " i:" + id + " i:1 " + ServerProbe.hex(in) + " " + ServerProbe.hex(bytes(back)));
        c.world.addEntity(e);
    }

    /** One falling block at the column {@code k}. */
    void fall(Ctx c, int k, int block, int data, NbtCompound tileData) throws Exception {
        NbtCompound s = new NbtCompound();
        new net.minecraft.entity.FallingBlockEntity(c.world, px + 2 * k + 0.5, py + 6.0, pz + 4.5, 12).writeNbt(s);
        s.putByte("Tile", (byte) block);
        s.putInt("TileID", block);
        s.putByte("Data", (byte) data);
        s.putByte("Time", (byte) 5);
        if (tileData != null) s.putCompound("TileEntityData", tileData);
        exent(c, s);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 2, py, pz - 6, px + 30, py + 12, pz + 12, 0, 0);
            PotionUtil.fill(c, px - 2, py - 1, pz - 6, px + 30, py - 1, pz + 12, 1, 0);
            // slabs under columns 2, 5, 7, 10, 11 (the entity rests on top of the slab: its cell holds the slab); sand under column 8
            int[] slabs = {2, 5, 7, 12, 13};
            for (int k : slabs) PotionUtil.fill(c, px + 2 * k, py, pz + 4, px + 2 * k, py, pz + 4, 44, 0);
            PotionUtil.fill(c, px + 16, py, pz + 4, px + 16, py, pz + 4, 12, 0);
        }
        if (i == 6) {
            NbtCompound chestData = new NbtCompound();
            chestData.putString("id", "Chest");
            NbtList items = new NbtList();
            NbtCompound it = new NbtCompound();
            it.putByte("Slot", (byte) 3);
            it.putShort("id", (short) 276);
            it.putByte("Count", (byte) 1);
            it.putShort("Damage", (short) 5);
            items.addElement(it);
            chestData.put("Items", items);
            NbtCompound junk = new NbtCompound();
            junk.putString("id", "Chest");
            junk.putInt("x", 7);
            junk.putInt("y", 7);
            junk.putInt("z", 7);
            fall(c, 0, 1, 0, null);
            fall(c, 1, 35, 14, null);
            fall(c, 2, 35, 14, null);
            fall(c, 3, 81, 0, null);
            fall(c, 4, 50, 5, null);
            fall(c, 5, 159, 11, null);
            fall(c, 6, 54, 2, chestData);
            fall(c, 7, 17, 9, null);
            fall(c, 8, 81, 0, null);
            fall(c, 9, 122, 0, null);
            fall(c, 10, 95, 0, null);
            fall(c, 11, 1, 0, junk);
            fall(c, 12, 21, 0, null);
            fall(c, 13, 155, 4, null);
        }
    }
}
