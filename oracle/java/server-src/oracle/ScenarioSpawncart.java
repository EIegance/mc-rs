package oracle;

import net.minecraft.block.entity.MobSpawnerBlockEntity;
import net.minecraft.entity.vehicle.SpawnerMinecartEntity;
import net.minecraft.nbt.NbtCompound;

/**
 * Variant "spawncart" (COV4): spawner minecarts (SpawnerMinecartEntity: its own MobSpawner, ticked after the cart's
 * MinecartEntity.tick, at the cart's floored position) of three mob types within 16 blocks of a creative player: a zombie
 * cart on the floor, a skeleton cart on a rail, a pig cart on a rail moving east at 0.2 a tick (its spawns move with it). A
 * spawner block by the player whose SpawnData is a chest minecart spawns chest minecarts. Delays 40 to 60, two or three
 * spawns a time, at most 6 or 8 nearby. Every cart's spawner tag is read at tick 3 (recorded before the read). The carts are
 * saved and read back at 200 (every cart written, removed and made again from its NBT) and their chunks recorded at 200 and
 * 400. 400 ticks.
 */
final class ScenarioSpawncart extends CartBase {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        // the suite's creative mode (the server's default game mode, read by the test before the first login)
        if (i == 1) c.lines.add("gmprop i:" + c.server.getDefaultGameMode().getId());
        if (i == 2) {
            stage(c);
            // (the rails first: the stage driver replays the block sets before the box sets, so the wall at px+1 wins over the rail there)
            for (int x = px - 6; x <= px + 6; x++) put(c, x, py, pz + 2, 66, 0);
            // the monsters spawn only in the dark (MonsterEntity.canSpawn: the light level), the pig only on grass in the light
            // (AnimalEntity): a grass floor, a stone room over the west part (x px-8..px+1, with a wall at px+1) and open sky east
            box(c, px - 8, py - 1, pz - 4, px + 8, py - 1, pz + 9, 2);
            box(c, px - 8, py, pz - 4, px - 8, py + 2, pz + 9, 1);
            box(c, px + 1, py, pz - 4, px + 1, py + 2, pz + 9, 1);
            box(c, px - 8, py, pz - 4, px + 1, py + 2, pz - 4, 1);
            box(c, px - 8, py, pz + 9, px + 1, py + 2, pz + 9, 1);
            box(c, px - 8, py + 3, pz - 4, px + 1, py + 3, pz + 9, 1);
        }
        if (i == 3) {
            cart(c, 4, px - 4.5, py, pz - 2.5);
            spawnerCart(c, 0, tag("Zombie", 40, 60, 3, 8, 4));
            cart(c, 4, px - 2.5, py, pz + 2.5);
            spawnerCart(c, 1, tag("Skeleton", 40, 60, 3, 8, 4));
            cart(c, 4, px + 4.5, py, pz + 2.5);
            spawnerCart(c, 2, tag("Pig", 40, 60, 3, 8, 4));
            blockSpawner(c, px + 5, py, pz - 3);
        }
        if (i == 4) velocity(c, carts.get(2).networkId, 0.2, 0.0, 0.0);
        if (i == 200) {
            saveAll(c);
            reloadAll(c);
        }
        if (i == 400) saveAll(c);
    }

    /** A box of blocks (flags 2, meta 0): {@code spwfill i:tick x0 y0 z0 x1 y1 z1 i:id i:meta}. */
    void box(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("spwfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:0");
    }

    /** A spawner tag with one mob type (the cart's, or a block's): delay 20, the timings, the counts and the range. */
    static NbtCompound tag(String type, int min, int max, int count, int nearby, int range) {
        NbtCompound t = new NbtCompound();
        t.putString("EntityId", type);
        t.putShort("Delay", (short) 20);
        t.putShort("MinSpawnDelay", (short) min);
        t.putShort("MaxSpawnDelay", (short) max);
        t.putShort("SpawnCount", (short) count);
        t.putShort("MaxNearbyEntities", (short) nearby);
        t.putShort("RequiredPlayerRange", (short) 16);
        t.putShort("SpawnRange", (short) range);
        return t;
    }

    /** A spawner cart's spawner read from a tag, the tag recorded first: {@code cartsp i:tick i:cart hex(tag)}. */
    void spawnerCart(Ctx c, int cart, NbtCompound t) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("cartsp i:" + c.i + " i:" + cart + " " + ServerProbe.hex(bo.toByteArray()));
        java.lang.reflect.Field f = Names.field(SpawnerMinecartEntity.class, "spawner");
        f.setAccessible(true);
        ((net.minecraft.block.spawner.MobSpawner) f.get(carts.get(cart))).readNbt(t);
    }

    /**
     * A spawner block (set through {@code cartput}) whose SpawnData is a chest minecart: its block entity written, given the
     * tag and read back, as ScenarioSpawnernbt does. {@code spawnernbt i:tick i:x i:y i:z hex(tag)}.
     */
    void blockSpawner(Ctx c, int x, int y, int z) throws Exception {
        cartPut(c, x, y, z, 52, 0, 2);
        MobSpawnerBlockEntity te = (MobSpawnerBlockEntity) c.world.getBlockEntity(x, y, z);
        NbtCompound t = new NbtCompound();
        te.writeNbt(t);
        t.putString("EntityId", "Minecart");
        t.putShort("Delay", (short) 20);
        t.putShort("MinSpawnDelay", (short) 40);
        t.putShort("MaxSpawnDelay", (short) 60);
        t.putShort("SpawnCount", (short) 2);
        t.putShort("MaxNearbyEntities", (short) 6);
        t.putShort("RequiredPlayerRange", (short) 16);
        t.putShort("SpawnRange", (short) 4);
        NbtCompound sd = new NbtCompound();
        sd.putInt("Type", 1);
        t.put("SpawnData", sd);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("spawnernbt i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " " + ServerProbe.hex(bo.toByteArray()));
        te.readNbt(t);
    }
}
