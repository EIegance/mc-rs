package oracle;

import net.minecraft.block.entity.MobSpawnerBlockEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "cavespider" (D172): a cave spider spawner. Hard difficulty, day, a sealed stone room (interior 13 x 4 x 13: no
 * light) round the player, a mob spawner block in a corner of it ({@code wspawner i:tick i:x i:y i:z i:entityId
 * i:minDelay i:maxDelay i:spawnCount i:maxNearby i:requiredPlayerRange i:spawnRange}: the fields are set through
 * {@code readNbt}), the player with an iron sword and Resistance V. The player is within 16 blocks, so the spawner counts
 * down (a first delay of 20), spawns up to 3 cave spiders within 4 blocks of itself in the dark, at most 5 within its box,
 * and starts over with a delay of 60 to 100. The cave spiders see the player and bite him (poison for 15 seconds on hard);
 * from 60 the player hits the nearest one within reach every 9 ticks. 500 ticks.
 */
final class ScenarioCavespider extends Scenario {
    int px, py, pz;

    void before(Ctx c) throws Exception {
        standStill(c);
        // the end: every mob saved, read back and saved again (the round trip the port's NBT is checked against)
        if (c.i == 500) D157.dumpNbt(c, 879, net.minecraft.entity.living.mob.monster.CaveSpiderEntity.class);
        if (c.i == 1) {
            c.world.difficulty = 3;
            c.lines.add("hdiff i:1 i:3");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // a stone shell with an air interior
            D172.fill(c, px - 7, py - 1, pz - 7, px + 7, py + 4, pz + 7, 1, 0);
            D172.fill(c, px - 6, py, pz - 6, px + 6, py + 3, pz + 6, 0, 0);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
        }
        if (c.i == 3) spawner(c, px + 5, py, pz + 5, 59, 60, 100, 3, 5, 16, 4);
        if (c.i >= 60 && c.i % 9 == 0) {
            D172.hitNearest(this, c, net.minecraft.entity.living.mob.monster.CaveSpiderEntity.class, 3.0);
        }
    }

    /** A spawner block with its fields set through {@code readNbt} (the entity id by number: 59 cave spider). */
    static void spawner(Ctx c, int x, int y, int z, int kind, int minDelay, int maxDelay, int count, int maxNearby, int range, int spawnRange) {
        c.world.setBlockWithMetadata(x, y, z, 52, 0, 2);
        MobSpawnerBlockEntity te = (MobSpawnerBlockEntity) c.world.getBlockEntity(x, y, z);
        NbtCompound t = new NbtCompound();
        te.writeNbt(t);
        t.putString("EntityId", net.minecraft.entity.Entities.getKey(kind));
        t.putShort("MinSpawnDelay", (short) minDelay);
        t.putShort("MaxSpawnDelay", (short) maxDelay);
        t.putShort("SpawnCount", (short) count);
        t.putShort("MaxNearbyEntities", (short) maxNearby);
        t.putShort("RequiredPlayerRange", (short) range);
        t.putShort("SpawnRange", (short) spawnRange);
        te.readNbt(t);
        c.lines.add("wspawner i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + kind + " i:" + minDelay + " i:" + maxDelay + " i:" + count + " i:" + maxNearby + " i:" + range + " i:" + spawnRange);
    }
}
