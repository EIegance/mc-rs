package oracle;

import net.minecraft.block.entity.BlockEntity;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "spwn2" (SPWN2, spawners naming a golem, a wither and the TNT, hopper and spawner minecarts; no bats). The player stands still
 * in creative, 14 or more blocks from two underground rooms (13 x 8 x 13, stone shells):
 * <ul>
 * <li>west, no entry: spawners of {@code VillagerGolem} (2) and {@code WitherBoss} (1) make the mob constructed, {@code initialize(null)}
 * and added; {@code MinecartTNT}, {@code MinecartHopper} and {@code MinecartSpawner} are constructed and never added (the event 2004 and
 * the delay still happen);</li>
 * <li>east, an empty {@code SpawnData}: the same five names, the constructed entity's NBT with the entry over it, read back and added (a
 * golem, a wither, and the three carts, the spawner cart with its own spawner).</li>
 * </ul>
 * Records: the stage's ({@code fill}, {@code put}, {@code putlate}, {@code give}, {@code clientpkt}, {@code wweather}), {@code benbt}.
 * 300 ticks, one player.
 */
final class ScenarioSpwn2 extends CartBase {
    int px, py, pz;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    boolean secondPlayer() {
        return false;
    }

    NbtCompound tag(String id, int x, int y, int z) {
        NbtCompound t = new NbtCompound();
        t.putString("id", id);
        t.putInt("x", x);
        t.putInt("y", y);
        t.putInt("z", z);
        return t;
    }

    NbtCompound spawnerTag(int x, int y, int z, String entity, NbtCompound data, int count, int nearby, int range) {
        NbtCompound t = tag("MobSpawner", x, y, z);
        t.putString("EntityId", entity);
        t.putShort("Delay", (short) 5);
        t.putShort("MinSpawnDelay", (short) 30);
        t.putShort("MaxSpawnDelay", (short) 50);
        t.putShort("SpawnCount", (short) count);
        t.putShort("MaxNearbyEntities", (short) nearby);
        t.putShort("RequiredPlayerRange", (short) 48);
        t.putShort("SpawnRange", (short) range);
        if (data != null) t.put("SpawnData", data);
        return t;
    }

    /** The block set (flags 2, recorded), read from the tag, and the tag it writes back ({@code benbt}). */
    void install(Ctx c, int x, int y, int z, NbtCompound t) throws Exception {
        putLate(c, x, y, z, 52, 0, 2);
        String in = bytes(t);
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

    /** A sealed room: a stone shell round an air interior. */
    void room(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1) {
        fill(c, x0 - 1, y0 - 1, z0 - 1, x1 + 1, y1 + 1, z1 + 1, 1);
        fill(c, x0, y0, z0, x1, y1, z1, 0);
    }

    void before(Ctx c) throws Exception {
        // ChunkIo.waitUntilFinished() opens the probe's IO gate (PlayerProbe.drainIo) and leaves it open for the tick: the File IO
        // Thread then writes the queued saves while the server thread works, and the identity-hash order of the ticking set depends
        // on the machine's load (see ScenarioBoatride.before). The gate is closed again after the tick's setup, as ScenarioDims.before does.
        String gate = System.getProperty("oracle.iogate");
        beforeInner(c);
        String now = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:") && now != null && now.startsWith("open:w")) {
            System.setProperty("oracle.iogate", gate);
            while (!("parked:" + gate.substring(7)).equals(System.getProperty("oracle.iogate.state"))) Thread.sleep(1L);
        }
    }

    void beforeInner(Ctx c) throws Exception {
        net.minecraft.world.chunk.storage.io.ChunkIo.INSTANCE.waitUntilFinished();
        int i = c.i;
        // the suite's creative mode (the server's default game mode, read by the test before the first login)
        if (i == 1) c.lines.add("gmprop i:" + c.server.getDefaultGameMode().getId());
        standStill(c);
        if (i >= 4) D167.hashes(c, hashed);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // the west room: interior x px-25..px-15, z pz-6..pz+6, floor at py-8
            room(c, px - 26, py - 8, pz - 6, px - 14, py - 1, pz + 6);
            // the east room: interior x px+15..px+25
            room(c, px + 14, py - 8, pz - 6, px + 26, py - 1, pz + 6);
        }
        if (i == 3) {
            // (no bat spawners: a bat's spawn is not yet byte-identical, see the decision note)
            String[] names = {"VillagerGolem", "WitherBoss", "MinecartTNT", "MinecartHopper", "MinecartSpawner"};
            int[] counts = {2, 1, 2, 2, 2};
            int[] nearby = {3, 1, 3, 3, 3};
            for (int k = 0; k < names.length; k++) {
                int x = px - 24 + 2 * (k % 3);
                int z = pz + (k < 3 ? -4 : 4);
                install(c, x, py - 8, z, spawnerTag(x, py - 8, z, names[k], null, counts[k], nearby[k], 3));
            }
            for (int k = 0; k < names.length; k++) {
                int x = px + 16 + 2 * (k % 3);
                int z = pz + (k < 3 ? -4 : 4);
                install(c, x, py - 8, z, spawnerTag(x, py - 8, z, names[k], new NbtCompound(), counts[k], nearby[k], 3));
            }
        }
    }
}
