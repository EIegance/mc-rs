package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;

import net.minecraft.block.entity.BlockEntity;
import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtByte;
import net.minecraft.nbt.NbtByteArray;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtDouble;
import net.minecraft.nbt.NbtElement;
import net.minecraft.nbt.NbtFloat;
import net.minecraft.nbt.NbtInt;
import net.minecraft.nbt.NbtIntArray;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.nbt.NbtLong;
import net.minecraft.nbt.NbtShort;
import net.minecraft.nbt.NbtString;

/**
 * Variant "nbtfuzz" (save/load round-trip audit): at tick 1, for every entity key, every block entity id and a set of item
 * stacks, the NBT of a fresh object (Entity.writeNbt / BlockEntity.writeNbt / ItemStack.writeNbt) is extended with the tags the
 * class reads that the default write omits (NbtfuzzTable, generated from the decompiled readers), perturbed (leaf values from a
 * small pool around the original, tags removed) and read back by the original; what it writes again is recorded:
 *   rt <cat> <key> i:<variant> x:<input> ok|null|crash x:<output>
 * (UUIDs are zeroed in both). The port reads the input and writes it again; the bytes must be the same. Crashes: the port
 * must not be compared (the original threw), only counted.
 */
final class ScenarioNbtfuzz extends Scenario {
    static final int VARIANTS = 60;
    /** Another value draws other inputs from the same generators. */
    static final int SALT = 2;

    boolean secondPlayer() {
        return false;
    }

    boolean estates() {
        return false;
    }

    boolean enbt() {
        return false;
    }

    void before(Ctx c) throws Exception {
        if (c.i != 1) return;
        c.lines.add("rtmeta l:" + c.world.getData().getTime());
        entities(c);
        blockEntities(c);
        items(c);
        players(c);
        levels(c);
        scoreboards(c);
        maps(c);
        villages(c);
        chunks(c);
    }

    // ---- shared helpers ----

    static String hex(NbtCompound n) throws Exception {
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        NbtIo.write(n, new DataOutputStream(bo));
        return ServerProbe.hex(bo.toByteArray());
    }

    static NbtCompound parse(String hexText) throws Exception {
        hexText = hexText.substring(2);
        byte[] b = new byte[hexText.length() / 2];
        for (int i = 0; i < b.length; i++) b[i] = (byte) Integer.parseInt(hexText.substring(2 * i, 2 * i + 2), 16);
        return NbtIo.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(b)));
    }

    static NbtCompound copy(NbtCompound n) {
        return (NbtCompound) n.copy();
    }

    static String pickS(Random r, String... pool) {
        return pool[r.nextInt(pool.length)];
    }

    static NbtCompound item(Random r, int depth) {
        NbtCompound t = new NbtCompound();
        int[] ids = {1, 5, 256, 261, 267, 276, 298, 322, 346, 358, 373, 387, 397, 403, 401, 402, 383, 351, 35, 95, 17, 263, 4000, 0};
        t.putShort("id", (short) ids[r.nextInt(ids.length)]);
        t.putByte("Count", (byte) (1 + r.nextInt(70)));
        t.putShort("Damage", (short) r.nextInt(5));
        if (depth == 0 && r.nextInt(2) == 0) {
            NbtCompound tag = new NbtCompound("tag");
            NbtList ench = new NbtList("ench");
            for (int i = 0; i < 1 + r.nextInt(2); i++) {
                NbtCompound e = new NbtCompound();
                e.putShort("id", (short) r.nextInt(40));
                e.putShort("lvl", (short) r.nextInt(6));
                ench.addElement(e);
            }
            tag.put("ench", ench);
            if (r.nextBoolean()) {
                NbtCompound d = new NbtCompound("display");
                d.putString("Name", pickS(r, "Sword", "x", "§bBlue é", ""));
                NbtList lore = new NbtList("Lore");
                lore.addElement(new NbtString(null, "line one"));
                lore.addElement(new NbtString(null, "line 2"));
                d.put("Lore", lore);
                d.putInt("color", r.nextInt(0xFFFFFF));
                tag.put("display", d);
            }
            if (r.nextBoolean()) tag.putInt("RepairCost", r.nextInt(100));
            if (r.nextInt(3) == 0) {
                tag.putString("author", "Alex");
                tag.putString("title", "T");
                NbtList pages = new NbtList("pages");
                pages.addElement(new NbtString(null, "page 1"));
                pages.addElement(new NbtString(null, "page ☃ 2"));
                tag.put("pages", pages);
            }
            if (r.nextInt(4) == 0) tag.putString("SkullOwner", pickS(r, "Notch", "jeb_", "x"));
            if (r.nextInt(4) == 0) {
                NbtCompound fw = new NbtCompound("Fireworks");
                fw.putByte("Flight", (byte) (1 + r.nextInt(3)));
                NbtList ex = new NbtList("Explosions");
                NbtCompound e1 = new NbtCompound();
                e1.putByte("Type", (byte) r.nextInt(5));
                e1.putByte("Flicker", (byte) r.nextInt(2));
                e1.putByte("Trail", (byte) r.nextInt(2));
                e1.putIntArray("Colors", new int[]{r.nextInt(0xFFFFFF), 0xFF0000});
                e1.putIntArray("FadeColors", new int[]{r.nextInt(0xFFFFFF)});
                ex.addElement(e1);
                fw.put("Explosions", ex);
                tag.put("Fireworks", fw);
            }
            if (r.nextInt(4) == 0) {
                NbtList se = new NbtList("StoredEnchantments");
                NbtCompound e = new NbtCompound();
                e.putShort("id", (short) r.nextInt(40));
                e.putShort("lvl", (short) (1 + r.nextInt(5)));
                se.addElement(e);
                tag.put("StoredEnchantments", se);
            }
            if (r.nextInt(5) == 0) {
                tag.put("CustomPotionEffects", effects(r));
            }
            t.put("tag", tag);
        }
        return t;
    }

    static NbtList effects(Random r) {
        NbtList l = new NbtList("ActiveEffects");
        for (int i = 0; i < 1 + r.nextInt(3); i++) {
            NbtCompound e = new NbtCompound();
            e.putByte("Id", (byte) (1 + r.nextInt(23)));
            e.putByte("Amplifier", (byte) r.nextInt(3));
            e.putInt("Duration", 20 + r.nextInt(2000));
            e.putBoolean("Ambient", r.nextBoolean());
            l.addElement(e);
        }
        return l;
    }

    /** A value for a tag the default write omits: by name where the structure is not a plain scalar. */
    static NbtElement extra(String name, String type, Random r) {
        if (name.equals("Items")) {
            NbtList l = new NbtList("Items");
            for (int s : new int[]{0, 1, 2, 5, 13}) {
                NbtCompound it = item(r, 0);
                it.putByte("Slot", (byte) s);
                l.addElement(it);
            }
            return l;
        }
        if (name.equals("Equipment")) {
            NbtList l = new NbtList("Equipment");
            for (int i = 0; i < 5; i++) l.addElement(r.nextInt(3) == 0 ? item(r, 0) : new NbtCompound());
            return l;
        }
        if (name.equals("DropChances")) {
            NbtList l = new NbtList("DropChances");
            for (int i = 0; i < 5; i++) l.addElement(new NbtFloat(null, r.nextInt(3) == 0 ? 1.0F : 0.085F));
            return l;
        }
        if (name.equals("ActiveEffects")) return effects(r);
        if (name.equals("Attributes")) {
            NbtList l = new NbtList("Attributes");
            String[] names = {"generic.maxHealth", "generic.followRange", "generic.knockbackResistance", "generic.movementSpeed", "generic.attackDamage", "horse.jumpStrength", "zombie.spawnReinforcements", "bogus.attr"};
            for (int i = 0; i < 1 + r.nextInt(4); i++) {
                NbtCompound a = new NbtCompound();
                a.putString("Name", names[r.nextInt(names.length)]);
                a.putDouble("Base", r.nextInt(40) / 4.0);
                if (r.nextBoolean()) {
                    NbtList mods = new NbtList("Modifiers");
                    for (int k = 0; k < 1 + r.nextInt(2); k++) {
                        NbtCompound m = new NbtCompound();
                        m.putString("Name", pickS(r, "mod a", "mod b", ""));
                        m.putDouble("Amount", r.nextInt(8) / 2.0 - 1);
                        m.putInt("Operation", r.nextInt(3));
                        m.putLong("UUIDMost", r.nextInt(2) + 1);
                        m.putLong("UUIDLeast", r.nextInt(3) + 1);
                        mods.addElement(m);
                    }
                    a.put("Modifiers", mods);
                }
                l.addElement(a);
            }
            return l;
        }
        if (name.equals("Leash")) {
            NbtCompound l = new NbtCompound("Leash");
            if (r.nextBoolean()) {
                l.putInt("X", r.nextInt(5));
                l.putInt("Y", 64 + r.nextInt(5));
                l.putInt("Z", r.nextInt(5));
            } else {
                l.putLong("UUIDMost", r.nextInt(100));
                l.putLong("UUIDLeast", r.nextInt(100));
            }
            return l;
        }
        if (name.equals("SaddleItem") || name.equals("ArmorItem")) {
            // a horse takes only a saddle there and horse armour here
            NbtCompound it = new NbtCompound(name);
            it.putShort("id", (short) (name.equals("SaddleItem") ? 329 : 417 + r.nextInt(3)));
            it.putByte("Count", (byte) 1);
            it.putShort("Damage", (short) 0);
            return it;
        }
        if (name.equals("Item") || name.equals("FireworksItem") || name.equals("Potion")) {
            NbtCompound it = item(r, 0);
            it.setName(name);
            return it;
        }
        if (name.equals("Offers")) {
            NbtCompound o = new NbtCompound("Offers");
            NbtList rec = new NbtList("Recipes");
            for (int i = 0; i < 1 + r.nextInt(3); i++) {
                NbtCompound m = new NbtCompound();
                m.put("buy", item(r, 1));
                if (r.nextBoolean()) m.put("buyB", item(r, 1));
                m.put("sell", item(r, 1));
                m.putInt("uses", r.nextInt(5));
                m.putInt("maxUses", 7 + r.nextInt(5));
                rec.addElement(m);
            }
            o.put("Recipes", rec);
            return o;
        }
        if (name.equals("TileEntityData")) {
            NbtCompound t = new NbtCompound("TileEntityData");
            t.putString("id", "Chest");
            t.putInt("x", r.nextInt(5));
            t.putInt("y", 64);
            t.putInt("z", r.nextInt(5));
            return t;
        }
        if (name.equals("direction")) {
            NbtList l = new NbtList("direction");
            for (int i = 0; i < 3; i++) l.addElement(new NbtDouble(null, r.nextInt(5) / 4.0 - 0.5));
            return l;
        }
        if (name.equals("SpawnData")) {
            NbtCompound d = new NbtCompound("SpawnData");
            d.putString("id", pickS(r, "Zombie", "Skeleton", "Pig", "Bogus"));
            if (r.nextBoolean()) d.putShort("Health", (short) (1 + r.nextInt(20)));
            if (r.nextBoolean()) d.putShort("Fire", (short) r.nextInt(100));
            return d;
        }
        if (name.equals("SpawnPotentials")) {
            NbtList l = new NbtList("SpawnPotentials");
            for (int i = 0; i < 1 + r.nextInt(3); i++) {
                NbtCompound e = new NbtCompound();
                e.putString("Type", pickS(r, "Zombie", "Skeleton", "Pig", "Spider", "Bogus"));
                e.putInt("Weight", 1 + r.nextInt(9));
                if (r.nextBoolean()) {
                    NbtCompound pr = new NbtCompound("Properties");
                    pr.putShort("Health", (short) (1 + r.nextInt(20)));
                    if (r.nextBoolean()) pr.putString("id", "Zombie");
                    e.put("Properties", pr);
                }
                l.addElement(e);
            }
            return l;
        }
        if (type.equals("compound") || type.equals("list") || type.equals("tag")) return null;
        return scalar(type, r, 0);
    }

    static NbtElement scalar(String type, Random r, int orig) {
        if (type.equals("bool") || type.equals("byte")) return new NbtByte(null, (byte) r.nextInt(3));
        if (type.equals("short")) return new NbtShort(null, (short) r.nextInt(6));
        if (type.equals("int")) return new NbtInt(null, r.nextInt(8));
        if (type.equals("long")) return new NbtLong(null, r.nextInt(8));
        if (type.equals("float")) return new NbtFloat(null, r.nextInt(8) * 0.5F);
        if (type.equals("double")) return new NbtDouble(null, r.nextInt(8) * 0.5);
        if (type.equals("string")) return new NbtString(null, pickS(r, "Steve", "x", "", "Notch"));
        if (type.equals("bytes")) return new NbtByteArray(null, new byte[]{1, 2, 3});
        if (type.equals("ints")) return new NbtIntArray(null, new int[]{1, 2, 3});
        return null;
    }

    static boolean protectedKey(String k) {
        return k.equals("id") && true;
    }

    /** Perturb the leaves in place (p: probability per leaf), removing tags with probability q. */
    static void mutate(NbtElement e, Random r, double p, double q, boolean top) {
        if (e instanceof NbtCompound) {
            NbtCompound c = (NbtCompound) e;
            List<String> keys = new ArrayList<String>();
            for (NbtElement v : c.getValues()) keys.add(v.getName());
            java.util.Collections.sort(keys);
            for (String k : keys) {
                NbtElement v = c.get(k);
                if (top && (k.equals("id"))) continue;
                // (an entity id the original does not know is dropped on loading; the port keeps such an entity verbatim, D144)
                if (k.equals("id") && v instanceof NbtString) continue;
                if (q > 0 && r.nextDouble() < q && !k.equals("id") && !k.equals("Name") && !k.equals("Pos") && !k.equals("Motion") && !k.equals("Rotation")) {
                    c.remove(k);
                    continue;
                }
                if (v instanceof NbtCompound || v instanceof NbtList) {
                    mutate(v, r, p, q, false);
                } else if (r.nextDouble() < p) {
                    leaf(v, r, k);
                }
            }
        } else if (e instanceof NbtList) {
            NbtList l = (NbtList) e;
            for (int i = 0; i < l.size(); i++) {
                NbtElement v = l.get(i);
                if (v instanceof NbtCompound || v instanceof NbtList) mutate(v, r, p, q, false);
                else if (r.nextDouble() < p) leaf(v, r, "");
            }
        }
    }

    static void leaf(NbtElement v, Random r, String key) {
        if (v instanceof NbtByte) {
            byte[] pool = {0, 1, 2, 3, -1, 127, (byte) (((NbtByte) v).value + 1)};
            ((NbtByte) v).value = pool[r.nextInt(pool.length)];
        } else if (v instanceof NbtShort) {
            NbtShort s = (NbtShort) v;
            short[] pool = {s.value, 0, 1, 2, 5, -1, 100, 300, 32767, -32768, (short) (s.value + 1), (short) (s.value - 1)};
            if (key.equals("id")) pool = new short[]{s.value, 1, 5, 256, 261, 276, 346, 373, 4000, 0, 35, 17};
            s.value = pool[r.nextInt(pool.length)];
        } else if (v instanceof NbtInt) {
            NbtInt s = (NbtInt) v;
            int[] pool = {s.value, 0, 1, 2, 3, -1, 100, 1000, 70000, s.value + 1, s.value - 1, Integer.MAX_VALUE, Integer.MIN_VALUE, 255, 256};
            // (a modifier operation is 0, 1 or 2: the original throws while loading another)
            if (key.equals("Operation")) pool = new int[]{s.value, 0, 1, 2};
            s.value = pool[r.nextInt(pool.length)];
        } else if (v instanceof NbtLong) {
            NbtLong s = (NbtLong) v;
            long[] pool = {s.value, 0, 1, -1, r.nextLong(), 100000L, s.value + 1};
            s.value = pool[r.nextInt(pool.length)];
        } else if (v instanceof NbtFloat) {
            NbtFloat s = (NbtFloat) v;
            float[] pool = {s.value, 0.0F, 0.5F, 1.0F, -1.0F, 10.0F, 20.0F, 1.0E10F, 3.5F, s.value + 1.0F, -0.0F, 1.0E-5F, 0.085F, 40.0F};
            s.value = pool[r.nextInt(pool.length)];
        } else if (v instanceof NbtDouble) {
            NbtDouble s = (NbtDouble) v;
            double[] pool = {s.value, 0.0, 0.5, 1.0, -1.0, 10.0, 20.0, 1.0E10, 3.5, s.value + 1.0, -0.0, 11.0, 1.0E-5, 300.0, 4.9E-324};
            s.value = pool[r.nextInt(pool.length)];
        } else if (v instanceof NbtString) {
            NbtString s = (NbtString) v;
            // (a modifier name must not be empty: the original throws while loading it)
            s.value = pickS(r, s.value, key.equals("Name") ? "n" : "", "x", "Steve", s.value + "1", "é☃", "§ahi");
        } else if (v instanceof NbtByteArray) {
            byte[] b = ((NbtByteArray) v).value;
            if (b.length > 0) b[r.nextInt(b.length)] = (byte) r.nextInt(256);
        } else if (v instanceof NbtIntArray) {
            int[] b = ((NbtIntArray) v).value;
            if (b.length > 0) b[r.nextInt(b.length)] = r.nextInt(300);
        }
    }

    /** Variant v of a base tag: 0 the default, 1 + the tags the class reads, then perturbed (with tag removal from 12). */
    static NbtCompound variant(NbtCompound base, String[] row, int v, long seed, boolean entity) {
        NbtCompound n = copy(base);
        Random r = new Random(seed * 31 + v + SALT * 1000003L);
        if (v >= 1) {
            for (int i = 1; i < row.length; i++) {
                int at = row[i].indexOf(':');
                String name = row[i].substring(0, at), type = row[i].substring(at + 1);
                // (a tag the fresh object writes stays, unless it is an empty list: an empty Items is what the extras fill)
                NbtElement have = n.get(name);
                if (n.contains(name) && !(have instanceof NbtList && ((NbtList) have).size() == 0)) continue;
                NbtElement e = extra(name, type, r);
                if (e != null) n.put(name, e);
            }
        }
        if (v >= 1 && n.get("Attributes") instanceof NbtList) {
            NbtList al = (NbtList) n.get("Attributes");
            for (int i = 0; i < al.size(); i++) {
                NbtCompound a = (NbtCompound) al.get(i);
                if (a.contains("Modifiers") || r.nextInt(3) == 0) continue;
                NbtList mods = new NbtList("Modifiers");
                for (int k = 0; k < 1 + r.nextInt(3); k++) {
                    NbtCompound m = new NbtCompound();
                    m.putString("Name", pickS(r, "mod a", "mod b", "Potion effect", "x"));
                    m.putDouble("Amount", r.nextInt(9) / 4.0 - 1.0);
                    m.putInt("Operation", r.nextInt(3));
                    m.putLong("UUIDMost", 1 + r.nextInt(2));
                    m.putLong("UUIDLeast", 1 + r.nextInt(3));
                    mods.addElement(m);
                }
                a.put("Modifiers", mods);
            }
        }
        if (v >= 2) mutate(n, r, v < 10 ? 0.35 : 0.2, v >= 12 ? 0.12 : 0.0, true);
        return n;
    }

    static void roundtrip(Ctx c, String cat, String key, int v, NbtCompound input, int kind) throws Exception {
        String in = hex(input);
        NbtCompound n = parse(in);
        String status, out = "x:";
        try {
            NbtCompound o = new NbtCompound();
            boolean wrote = false;
            // the entities' Randoms and Math.random() count from the same place in the port's world
            ServerProbe.resetEntityRandoms();
            if (kind == 0) {
                Entity e = Entities.create(n, c.world);
                if (e != null) wrote = e.writeNbt(o);
            } else if (kind == 1) {
                BlockEntity b = BlockEntity.fromNbt(n);
                if (b != null) {
                    b.writeNbt(o);
                    wrote = true;
                }
            } else if (kind == 2) {
                ItemStack s = ItemStack.fromNbt(n);
                if (s != null) {
                    s.writeNbt(o);
                    wrote = true;
                }
            } else if (kind == 3) {
                net.minecraft.server.entity.living.player.ServerPlayerEntity np = new net.minecraft.server.entity.living.player.ServerPlayerEntity(c.server, c.world, "fz", new net.minecraft.server.ServerPlayerInteractionManager(c.world));
                np.readNbt(n);
                np.writeNbtWithoutId(o);
                wrote = true;
            } else if (kind == 4) {
                net.minecraft.world.WorldData wd = new net.minecraft.world.WorldData(n);
                // what loading a world does to the data (World.<init>, AnvilWorldStorage.saveData, the dedicated server's gamemode)
                wd.setName("world");
                wd.setInitialized(true);
                wd.setVersion(19133);
                wd.setDefaultGameMode(net.minecraft.world.WorldSettings.GameMode.SURVIVAL);
                o = wd.toNbt(null);
                o.putLong("LastPlayed", 0L);
                wrote = true;
            } else if (kind == 5) {
                net.minecraft.scoreboard.Scoreboard sb = new net.minecraft.scoreboard.Scoreboard();
                net.minecraft.scoreboard.SavedScoreboardData sd = new net.minecraft.scoreboard.SavedScoreboardData();
                sd.setScoreboard(sb);
                sd.readNbt(n);
                sd.writeNbt(o);
                wrote = true;
            } else if (kind == 6) {
                net.minecraft.world.map.SavedMapData m = new net.minecraft.world.map.SavedMapData("map_0");
                m.readNbt(n);
                m.writeNbt(o);
                wrote = true;
            } else if (kind == 7) {
                net.minecraft.world.village.SavedVillageData vd = new net.minecraft.world.village.SavedVillageData("villages");
                vd.readNbt(n);
                vd.writeNbt(o);
                wrote = true;
            } else {
                int cx = n.getCompound("Level").getInt("xPos"), cz = n.getCompound("Level").getInt("zPos");
                net.minecraft.world.chunk.storage.AnvilChunkStorage st = new net.minecraft.world.chunk.storage.AnvilChunkStorage(new java.io.File("unused"));
                // (the decompiled `loadChunk(world, x, z, nbt)` is public; in the jar it is not: reflection)
                java.lang.reflect.Method lm = Names.method(net.minecraft.world.chunk.storage.AnvilChunkStorage.class, "loadChunk", net.minecraft.world.World.class, int.class, int.class, NbtCompound.class);
                net.minecraft.world.chunk.WorldChunk ch = (net.minecraft.world.chunk.WorldChunk) lm.invoke(st, c.world, cx, cz, n);
                if (ch != null) {
                    NbtCompound level = new NbtCompound();
                    Names.method(net.minecraft.world.chunk.storage.AnvilChunkStorage.class, "writeChunkToNbt", net.minecraft.world.chunk.WorldChunk.class, net.minecraft.world.World.class, NbtCompound.class).invoke(st, ch, c.world, level);
                    o.put("Level", level);
                    wrote = true;
                }
            }
            if (wrote) {
                EntityNbtProbe.zeroUuids(o);
                out = hex(o);
                status = "ok";
            } else {
                status = "null";
            }
        } catch (Throwable t) {
            status = "crash";
            Throwable root = t;
            while (root.getCause() != null && root.getCause() != root) root = root.getCause();
            StackTraceElement[] st = root.getStackTrace();
            c.lines.add("rtcrash " + cat + " " + key + " i:" + v + " " + root.getClass().getSimpleName() + (st.length > 0 ? "@" + st[0].getClassName() + "." + st[0].getMethodName() + "#" + st[0].getLineNumber() : ""));
        }
        c.lines.add("rt " + cat + " " + key + " i:" + v + " " + in + " " + status + " " + out);
    }

    // ---- categories ----

    void entities(Ctx c) throws Exception {
        for (String[] row : NbtfuzzTable.ENTITY) {
            String key = row[0];
            Entity e = Entities.createSilently(key, c.world);
            if (e == null) continue;
            e.setPosition(100.5, 70, 100.5);
            NbtCompound base = new NbtCompound();
            boolean ok;
            try {
                ok = e.writeNbt(base);
            } catch (Throwable t) {
                ok = false;
            }
            if (!ok) {
                c.lines.add("rt entity " + key + " i:-1 x: nowrite x:");
                continue;
            }
            EntityNbtProbe.zeroUuids(base);
            long seed = key.hashCode();
            for (int v = 0; v < VARIANTS; v++) {
                roundtrip(c, "entity", key, v, variant(base, row, v, seed, true), 0);
            }
        }
    }

    void blockEntities(Ctx c) throws Exception {
        for (String[] row : NbtfuzzTable.BLOCK_ENTITY) {
            String key = row[0];
            NbtCompound seedTag = new NbtCompound();
            seedTag.putString("id", key);
            seedTag.putInt("x", 100);
            seedTag.putInt("y", 70);
            seedTag.putInt("z", 100);
            BlockEntity b = BlockEntity.fromNbt(seedTag);
            if (b == null) continue;
            NbtCompound base = new NbtCompound();
            b.writeNbt(base);
            long seed = key.hashCode();
            for (int v = 0; v < VARIANTS; v++) {
                roundtrip(c, "tile", key, v, variant(base, row, v, seed, false), 1);
            }
        }
    }

    void items(Ctx c) throws Exception {
        Random r = new Random(77 + SALT);
        for (int k = 0; k < 1500; k++) {
            NbtCompound base = item(r, 0);
            NbtCompound in = copy(base);
            if (k % 3 != 0) mutate(in, new Random(k + SALT * 7919L), 0.3, k % 5 == 0 ? 0.1 : 0.0, false);
            roundtrip(c, "item", "stack", k, in, 2);
        }
    }

    // ---- players, level, scoreboard, maps, villages, chunks ----

    static NbtList slots(Random r, int[] pool, int n) {
        NbtList l = new NbtList("Inventory");
        for (int i = 0; i < n; i++) {
            NbtCompound it = item(r, 0);
            it.putByte("Slot", (byte) pool[r.nextInt(pool.length)]);
            l.addElement(it);
        }
        return l;
    }

    void players(Ctx c) throws Exception {
        net.minecraft.server.entity.living.player.ServerPlayerEntity np = new net.minecraft.server.entity.living.player.ServerPlayerEntity(c.server, c.world, "fz", new net.minecraft.server.ServerPlayerInteractionManager(c.world));
        NbtCompound base = new NbtCompound();
        np.writeNbtWithoutId(base);
        EntityNbtProbe.zeroUuids(base);
        String[] row = {"player", "SpawnX:int", "SpawnY:int", "SpawnZ:int", "SpawnForced:bool", "foodLevel:int", "foodSaturationLevel:float", "foodExhaustionLevel:float", "foodTickTimer:int",
                "XpP:float", "XpLevel:int", "XpTotal:int", "Score:int", "Sleeping:bool", "SleepTimer:short", "SelectedItemSlot:int", "playerGameType:int", "Dimension:int", "AbsorptionAmount:float"};
        for (int v = 0; v < 120; v++) {
            NbtCompound n = variant(base, row, v % 60, 99, true);
            Random r = new Random(1000 + v + SALT * 10007);
            if (v >= 1) {
                n.put("Inventory", slots(r, new int[]{0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 20, 35, 100, 101, 102, 103}, 4 + r.nextInt(10)));
                n.put("EnderItems", slots(r, new int[]{0, 1, 2, 12, 26}, 1 + r.nextInt(5)));
                NbtCompound ab = new NbtCompound("abilities");
                ab.putBoolean("invulnerable", r.nextBoolean());
                ab.putBoolean("flying", r.nextBoolean());
                ab.putBoolean("mayfly", r.nextBoolean());
                ab.putBoolean("instabuild", r.nextBoolean());
                ab.putBoolean("mayBuild", r.nextBoolean());
                ab.putFloat("flySpeed", r.nextInt(5) * 0.05F);
                ab.putFloat("walkSpeed", r.nextInt(5) * 0.05F);
                n.put("abilities", ab);
                if (v >= 20) mutate(n.get("Inventory"), r, 0.25, 0.1, false);
            }
            // sleeping would need a bed in the world
            n.putBoolean("Sleeping", false);
            roundtrip(c, "player", "player", v, n, 3);
        }
    }

    void levels(Ctx c) throws Exception {
        NbtCompound base = c.world.getData().toNbt();
        base.putLong("LastPlayed", 0L);
        String[] row = {"level", "DayTime:long", "initialized:bool", "allowCommands:bool", "MapFeatures:bool", "generatorVersion:int", "generatorOptions:string", "hardcore:bool"};
        String[] gens = {"default", "flat", "largeBiomes", "default_1_1", "bogus", "FLAT", "Default"};
        for (int v = 0; v < 180; v++) {
            NbtCompound n = variant(base, row, v % 60, 5, false);
            Random r = new Random(2000 + v + SALT * 10007);
            n.putString("generatorName", gens[v % gens.length]);
            n.putInt("generatorVersion", r.nextInt(3));
            n.putString("generatorOptions", pickS(r, "", "2;7,2x3,2;1;", "3;minecraft:bedrock;1", "x"));
            NbtCompound gr = new NbtCompound("GameRules");
            gr.putString("doFireTick", pickS(r, "true", "false", "maybe", ""));
            gr.putString("keepInventory", pickS(r, "true", "false", "1"));
            gr.putString("mobGriefing", pickS(r, "true", "false"));
            if (r.nextBoolean()) gr.putString("customRule", pickS(r, "7", "a", "true"));
            if (r.nextBoolean()) gr.putString("anotherOne", pickS(r, "x", "y"));
            n.put("GameRules", gr);
            if (v % 3 == 0) {
                NbtCompound pl = new NbtCompound("Player");
                pl.putInt("Dimension", r.nextInt(3) - 1);
                pl.put("Inventory", slots(r, new int[]{0, 1, 2}, 2));
                n.put("Player", pl);
            }
            if (v % 4 == 1) n.putInt("GameType", r.nextInt(5));
            if (v >= 20) mutate(n, r, 0.3, v >= 40 ? 0.15 : 0.0, true);
            n.putBoolean("initialized", true);
            roundtrip(c, "level", "level", v, n, 4);
        }
    }

    void scoreboards(Ctx c) throws Exception {
        String[] crit = {"dummy", "health", "deathCount", "playerKillCount", "totalKillCount"};
        for (int v = 0; v < 40; v++) {
            Random r = new Random(3000 + v + SALT * 10007);
            NbtCompound n = new NbtCompound();
            NbtList obj = new NbtList("Objectives");
            int no = r.nextInt(4);
            for (int i = 0; i < no; i++) {
                NbtCompound o = new NbtCompound();
                o.putString("Name", "obj" + i);
                o.putString("CriteriaName", crit[r.nextInt(crit.length)]);
                o.putString("DisplayName", pickS(r, "Objective " + i, "x", ""));
                obj.addElement(o);
            }
            n.put("Objectives", obj);
            NbtList sc = new NbtList("PlayerScores");
            for (int i = 0; i < r.nextInt(8) && no > 0; i++) {
                NbtCompound s = new NbtCompound();
                s.putString("Name", pickS(r, "Steve", "Alex", "zed", "A", "b", "Notch", "#x", "jeb_"));
                s.putString("Objective", "obj" + r.nextInt(no));
                s.putInt("Score", r.nextInt(100) - 20);
                sc.addElement(s);
            }
            n.put("PlayerScores", sc);
            if (r.nextInt(3) > 0) {
                NbtList tl = new NbtList("Teams");
                for (int i = 0; i < r.nextInt(4); i++) {
                    NbtCompound t = new NbtCompound();
                    t.putString("Name", "team" + i);
                    t.putString("DisplayName", pickS(r, "Team " + i, "t"));
                    t.putString("Prefix", pickS(r, "", "§c"));
                    t.putString("Suffix", pickS(r, "", "§r"));
                    if (r.nextBoolean()) t.putBoolean("AllowFriendlyFire", r.nextBoolean());
                    if (r.nextBoolean()) t.putBoolean("SeeFriendlyInvisibles", r.nextBoolean());
                    NbtList pl = new NbtList("Players");
                    for (int k = 0; k < r.nextInt(5); k++) pl.addElement(new NbtString("", pickS(r, "Steve", "Alex", "zed", "Bob", "Carl")));
                    t.put("Players", pl);
                    tl.addElement(t);
                }
                n.put("Teams", tl);
            }
            if (no > 0 && r.nextBoolean()) {
                NbtCompound ds = new NbtCompound("DisplaySlots");
                for (int i = 0; i < 3; i++) if (r.nextBoolean()) ds.putString("slot_" + i, "obj" + r.nextInt(no));
                if (r.nextInt(4) == 0) ds.putString("slot_5", "obj0");
                n.put("DisplaySlots", ds);
            }
            if (v >= 10) mutate(n, r, 0.1, 0.0, true);
            roundtrip(c, "scoreboard", "data", v, n, 5);
        }
    }

    void maps(Ctx c) throws Exception {
        int[][] dims = {{128, 128}, {128, 128}, {128, 128}, {100, 100}, {64, 128}, {127, 126}, {130, 128}, {0, 0}, {128, 100}, {1, 1}};
        for (int v = 0; v < 30; v++) {
            Random r = new Random(4000 + v + SALT * 10007);
            int w = dims[v % dims.length][0], h = dims[v % dims.length][1];
            NbtCompound n = new NbtCompound();
            n.putByte("dimension", (byte) (r.nextInt(3) - 1));
            n.putInt("xCenter", r.nextInt(2000) - 1000);
            n.putInt("zCenter", r.nextInt(2000) - 1000);
            n.putByte("scale", (byte) (r.nextInt(8) - 2));
            n.putShort("width", (short) w);
            n.putShort("height", (short) h);
            byte[] col = new byte[v % 7 == 6 ? 100 : w * h];
            for (int i = 0; i < col.length; i++) col[i] = (byte) (r.nextInt(5) == 0 ? r.nextInt(256) : i / 100);
            n.putByteArray("colors", col);
            if (v % 5 == 4) n.remove("colors");
            if (v % 9 == 8) n.remove("scale");
            roundtrip(c, "map", "map", v, n, 6);
        }
    }

    void villages(Ctx c) throws Exception {
        String[] names = {"Steve", "Alex", "zed", "Bob", "Carl", "Dave", "Eve", "Frank", "Grace", "Heidi", "Ivan", "Judy", "Mallory", "Niaj", "Olivia", "Peggy"};
        for (int v = 0; v < 30; v++) {
            Random r = new Random(5000 + v + SALT * 10007);
            NbtCompound n = new NbtCompound();
            n.putInt("Tick", r.nextInt(100000));
            NbtList vl = new NbtList("Villages");
            for (int i = 0; i < 1 + r.nextInt(3); i++) {
                NbtCompound vi = new NbtCompound();
                vi.putInt("PopSize", r.nextInt(30));
                vi.putInt("Radius", 16 + r.nextInt(30));
                vi.putInt("Golems", r.nextInt(4));
                vi.putInt("Stable", r.nextInt(5000));
                vi.putInt("Tick", r.nextInt(50000));
                vi.putInt("MTick", r.nextInt(5000));
                vi.putInt("CX", r.nextInt(500) - 250);
                vi.putInt("CY", 60 + r.nextInt(10));
                vi.putInt("CZ", r.nextInt(500) - 250);
                vi.putInt("ACX", r.nextInt(900) - 450);
                vi.putInt("ACY", r.nextInt(900));
                vi.putInt("ACZ", r.nextInt(900) - 450);
                NbtList dl = new NbtList("Doors");
                for (int k = 0; k < r.nextInt(8); k++) {
                    NbtCompound d = new NbtCompound();
                    d.putInt("X", r.nextInt(100) - 50);
                    d.putInt("Y", 60 + r.nextInt(10));
                    d.putInt("Z", r.nextInt(100) - 50);
                    d.putInt("IDX", r.nextInt(3) - 1);
                    d.putInt("IDZ", r.nextInt(3) - 1);
                    d.putInt("TS", r.nextInt(5000));
                    dl.addElement(d);
                }
                vi.put("Doors", dl);
                NbtList pl = new NbtList("Players");
                for (int k = 0; k < r.nextInt(12); k++) {
                    NbtCompound p = new NbtCompound();
                    p.putString("Name", names[r.nextInt(names.length)]);
                    p.putInt("S", r.nextInt(60) - 30);
                    pl.addElement(p);
                }
                vi.put("Players", pl);
                vl.addElement(vi);
            }
            n.put("Villages", vl);
            if (v >= 8) mutate(n, r, 0.2, v >= 20 ? 0.1 : 0.0, true);
            roundtrip(c, "village", "data", v, n, 7);
        }
    }

    static NbtCompound entityTag(Ctx c, String key, double x, double y, double z) throws Exception {
        Entity e = Entities.createSilently(key, c.world);
        e.setPosition(x, y, z);
        NbtCompound t = new NbtCompound();
        e.writeNbt(t);
        EntityNbtProbe.zeroUuids(t);
        return t;
    }

    void chunks(Ctx c) throws Exception {
        net.minecraft.world.chunk.storage.AnvilChunkStorage st = new net.minecraft.world.chunk.storage.AnvilChunkStorage(new java.io.File("unused"));
        java.lang.reflect.Method wm = Names.method(net.minecraft.world.chunk.storage.AnvilChunkStorage.class, "writeChunkToNbt", net.minecraft.world.chunk.WorldChunk.class, net.minecraft.world.World.class, NbtCompound.class);
        int pcx = net.minecraft.util.math.MathHelper.floor(c.p.x) >> 4, pcz = net.minecraft.util.math.MathHelper.floor(c.p.z) >> 4;
        int caseNo = 0;
        for (int k = 0; k < 4; k++) {
            net.minecraft.world.chunk.WorldChunk ch = c.world.getChunkAt(pcx + k - 1, pcz);
            NbtCompound level = new NbtCompound();
            wm.invoke(st, ch, c.world, level);
            for (int v = 0; v < 8; v++) {
                Random r = new Random(6000 + 10 * k + v + SALT * 10007);
                int cx = 3000 + 8 * caseNo, cz = 3000 + 8 * (caseNo % 3);
                caseNo++;
                NbtCompound lv = copy(level);
                lv.putInt("xPos", cx);
                lv.putInt("zPos", cz);
                // entities: a pig, a zombie riding a spider riding a boat, a creeper
                NbtList es = new NbtList("Entities");
                es.addElement(entityTag(c, "Pig", cx * 16 + 3.5, 70, cz * 16 + 3.5));
                NbtCompound z = entityTag(c, "Zombie", cx * 16 + 8.5, 70, cz * 16 + 8.5);
                NbtCompound sp = entityTag(c, "Spider", cx * 16 + 8.5, 70, cz * 16 + 8.5);
                sp.put("Riding", entityTag(c, "Boat", cx * 16 + 8.5, 70, cz * 16 + 8.5));
                z.put("Riding", sp);
                es.addElement(z);
                if (v >= 4) es.addElement(entityTag(c, "Creeper", cx * 16 + 12.5, 70, cz * 16 + 1.5));
                lv.put("Entities", es);
                if (v >= 2) {
                    NbtList tt = new NbtList("TileTicks");
                    for (int i = 0; i < 1 + r.nextInt(4); i++) {
                        NbtCompound t = new NbtCompound();
                        t.putInt("i", new int[]{8, 9, 10, 11, 12, 13, 2, 0}[r.nextInt(8)]);
                        t.putInt("x", cx * 16 + r.nextInt(16));
                        t.putInt("y", 40 + r.nextInt(30));
                        t.putInt("z", cz * 16 + r.nextInt(16));
                        t.putInt("t", r.nextInt(50) - 5);
                        t.putInt("p", r.nextInt(3) - 1);
                        tt.addElement(t);
                    }
                    lv.put("TileTicks", tt);
                }
                if (v >= 1) mutate(lv.get("Entities"), r, 0.25, 0.0, false);
                if (v >= 3) {
                    lv.putBoolean("TerrainPopulated", r.nextBoolean());
                    lv.putLong("InhabitedTime", r.nextInt(100000));
                    lv.putLong("LastUpdate", r.nextInt(100000));
                }
                if (v >= 5) {
                    lv.remove("Biomes");
                    lv.remove("InhabitedTime");
                }
                NbtCompound root = new NbtCompound();
                root.put("Level", lv);
                roundtrip(c, "chunk", "level", caseNo, root, 8);
            }
        }
    }
}
