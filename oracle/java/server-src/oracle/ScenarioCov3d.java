package oracle;

import net.minecraft.block.entity.BlockEntity;
import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtDouble;
import net.minecraft.nbt.NbtList;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "cov3d" (COV3d, pets, horses and spawners). One arena (19 x 19, walls 3 high, open to the rain) round the player, who stands
 * still (survival, a stack in slot 0 given before each use):
 * <ul>
 * <li>wolves made from NBT ({@code cdmob i:tick i:kind <NbtIo bytes>}, as the npmob test does it): seven tame, hurt, sitting wolves fed one
 * kind of meat each (raw and cooked pork, beef and chicken, rotten flesh: {@code WolfEntity.interactMob} heals and eats), a hurt wolf given
 * bread (not a wolf food: the owner's click makes it stand), a hurt wolf given red dye twice (the collar, then a click with the same
 * colour), three wild wolves tamed with bones (a third of the clicks, the wolf's own Random), the new pets made to stand with bread and fed
 * pork at full health (love, the breeding goal, a puppy);</li>
 * <li>a tame wolf in a sealed stone cell 14 blocks east: {@code FollowOwnerGoal} finds no way and teleports it next to the owner;</li>
 * <li>rain from 40 to 110: the sitting wolves get wet, and once the rain has faded they shake ({@code WolfEntity.tick});</li>
 * <li>a wild horse given horse armour (the angry sound), a tame saddled horse the player mounts on a slab over a 12 deep pit: the slab goes
 * at 135 and horse and rider fall ({@code HorseBaseEntity.takeFallDamage}: the rider takes the fall damage too);</li>
 * <li>spawners ({@code benbt i:tick x y z <tag> <written back>}): a room west with spawners of a silverfish, a witch, an enderman, a blaze,
 * a lava slime, a slime, a ghast and of a name no entity has; a sealed pool north (water, y 56 to 60) with a squid spawner; a grass pen south
 * with an ocelot spawner, two horse spawners (an {@code initialize(null)} horse is a donkey one time in ten) and a wolf spawner with
 * {@code SpawnData}; and from 200 a spawner of an ender dragon in a sealed hall east.</li>
 * </ul>
 * Records: the stage's ({@code fill}, {@code put}, {@code putlate}, {@code give}, {@code itemrandom}, {@code clientpkt}, {@code wweather}),
 * {@code cdmob}, {@code benbt}, {@code horsehash}. 320 ticks, no second player.
 */
final class ScenarioCov3d extends CartBase {
    int pcx, pcz;
    Object lastVehicle = null;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();
    int[] wolf = new int[16];
    int horseWild = -1, horseRide = -1, wolfCell = -1;

    boolean secondPlayer() {
        return false;
    }

    NbtCompound mob(Ctx c, int kind, double x, double y, double z, long k) {
        Entity t = Entities.create(kind, c.world);
        NbtCompound n = new NbtCompound();
        t.writeNbt(n);
        n.putLong("UUIDMost", 0x3000L + k);
        n.putLong("UUIDLeast", 0x4000L + k);
        NbtList pos = new NbtList("Pos");
        pos.addElement(new NbtDouble("", x));
        pos.addElement(new NbtDouble("", y));
        pos.addElement(new NbtDouble("", z));
        n.put("Pos", pos);
        return n;
    }

    static String bytes(NbtCompound t) throws Exception {
        java.io.ByteArrayOutputStream b = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(b));
        return ServerProbe.hex(b.toByteArray());
    }

    /** {@code Entities.create(nbt)}, {@code addEntity}; the network id. */
    int add(Ctx c, int kind, NbtCompound n) throws Exception {
        Entity e = Entities.create(n, c.world);
        c.world.addEntity(e);
        c.lines.add("cdmob i:" + c.i + " i:" + kind + " " + bytes(n));
        return e.networkId;
    }

    /** A wolf at a block offset from the player's block; a tame one belongs to the player. */
    int wolf(Ctx c, int k, int dx, int dz, boolean tame, boolean sit, float health) throws Exception {
        NbtCompound n = mob(c, 95, px + dx + 0.5, py, pz + dz + 0.5, k);
        if (tame) n.putString("Owner", "probe");
        n.putBoolean("Sitting", sit);
        n.putFloat("HealF", health);
        return add(c, 95, n);
    }

    NbtCompound stack(int id, int count) {
        return new net.minecraft.item.ItemStack(id, count, 0).writeNbt(new NbtCompound());
    }

    boolean tamed(Ctx c, int nid) {
        Entity e = entity(c, nid);
        return e != null && ((WolfEntity) e).isTamed();
    }

    NbtCompound tag(String id, int x, int y, int z) {
        NbtCompound t = new NbtCompound();
        t.putString("id", id);
        t.putInt("x", x);
        t.putInt("y", y);
        t.putInt("z", z);
        return t;
    }

    NbtCompound spawnerTag(int x, int y, int z, String entity, NbtCompound data, int count, int nearby, int range, int minDelay, int maxDelay, int player) {
        NbtCompound t = tag("MobSpawner", x, y, z);
        t.putString("EntityId", entity);
        t.putShort("Delay", (short) 5);
        t.putShort("MinSpawnDelay", (short) minDelay);
        t.putShort("MaxSpawnDelay", (short) maxDelay);
        t.putShort("SpawnCount", (short) count);
        t.putShort("MaxNearbyEntities", (short) nearby);
        t.putShort("RequiredPlayerRange", (short) player);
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

    void spawner(Ctx c, int x, int y, int z, String entity, int count, int nearby, int range) throws Exception {
        install(c, x, y, z, spawnerTag(x, y, z, entity, null, count, nearby, range, 30, 50, 48));
    }

    /** A sealed room: a stone shell round an air interior. */
    void room(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1) {
        fill(c, x0 - 1, y0 - 1, z0 - 1, x1 + 1, y1 + 1, z1 + 1, 1);
        fill(c, x0, y0, z0, x1, y1, z1, 0);
    }

    /** The slot-0 stack of the tick (a plain use of the item on the entity). */
    void use(Ctx c, int slot, int id, int count, int damage, int target) throws Exception {
        give(c, slot, id, count, damage);
        interact(c, target, 0);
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
        // a mount made the server teleport the player: the client answers
        Object veh = c.p.vehicle;
        if (veh != lastVehicle) {
            lastVehicle = veh;
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        if (i >= 4) D167.hashes(c, hashed);
        if (i == 1) PotionUtil.pinItemRandom(c, 7301);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            pcx = px + 5;
            pcz = pz + 3;
            // the arena: floor, air, walls
            fill(c, px - 9, py, pz - 9, px + 9, py + 9, pz + 9, 0);
            fill(c, px - 9, py - 1, pz - 9, px + 9, py - 1, pz + 9, 1);
            fill(c, px - 10, py, pz - 10, px - 10, py + 3, pz + 10, 1);
            fill(c, px + 10, py, pz - 10, px + 10, py + 3, pz + 10, 1);
            fill(c, px - 10, py, pz - 10, px + 10, py + 3, pz - 10, 1);
            fill(c, px - 10, py, pz + 10, px + 10, py + 3, pz + 10, 1);
            // the pit under the slab (the arena floor) at the horse's place: 5 x 5, 11 deep
            fill(c, pcx - 3, py - 13, pcz - 3, pcx + 3, py - 1, pcz + 3, 1);
            fill(c, pcx - 2, py - 12, pcz - 2, pcx + 2, py - 2, pcz + 2, 0);
            // the cell of the wolf that is teleported: 3 x 3 x 3, 14 blocks east
            room(c, px + 13, py, pz - 1, px + 15, py + 2, pz + 1);
            // the room of the spawners west: 13 x 8 x 13, under the ground
            room(c, px - 26, py - 8, pz - 6, px - 14, py - 1, pz + 6);
            // the pool north: water 7 x 5 x 7 at y 56 to 60
            room(c, px - 3, 56, pz - 24, px + 3, 60, pz - 18);
            fill(c, px - 3, 56, pz - 24, px + 3, 60, pz - 18, 9);
            // the pen south: grass, stone walls
            fill(c, px - 10, py - 1, pz + 13, px + 10, py - 1, pz + 26, 2);
            fill(c, px - 10, py, pz + 13, px + 10, py + 7, pz + 26, 0);
            fill(c, px - 11, py, pz + 12, px + 11, py + 3, pz + 12, 1);
            fill(c, px - 11, py, pz + 27, px + 11, py + 3, pz + 27, 1);
            fill(c, px - 11, py, pz + 12, px - 11, py + 3, pz + 27, 1);
            fill(c, px + 11, py, pz + 12, px + 11, py + 3, pz + 27, 1);
            // the hall of the dragon east: 23 x 14 x 23
            room(c, px + 22, py - 1, pz - 10, px + 44, py + 12, pz + 12);
        }
        if (i == 3) {
            // the spawners
            String[] names = {"Silverfish", "Witch", "Enderman", "Blaze", "LavaSlime", "Slime", "Ghast", "Zzzz"};
            for (int k = 0; k < names.length; k++) {
                spawner(c, px - 24 + 4 * (k % 3), py - 8, pz - 4 + 4 * (k / 3), names[k], 2, 3, 3);
            }
            spawner(c, px, 58, pz - 21, "Squid", 2, 4, 2);
            spawner(c, px - 3, py, pz + 18, "Ozelot", 2, 4, 4);
            spawner(c, px - 6, py, pz + 16, "EntityHorse", 4, 20, 4);
            spawner(c, px + 6, py, pz + 16, "EntityHorse", 4, 20, 4);
            NbtCompound data = new NbtCompound();
            data.putString("Owner", "probe");
            install(c, px + 1, py, pz + 22, spawnerTag(px + 1, py, pz + 22, "Wolf", data, 1, 2, 4, 40, 60, 48));
        }
        if (i == 4) {
            // tame, hurt, sitting wolves A to I
            int[][] at = {{-2, 0}, {-2, -2}, {0, -2}, {2, -2}, {-4, -1}, {-4, 2}, {-2, 3}, {-1, 4}, {-3, 1}};
            for (int k = 0; k < at.length; k++) wolf[k] = wolf(c, k, at[k][0], at[k][1], true, true, 5.0F);
            // three wild wolves
            wolf[9] = wolf(c, 9, 1, 3, false, false, 8.0F);
            wolf[10] = wolf(c, 10, 0, 4, false, false, 8.0F);
            wolf[11] = wolf(c, 11, 3, -4, false, false, 8.0F);
            // a tame wolf in the cell
            wolfCell = wolf(c, 12, 14, 0, true, false, 8.0F);
        }
        if (i == 5) {
            // a wild horse (armour is refused)
            NbtCompound w = mob(c, 100, px + 4.5, py, pz - 0.5, 20);
            horseWild = add(c, 100, w);
        }
        if (i == 118) {
            // a tame saddled one in the middle of the slab over the pit
            NbtCompound r = mob(c, 100, pcx + 0.5, py, pcz + 0.5, 21);
            r.putBoolean("Tame", true);
            r.put("SaddleItem", stack(329, 1));
            horseRide = add(c, 100, r);
        }
        if (i == 8) use(c, 0, 417, 1, 0, horseWild);
        // the feeding: 319 .. 367 one wolf each, three ticks apart
        int[] foods = {319, 320, 363, 364, 365, 366, 367};
        if (i >= 10 && i <= 28 && (i - 10) % 3 == 0) {
            int k = (i - 10) / 3;
            use(c, 0, foods[k], 1, 0, wolf[k]);
        }
        if (i == 31) use(c, 0, 297, 2, 0, wolf[7]);
        if (i == 34) use(c, 0, 351, 2, 4, wolf[8]);
        if (i == 37) interact(c, wolf[8], 0);
        // bones on the wild wolves, until each is tamed (the clicks are recorded as made)
        if (i == 44) give(c, 0, 352, 30, 0);
        if (i >= 46 && i <= 100 && (i - 46) % 3 == 0) {
            for (int k = 9; k <= 11; k++) {
                if (!tamed(c, wolf[k])) {
                    interact(c, wolf[k], 0);
                    break;
                }
            }
        }
        // the new pets stand up (bread), then eat pork at full health
        if (i == 102) give(c, 0, 297, 6, 0);
        if (i == 103) interact(c, wolf[9], 0);
        if (i == 105) interact(c, wolf[10], 0);
        if (i == 106 && tamed(c, wolf[11])) interact(c, wolf[11], 0);
        if (i == 107) give(c, 0, 319, 6, 0);
        if (i == 108) interact(c, wolf[9], 0);
        if (i == 110) interact(c, wolf[10], 0);
        if (i == 112 && tamed(c, wolf[11])) interact(c, wolf[11], 0);
        // rain from 40 to 110
        if (i == 40) {
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:" + i + " i:1 i:100000");
        }
        if (i == 110) {
            c.world.getData().setRaining(false);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:" + i + " i:0 i:100000");
        }
        // the ride: an empty hand on the tame saddled horse, the slab goes at 135
        if (i == 119) selectSlot(c, 8);
        if (i == 121) interact(c, horseRide, 0);
        if (i == 123) selectSlot(c, 0);
        if (i == 135) {
            for (int x = pcx - 1; x <= pcx + 1; x++) {
                for (int z = pcz - 1; z <= pcz + 1; z++) putLate(c, x, py - 1, z, 0, 0, 2);
            }
        }
        // the horse spawners stop at 280 (a horse added in the last tick would have no recorded identity hash)
        if (i == 280) {
            putLate(c, px - 6, py, pz + 16, 0, 0, 2);
            putLate(c, px + 6, py, pz + 16, 0, 0, 2);
        }
        // the dragon
        if (i == 200) install(c, px + 33, py, pz + 1, spawnerTag(px + 33, py, pz + 1, "EnderDragon", null, 1, 1, 0, 30, 50, 64));
    }
}
