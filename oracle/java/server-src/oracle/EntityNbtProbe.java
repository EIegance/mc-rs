package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.server.world.ServerWorld;

/**
 * Mode "entitynbt" (suite worldentitynbt): entities of every ported kind are made in the warmed-up world, ticked for n ticks
 * (they move, fall, burn, take damage), and then saved: the NBT of each (Entity.writeNbt, uncompressed NbtIo bytes):
 *   entnbt i:<index> x:<bytes>
 * The port reads each into its own entity and writes it back; the bytes must be the same.
 */
final class EntityNbtProbe {

    private static void rec(List<String> lines, String s) {
        lines.add(s);
    }

    /** The UUIDs of entities and attribute modifiers are random (UUID.randomUUID): zeroed so the golden is reproducible. */
    static void zeroUuids(net.minecraft.nbt.NbtElement e) {
        if (e instanceof NbtCompound) {
            for (net.minecraft.nbt.NbtElement v : ((NbtCompound) e).getValues()) {
                if (v instanceof net.minecraft.nbt.NbtLong && (v.getName().equals("UUIDMost") || v.getName().equals("UUIDLeast"))) {
                    ((net.minecraft.nbt.NbtLong) v).value = 0;
                } else {
                    zeroUuids(v);
                }
            }
        } else if (e instanceof net.minecraft.nbt.NbtList) {
            net.minecraft.nbt.NbtList l = (net.minecraft.nbt.NbtList) e;
            for (int i = 0; i < l.size(); i++) zeroUuids(l.get(i));
        }
    }

    static List<String> run(ServerWorld world, int n) throws Exception {
        List<String> lines = new ArrayList<String>();
        java.lang.reflect.Field pending = Names.field(ServerWorld.class, "scheduledTicksInOrder");
        pending.setAccessible(true);
        int warm = 0;
        while (((java.util.Set<?>) pending.get(world)).size() > 300 && warm < 3000) {
            world.tick();
            warm++;
        }
        lines.add("circwarm i:" + warm);
        for (Object o : new ArrayList<Object>(world.entities)) ((Entity) o).removed = true;
        world.tickEntities();
        @SuppressWarnings("unchecked")
        java.util.List<Object> listeners = (java.util.List<Object>) Names.field(net.minecraft.world.World.class, "eventListeners").get(world);
        listeners.add(new ServerProbe.ItemPinner());
        ServerProbe.resetEntityRandoms();

        int sx = world.getData().getSpawnX(), sz = world.getData().getSpawnZ();
        String[] animals = {"Pig", "Cow", "Sheep", "Chicken", "Zombie", "Skeleton", "Creeper", "Spider", "Bat", "Squid"};
        int k = 0;
        for (String key : animals) {
            for (int j = 0; j < 3; j++) {
                int x = sx - 20 + 4 * k + j, z = sz - 10 + 3 * j;
                int y = 255;
                while (y > 0 && world.getBlock(x, y - 1, z) == 0) y--;
                Entity e = Entities.createSilently(key, world);
                e.setPosition(x + 0.5, y + (key.equals("Bat") ? 3 : key.equals("Squid") ? 10 : 0), z + 0.5);
                world.addEntity(e);
            }
            k++;
        }
        // items, falling blocks, TNT, arrows, snowballs in the air
        for (int j = 0; j < 4; j++) {
            net.minecraft.entity.ItemEntity it = new net.minecraft.entity.ItemEntity(world, sx + 0.5 + j, 130, sz + 0.5, new ItemStack(j == 0 ? 4 : j == 1 ? 276 : j == 2 ? 346 : 322, 1 + j * 3, j == 3 ? 1 : 0));
            world.addEntity(it);
            world.addEntity(new net.minecraft.entity.FallingBlockEntity(world, sx + 0.5 + j, 150, sz + 2.5, j % 2 == 0 ? 12 : 13, 0));
            world.addEntity(new net.minecraft.entity.PrimedTntEntity(world, sx + 0.5 + j, 140, sz + 4.5, null));
            net.minecraft.entity.projectile.ArrowEntity ar = new net.minecraft.entity.projectile.ArrowEntity(world, sx + 0.5 + j, 135, sz + 6.5);
            ar.dispense(0.3, 0.2, 0.1 * j, 1.5F, 1.0F);
            world.addEntity(ar);
            net.minecraft.entity.projectile.SnowballEntity sb = new net.minecraft.entity.projectile.SnowballEntity(world, sx + 0.5 + j, 135, sz + 8.5);
            sb.dispense(0.2, 0.3, 0.1, 1.2F, 2.0F);
            world.addEntity(sb);
        }
        for (int i = 1; i <= n; i++) {
            world.tick();
            world.tickEntities();
            if (i == 6 || i == n) dump(world, lines, i);
        }
        return lines;
    }

    private static void dump(ServerWorld world, List<String> lines, int phase) throws Exception {
        int idx = 0;
        for (Object o : world.entities) {
            Entity e = (Entity) o;
            NbtCompound c = new NbtCompound();
            if (!e.removed && e.writeNbt(c)) {
                zeroUuids(c);
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                NbtIo.write(c, new java.io.DataOutputStream(bo));
                // and what reading it back and saving it again gives (angles are wrapped, lost state resets)
                Entity r = Entities.create(c, world);
                String again = "x:";
                if (r != null) {
                    NbtCompound c2 = new NbtCompound();
                    if (r.writeNbt(c2)) {
                        zeroUuids(c2);
                        java.io.ByteArrayOutputStream bo2 = new java.io.ByteArrayOutputStream();
                        NbtIo.write(c2, new java.io.DataOutputStream(bo2));
                        again = ServerProbe.hex(bo2.toByteArray());
                    }
                }
                rec(lines, "entnbt i:" + phase + " i:" + idx + " " + ServerProbe.hex(bo.toByteArray()) + " " + again);
                idx++;
            }
        }
    }
}
