package oracle;

import net.minecraft.block.entity.BlockEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.chunk.storage.AnvilChunkStorage;

/**
 * Variant "bentnbt" (COV3b, block entities of every kind saved and read back): at tick 3 sixteen block entity blocks stand in two
 * rows (z = pz + 3 and pz + 7) in front of the player, each given a tag built by the probe and read by {@code BlockEntity.fromNbt}
 * ({@code setBlockEntity} replaces the empty one the block made): a chest (tagged sword, an out-of-range slot, a custom name), a
 * furnace mid-smelt (burn time 100, cook time 150), a brewing stand mid-brew (brew time 60: the brewing item is not saved, so the
 * first tick resets it), a hopper over a chest (transfer cooldown 3), a dispenser, a dropper, a sign (lines over 15 characters),
 * a skull with an owner, a note block, a jukebox with a disc, a beacon on an iron pyramid with effects, an enchanting table with
 * a name, an ender chest, a comparator with an output signal (a stone beside it at tick 10 makes it recompute), a command block,
 * a daylight detector and two mob spawners (a pig spawner with {@code SpawnData}, a minecart spawner 45 blocks out with {@code SpawnData}).
 * Each tag is recorded with what the block entity writes back ({@code benbt i:tick i:x i:y i:z <tag> <written back>}). The chunks
 * of the area are saved at ticks 4, 60, 100 and 149 ({@code bechunk}) and each saved chunk is also read by
 * {@code AnvilChunkStorage.loadChunk(world, cx, cz, nbt)} (no entities, no scheduled ticks) and written again
 * ({@code bechunk2 i:tick i:cx i:cz <hex>}). The block entities tick (smelting, brewing, hopper transfer, the beacon, spawning) with
 * the player standing by; packets and entities are compared every tick. 150 ticks.
 */
final class ScenarioBentnbt extends CartBase {
    NbtCompound tag(String id, int x, int y, int z) {
        NbtCompound t = new NbtCompound();
        t.putString("id", id);
        t.putInt("x", x);
        t.putInt("y", y);
        t.putInt("z", z);
        return t;
    }

    NbtCompound slot(int slot, ItemStack s) {
        NbtCompound t = new NbtCompound();
        t.putByte("Slot", (byte) slot);
        s.writeNbt(t);
        return t;
    }

    NbtCompound slot(int slot, int id, int count, int damage) {
        return slot(slot, new ItemStack(id, count, damage));
    }

    NbtList list(NbtCompound... e) {
        NbtList l = new NbtList("Items");
        for (NbtCompound c : e) l.addElement(c);
        return l;
    }

    /** The block set (flags 2, recorded), its block entity replaced by the one the tag makes. */
    void install(Ctx c, int x, int y, int z, int id, int meta, NbtCompound t) throws Exception {
        putLate(c, x, y, z, id, meta, 2);
        // (the tag as it is before it is read: reading renames a compound it keeps, such as the spawner's SpawnData)
        String in = bytes(t);
        // (read into the one the block made: a new one set over it would be removed again by the old one's removal from the ticking list,
        // `removeBlockEntityAt` taking the entry at the position, whichever it is)
        BlockEntity be = c.world.getBlockEntity(x, y, z);
        be.readNbt(t);
        NbtCompound out = new NbtCompound();
        be.writeNbt(out);
        c.lines.add("benbt i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " " + in + " " + bytes(out));
    }

    static String bytes(NbtCompound t) throws Exception {
        java.io.ByteArrayOutputStream b = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(b));
        return ServerProbe.hex(b.toByteArray());
    }

    NbtCompound spawnerTag(int x, int y, int z, String entity, NbtCompound data) {
        NbtCompound t = tag("MobSpawner", x, y, z);
        t.putString("EntityId", entity);
        t.putShort("Delay", (short) 20);
        t.putShort("MinSpawnDelay", (short) 40);
        t.putShort("MaxSpawnDelay", (short) 60);
        t.putShort("SpawnCount", (short) 2);
        t.putShort("MaxNearbyEntities", (short) 6);
        t.putShort("RequiredPlayerRange", (short) 16);
        t.putShort("SpawnRange", (short) 4);
        t.put("SpawnData", data);
        return t;
    }

    private static java.lang.reflect.Method writeMethod;

    /** The chunk (cx, cz) saved (no entities, no ticks) as {@code bechunk}, and read back and saved again as {@code bechunk2}. */
    void saveAndReload(Ctx c, int cx, int cz) throws Exception {
        if (writeMethod == null) {
            writeMethod = Names.method(AnvilChunkStorage.class, "writeChunkToNbt", WorldChunk.class, net.minecraft.world.World.class, NbtCompound.class);
        }
        AnvilChunkStorage s = new AnvilChunkStorage(new java.io.File("unused"));
        WorldChunk ch = c.world.getChunkAt(cx, cz);
        NbtCompound root = new NbtCompound();
        NbtCompound level = new NbtCompound();
        root.put("Level", level);
        writeMethod.invoke(s, ch, c.world, level);
        level.put("Entities", new NbtList());
        level.remove("TileTicks");
        c.lines.add("bechunk i:" + c.i + " i:" + cx + " i:" + cz + " " + bytes(root));
        // read back (a chunk made from the tag alone: nothing of the world's changes) and written again
        WorldChunk back = (WorldChunk) Names.method(AnvilChunkStorage.class, "loadChunk", net.minecraft.world.World.class, int.class, int.class, NbtCompound.class).invoke(s, c.world, cx, cz, root);
        NbtCompound root2 = new NbtCompound();
        NbtCompound level2 = new NbtCompound();
        root2.put("Level", level2);
        writeMethod.invoke(s, back, c.world, level2);
        level2.put("Entities", new NbtList());
        level2.remove("TileTicks");
        c.lines.add("bechunk2 i:" + c.i + " i:" + cx + " i:" + cz + " " + bytes(root2));
    }

    void saveArea(Ctx c) throws Exception {
        for (int cx = (px - 12) >> 4; cx <= (px + 46) >> 4; cx++) {
            for (int cz = (pz + 1) >> 4; cz <= (pz + 9) >> 4; cz++) saveAndReload(c, cx, cz);
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            fill(c, px - 12, py, pz + 1, px + 11, py + 6, pz + 9, 0);
            fill(c, px - 12, py - 1, pz + 1, px + 11, py - 1, pz + 9, 1);
            // an iron pyramid (level 1) under the beacon
            fill(c, px - 11, py - 1, pz + 6, px - 9, py - 1, pz + 8, 42);
        }
        if (i == 3) {
            int a = pz + 3, b = pz + 7;
            // row A
            ItemStack sword = new ItemStack(276, 1, 0);
            sword.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[16], 5);
            sword.setName("Blade");
            NbtCompound t = tag("Chest", px - 9, py, a);
            t.put("Items", list(slot(0, sword), slot(5, 4, 64, 0), slot(26, 260, 1, 0), slot(30, 1, 1, 0), slot(-2, 1, 1, 0)));
            t.putString("CustomName", "Boxy");
            install(c, px - 9, py, a, 54, 2, t);

            t = tag("Furnace", px - 7, py, a);
            t.put("Items", list(slot(0, 15, 5, 0), slot(1, 263, 3, 0), slot(2, 265, 2, 0)));
            t.putShort("BurnTime", (short) 100);
            t.putShort("CookTime", (short) 150);
            install(c, px - 7, py, a, 61, 2, t);

            t = tag("Cauldron", px - 5, py, a);
            t.put("Items", list(slot(0, 373, 1, 0), slot(1, 373, 1, 0), slot(3, 372, 1, 0)));
            t.putShort("BrewTime", (short) 60);
            install(c, px - 5, py, a, 117, 0, t);

            t = tag("Chest", px - 3, py, a);
            t.put("Items", list());
            install(c, px - 3, py, a, 54, 2, t);
            t = tag("Hopper", px - 3, py + 1, a);
            t.put("Items", list(slot(0, 1, 5, 0), slot(3, 4, 3, 0), slot(4, 260, 2, 0)));
            t.putInt("TransferCooldown", 3);
            t.putString("CustomName", "Funnel");
            install(c, px - 3, py + 1, a, 154, 0, t);

            t = tag("Trap", px - 1, py, a);
            t.put("Items", list(slot(0, 262, 64, 0), slot(8, 332, 16, 0)));
            install(c, px - 1, py, a, 23, 2, t);
            t = tag("Dropper", px + 1, py, a);
            t.put("Items", list(slot(4, 352, 3, 0)));
            t.putString("CustomName", "Drop");
            install(c, px + 1, py, a, 158, 3, t);

            t = tag("Sign", px + 3, py, a);
            t.putString("Text1", "Line one");
            t.putString("Text2", "");
            t.putString("Text3", "this line is much too long");
            t.putString("Text4", "§4end");
            install(c, px + 3, py, a, 63, 4, t);

            t = tag("Skull", px + 5, py, a);
            t.putByte("SkullType", (byte) 3);
            t.putByte("Rot", (byte) 5);
            t.putString("ExtraType", "Notch");
            install(c, px + 5, py, a, 144, 1, t);

            t = tag("Music", px + 7, py, a);
            t.putByte("note", (byte) 12);
            install(c, px + 7, py, a, 25, 0, t);
            t = tag("RecordPlayer", px + 9, py, a);
            t.put("RecordItem", slot(0, 2257, 1, 0));
            install(c, px + 9, py, a, 84, 0, t);

            // row B
            t = tag("Beacon", px - 10, py, b);
            t.putInt("Levels", 0);
            t.putInt("Primary", 1);
            t.putInt("Secondary", 5);
            install(c, px - 10, py, b, 138, 0, t);

            t = tag("EnchantTable", px - 6, py, b);
            t.putString("CustomName", "Fancy Table");
            install(c, px - 6, py, b, 116, 0, t);
            install(c, px - 4, py, b, 130, 2, tag("EnderChest", px - 4, py, b));

            t = tag("Comparator", px - 2, py, b);
            t.putInt("OutputSignal", 7);
            install(c, px - 2, py, b, 149, 0, t);

            t = tag("Control", px, py, b);
            t.putString("Command", "say hi");
            t.putInt("SuccessCount", 3);
            t.putString("CustomName", "Cmd");
            install(c, px, py, b, 137, 0, t);

            install(c, px + 2, py, b, 151, 0, tag("DLDetector", px + 2, py, b));

            NbtCompound pig = new NbtCompound();
            pig.putFloat("HealF", 4.0F);
            install(c, px + 5, py, b, 52, 0, spawnerTag(px + 5, py, b, "Pig", pig));
            NbtCompound cart = new NbtCompound();
            cart.putInt("Type", 1);
            // (45 blocks out: out of the players's 16, a minecart spawner is not ported; only its tag is read and saved)
            install(c, px + 45, py, b, 52, 0, spawnerTag(px + 45, py, b, "Minecart", cart));
        }
        if (i == 4) {
            net.minecraft.block.entity.BrewingStandBlockEntity b = (net.minecraft.block.entity.BrewingStandBlockEntity) c.world.getBlockEntity(px - 5, py, pz + 3);
            java.lang.reflect.Field f = Names.field(net.minecraft.block.entity.BrewingStandBlockEntity.class, "hasPotion");
            f.setAccessible(true);
            c.lines.add("bedebug i:" + i + " i:" + f.getInt(b) + " i:" + b.findHasPotion() + " i:" + (b.isRemoved() ? 1 : 0));
        }
        if (i >= 4) {
            // the brewing stand's and the furnace's blocks (the state after tick i - 1)
            c.lines.add("bestat i:" + i + " i:" + c.world.getBlockMetadata(px - 5, py, pz + 3) + " i:" + c.world.getBlock(px - 7, py, pz + 3) + " i:" + c.world.getBlockMetadata(px - 7, py, pz + 3) + " i:" + ((net.minecraft.block.entity.BrewingStandBlockEntity) c.world.getBlockEntity(px - 5, py, pz + 3)).getTimer());
        }
        if (i == 4 || i == 60 || i == 100 || i == 149) saveArea(c);
        if (i == 10) putLate(c, px - 2, py, pz + 8, 1, 0, 3);
    }
}
