package oracle;

import net.minecraft.block.entity.MobSpawnerBlockEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "spawnernbt" (D172): a mob spawner with {@code SpawnPotentials}. Normal difficulty, a sealed dark stone room (13 x 4 x 13)
 * round the player (Resistance V, an iron sword). The spawner (set through {@code readNbt}; the whole written tag is recorded
 * as {@code wspawnernbt i:tick i:x i:y i:z x:<tag>}) starts as a zombie spawner and holds three weighted entries: a baby
 * zombie with 6 health (weight 3), a skeleton with 10 (weight 1), a spider with 3 (weight 2). The first spawn uses the plain
 * type ({@code initialize(null)}), every one after the entry picked by {@code delay()} (the entity's NBT with the entry's
 * properties over it, read back: no {@code initialize}). Delays 40 to 60, three mobs a time, at most 8 nearby. The player hits
 * the nearest mob within reach from 60 on. 500 ticks.
 */
final class ScenarioSpawnernbt extends Scenario {
    int px, py, pz;

    void before(Ctx c) throws Exception {
        standStill(c);
        // the end: every mob saved, read back and saved again
        if (c.i == 500) D157.dumpNbt(c, 879, net.minecraft.entity.living.mob.monster.ZombieEntity.class, net.minecraft.entity.living.mob.monster.SkeletonEntity.class, net.minecraft.entity.living.mob.monster.SpiderEntity.class);
        if (c.i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 7, py - 1, pz - 7, px + 7, py + 4, pz + 7, 1, 0);
            D172.fill(c, px - 6, py, pz - 6, px + 6, py + 3, pz + 6, 0, 0);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
        }
        if (c.i == 3) spawner(c, px + 5, py, pz + 5);
        if (c.i >= 60 && c.i % 9 == 0) {
            D172.hitNearest(this, c, net.minecraft.entity.living.mob.MobEntity.class, 3.0);
        }
    }

    static NbtCompound entry(String type, int weight, float health, boolean baby) {
        NbtCompound e = new NbtCompound();
        NbtCompound props = new NbtCompound();
        props.putFloat("HealF", health);
        if (baby) props.putBoolean("IsBaby", true);
        e.put("Properties", props);
        e.putString("Type", type);
        e.putInt("Weight", weight);
        return e;
    }

    static void spawner(Ctx c, int x, int y, int z) throws Exception {
        c.world.setBlockWithMetadata(x, y, z, 52, 0, 2);
        MobSpawnerBlockEntity te = (MobSpawnerBlockEntity) c.world.getBlockEntity(x, y, z);
        NbtCompound t = new NbtCompound();
        te.writeNbt(t);
        t.putString("EntityId", "Zombie");
        t.putShort("MinSpawnDelay", (short) 40);
        t.putShort("MaxSpawnDelay", (short) 60);
        t.putShort("SpawnCount", (short) 3);
        t.putShort("MaxNearbyEntities", (short) 8);
        t.putShort("RequiredPlayerRange", (short) 16);
        t.putShort("SpawnRange", (short) 4);
        NbtList pots = new NbtList("SpawnPotentials");
        pots.addElement(entry("Zombie", 3, 6.0F, true));
        pots.addElement(entry("Skeleton", 1, 10.0F, false));
        pots.addElement(entry("Spider", 2, 3.0F, false));
        t.put("SpawnPotentials", pots);
        te.readNbt(t);
        NbtCompound out = new NbtCompound();
        te.writeNbt(out);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(out, new java.io.DataOutputStream(bo));
        c.lines.add("wspawnernbt i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " " + ServerProbe.hex(bo.toByteArray()));
    }
}
