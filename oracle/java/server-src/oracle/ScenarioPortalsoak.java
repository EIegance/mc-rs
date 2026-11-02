package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "portalsoak" (portal-linking soak): the PortalForcer over a long scripted run. A creative flier (operator) is teleported
 * with {@code /tp} into lit portals of both worlds and changes dimension at once (survivors wait 80 ticks); the script builds and
 * breaks portals, at distances just inside and just outside the 128-block search of {@code findNetherPortal}, lets the cache
 * (keyed by the entity's block column in the destination, forgotten after 600 ticks unused, purged on world time % 100) answer
 * for portals that are gone, builds portals where nothing is found (the 16-block search, a platform in solid rock), sends an item
 * and a pig through, and crosses again after the cache's purge.
 *
 * <p>Records on top of {@link ScenarioNether}'s: {@code pcache i:tick i:dim (l:key i:x i:y i:z l:lastUse)*} whenever a world's
 * portal cache (keys in insertion order) changed, {@code phash i:tick i:dim i:cx i:cz i:loaded l:hash} (the blocks and metadata of
 * the loaded chunks within two chunks of a block column), {@code nocross i:tick}, {@code oitem}, {@code omob}, {@code console}.
 * Blocks set are {@code setb} (overworld) and {@code nsetb} (Nether), boxes {@code nfill}.
 */
class ScenarioPortalsoak extends ScenarioNether {
    /** One script step; the macros ({@link #cross}) expand into several. */
    static final class Op {
        final String name;
        final long[] a;
        final String s;

        Op(String name, String s, long... a) {
            this.name = name;
            this.s = s;
            this.a = a;
        }
    }

    final List<Op> ops = new ArrayList<Op>();
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();
    int pc = 0, wake = 10, awaitUntil = -1;
    boolean awaiting = false;
    final String[] lastCache = {"", ""};
    java.lang.reflect.Field fMathSeed, fEntityRandoms;
    long lastMath = Long.MIN_VALUE, lastEr = Long.MIN_VALUE;
    final List<int[]> hashReq = new ArrayList<int[]>();

    /** The total ticks the script wants (for the suite's mode string). */
    int total() {
        return 1800;
    }

    // ---- script building ----

    void op(String name, String s, long... a) {
        ops.add(new Op(name, s, a));
    }

    /** Waits for an absolute tick. */
    void at(int tick) {
        op("T", null, tick);
    }

    void pause(int n) {
        op("W", null, n);
    }

    void chat(String line) {
        op("C", line);
    }

    /** A portal (interior 2 wide, 3 high, floor row y - 1, frame around) with a cleared box round it; axis 0 along x, 1 along z. */
    void build(int dim, int x, int y, int z, int axis) {
        op("B", null, dim, x, y, z, axis);
    }

    /** One obsidian column of a portal's frame is removed (flags 3): the portal collapses. */
    void breakIt(int dim, int x, int y, int z, int axis) {
        op("K", null, dim, x, y, z, axis);
    }

    /** The dimension the script believes the player is in. */
    int cur = 0;

    /** Into the portal and out again: the player stands in it (survivor or creative), the world changes at the arrival, the hash of the region round the arrival is recorded, and
     * the player steps out (up) before the cooldown ends. */
    void cross(int dim, int x, int y, int z, int axis, boolean survival) {
        if (dim != cur) throw new IllegalStateException("script: the player is in " + cur + ", not " + dim);
        cur = dim == 0 ? -1 : 0;
        double px = axis == 0 ? x + 1.0 : x + 0.5, pz = axis == 0 ? z + 0.5 : z + 1.0;
        if (survival) {
            chat("/gamemode 0");
            pause(2);
        }
        chat("/tp probe " + px + " " + y + " " + pz);
        op("A", null, survival ? 130 : 40);
        pause(3);
        op("HP", null);
        pause(1);
        if (survival) {
            chat("/gamemode 1");
            pause(2);
        }
        op("AWAY", null);
        pause(9);
    }

    void script(Ctx c) {
        int bx = Math.floorDiv(px, 8) * 8, bz = Math.floorDiv(pz, 8) * 8;
        int nbx = bx / 8, nbz = bz / 8;
        int oy = py, ny = 64;
        // part 1: the basic link, the cache, a broken portal, a moved one, a portal out of range
        build(-1, nbx + 10, ny, nbz, 0);
        build(-1, nbx + 20, ny + 6, nbz + 3, 1);
        build(0, bx, oy, bz, 0);
        pause(4);
        cross(0, bx, oy, bz, 0, false);                       // found the portal 10 away, not the one 20 away
        cross(-1, nbx + 10, ny, nbz, 0, false);               // back: found the overworld portal
        op("ITEM", null, bx, oy, bz);                         // an item and a pig through the same portal (cached)
        op("PIG", null, bx, oy, bz);
        pause(12);
        cross(0, bx, oy, bz, 0, false);                       // cached
        cross(-1, nbx + 10, ny, nbz, 0, false);               // cached (overworld)
        breakIt(-1, nbx + 10, ny, nbz, 0);
        pause(3);
        cross(0, bx, oy, bz, 0, false);                       // cached: the broken portal's spot
        cross(-1, nbx + 20, ny + 6, nbz + 3, 1, false);       // back through the other: 164 away from the overworld portal, a new one is built
        build(-1, nbx + 10, ny, nbz, 0);                      // rebuilt in the same place
        pause(3);
        cross(0, bx, oy, bz, 0, false);                       // cached, now a portal again
        cross(-1, nbx + 20, ny + 6, nbz + 3, 1, false);       // cached (overworld)
        breakIt(-1, nbx + 10, ny, nbz, 0);
        build(-1, nbx + 13, ny, nbz + 2, 0);                  // moved by 3
        pause(3);
        cross(0, bx, oy, bz, 0, false);                       // cached: the old spot
        cross(-1, nbx + 20, ny + 6, nbz + 3, 1, false);
        // part 2: the edges of the 128-block search
        int rx = nbx + 30, rz = nbz - 20;
        build(-1, rx, 66, rz, 0);
        int[][] src = {
            {8 * (rx - 128), 8 * rz},                         // 128 away in x: found
            {8 * (rx - 129), 8 * rz},                         // 129: not found, built
            {8 * rx, 8 * (rz + 128)},                         // 128 in z: found
            {8 * rx, 8 * (rz + 129)},                         // 129: built
            {8 * (rx + 128), 8 * rz},                         // the other side
            {8 * (rx + 129), 8 * rz},                         // (the portal's second column is still inside)
            {8 * rx, 8 * (rz - 128)},
            {8 * rx, 8 * (rz - 129)},
        };
        for (int[] s : src) {
            build(0, s[0], oy, s[1], 0);
            cross(0, s[0], oy, s[1], 0, false);
            cross(-1, rx, 66, rz, 0, false);                  // home through the same Nether portal: the overworld forcer's cache
        }
        // part 3: no room anywhere: a platform in solid rock
        int tx = nbx - 40, tz = nbz + 40;
        op("FN", null, tx - 16, 0, tz - 16, tx + 16, 127, tz + 16, 87);
        build(0, 8 * tx, oy, 8 * tz, 0);
        cross(0, 8 * tx, oy, 8 * tz, 0, false);
        cross(-1, rx, 66, rz, 0, false);
        // part 4: a survivor waits the 80 ticks
        build(0, bx + 40, oy, bz + 40, 1);
        cross(0, bx + 40, oy, bz + 40, 1, true);
        cross(-1, rx, 66, rz, 0, false);
        // part 5: a hit renews an entry
        at(720);
        cross(0, bx, oy, bz, 0, false);                       // cached (age under 600): still the moved portal's old spot
        cross(-1, rx, 66, rz, 0, false);
        // part 6: long idle, the entries are purged; the same crossings search again
        at(1410);
        cross(0, bx, oy, bz, 0, false);                       // purged: the nearest portal now (the moved one)
        cross(-1, rx, 66, rz, 0, false);
        at(1500);
        cross(0, bx + 40, oy, bz + 40, 1, false);             // the survivor's portal: purged long ago
        cross(-1, nbx + 20, ny + 6, nbz + 3, 1, false);
        at(total() - 5);
    }

    // ---- running it ----

    static String key(long k) {
        return Long.toString(k);
    }

    /** The cache of a world's forcer: keys in insertion order with each entry. */
    String cacheOf(Ctx c, int dim) throws Exception {
        net.minecraft.server.world.ServerWorld w = c.server.worlds[dim == 0 ? 0 : 1];
        net.minecraft.server.world.PortalForcer f = w.getPortalForcer();
        java.lang.reflect.Field mf = Names.field(net.minecraft.server.world.PortalForcer.class, "portalCache");
        java.lang.reflect.Field kf = Names.field(net.minecraft.server.world.PortalForcer.class, "portalCacheKeys");
        mf.setAccessible(true);
        kf.setAccessible(true);
        @SuppressWarnings("unchecked")
        net.minecraft.util.Long2ObjectHashMap<net.minecraft.server.world.PortalForcer.PortalPos> map = (net.minecraft.util.Long2ObjectHashMap<net.minecraft.server.world.PortalForcer.PortalPos>) mf.get(f);
        @SuppressWarnings("unchecked")
        List<Long> keys = (List<Long>) kf.get(f);
        StringBuilder sb = new StringBuilder();
        for (Long k : keys) {
            net.minecraft.server.world.PortalForcer.PortalPos p = map.get(k);
            if (p == null) {
                sb.append(" l:").append(k).append(" i:0 i:0 i:0 l:-1");
            } else {
                sb.append(" l:").append(k).append(" i:").append(p.x).append(" i:").append(p.y).append(" i:").append(p.z).append(" l:").append(p.lastUseTime);
            }
        }
        sb.append(" i:").append(map.size());
        return sb.toString();
    }

    long regionHash(Ctx c, int dim, int bx, int bz, int[] loaded) {
        net.minecraft.server.world.ServerWorld w = c.server.worlds[dim == 0 ? 0 : 1];
        long h = 17;
        int cx0 = (bx >> 4), cz0 = (bz >> 4);
        int height = dim == 0 ? 256 : 128;
        for (int cx = cx0 - 2; cx <= cx0 + 2; cx++) {
            for (int cz = cz0 - 2; cz <= cz0 + 2; cz++) {
                if (!w.chunkCache.hasChunk(cx, cz)) continue;
                loaded[0]++;
                for (int x = 0; x < 16; x++) {
                    for (int z = 0; z < 16; z++) {
                        for (int y = 0; y < height; y++) {
                            int wx = cx * 16 + x, wz = cz * 16 + z;
                            h = h * 1000003L + (w.getBlock(wx, y, wz) * 16 + w.getBlockMetadata(wx, y, wz));
                        }
                    }
                }
            }
        }
        return h;
    }

    void put(Ctx c, int dim, int x, int y, int z, int id, int flags) {
        if (dim == 0) {
            setb(c, x, y, z, id, 0, flags);
        } else {
            nsetb(c, x, y, z, id, 0, flags);
        }
    }

    void buildAt(Ctx c, int dim, int x, int y, int z, int axis) {
        int floor = dim == 0 ? 1 : 87;
        for (int u = -2; u <= 3; u++) {
            for (int w = -2; w <= 2; w++) {
                for (int v = -1; v <= 5; v++) {
                    int wx = axis == 0 ? x + u : x + w, wz = axis == 0 ? z + w : z + u;
                    put(c, dim, wx, y + v, wz, v < 0 ? floor : 0, 2);
                }
            }
        }
        for (int u = 0; u <= 1; u++) {
            put(c, dim, axis == 0 ? x + u : x, y - 1, axis == 0 ? z : z + u, 49, 2);
            put(c, dim, axis == 0 ? x + u : x, y + 3, axis == 0 ? z : z + u, 49, 2);
        }
        for (int v = 0; v <= 2; v++) {
            put(c, dim, axis == 0 ? x - 1 : x, y + v, axis == 0 ? z : z - 1, 49, 2);
            put(c, dim, axis == 0 ? x + 2 : x, y + v, axis == 0 ? z : z + 2, 49, 2);
        }
        for (int u = 0; u <= 1; u++) {
            for (int v = 0; v <= 2; v++) put(c, dim, axis == 0 ? x + u : x, y + v, axis == 0 ? z : z + u, 90, 2);
        }
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) {
            super.before(c);
            return;
        }
        // (no ChunkIo.waitUntilFinished here: it opens the probe's IO gate for the whole tick, and the saves of unloaded chunks then race with
        // the reads of the same tick; PlayerProbe.drainIo drains the queue between ticks)
        recordNether(c, i - 1);
        D167.hashes(c, hashed);
        // the JVM-wide randoms: Math.random()'s stream and the count of Randoms made (when they changed)
        {
            if (fMathSeed == null) {
                fMathSeed = java.util.Random.class.getDeclaredField("seed");
                fMathSeed.setAccessible(true);
                fEntityRandoms = java.util.Random.class.getField("oracleEntityRandoms");
            }
            long ms = ((java.util.concurrent.atomic.AtomicLong) fMathSeed.get(ServerProbe.mathRandom())).get();
            long er = fEntityRandoms.getLong(null);
            if (ms != lastMath || er != lastEr) {
                lastMath = ms;
                lastEr = er;
                c.lines.add("mrand i:" + (i - 1) + " l:" + ms + " l:" + er);
            }
        }
        // the portal caches of both worlds, when they changed (labelled with the tick they describe)
        for (int dim = 0; dim < 2; dim++) {
            String s = cacheOf(c, dim == 0 ? 0 : -1);
            if (!s.equals(lastCache[dim])) {
                lastCache[dim] = s;
                c.lines.add("pcache i:" + (i - 1) + " i:" + (dim == 0 ? 0 : -1) + s);
            }
        }
        for (int[] h : hashReq) {
            int[] loaded = {0};
            long v = regionHash(c, h[0], h[1], h[2], loaded);
            c.lines.add("phash i:" + (i - 1) + " i:" + h[0] + " i:" + (h[1] >> 4) + " i:" + (h[2] >> 4) + " i:" + loaded[0] + " l:" + v);
            // the blocks round the arrival, 49 x 60 x 49 from y 40 (loaded chunks only; 'ff' for the rest), for a diagnosis
            {
                net.minecraft.server.world.ServerWorld w = c.server.worlds[h[0] == 0 ? 0 : 1];
                int x0 = h[1] - 24, z0 = h[2] - 24, y0 = 40;
                StringBuilder sb = new StringBuilder();
                for (int x = x0; x < x0 + 49; x++) {
                    for (int z = z0; z < z0 + 49; z++) {
                        boolean ok = w.chunkCache.hasChunk(x >> 4, z >> 4);
                        for (int y = y0; y < y0 + 60; y++) {
                            int id = ok ? w.getBlock(x, y, z) & 255 : 255;
                            sb.append(Character.forDigit(id >> 4, 16)).append(Character.forDigit(id & 15, 16));
                        }
                    }
                }
                c.lines.add("pdump i:" + (i - 1) + " i:" + h[0] + " i:" + x0 + " i:" + y0 + " i:" + z0 + " x:" + sb);
            }
        }
        hashReq.clear();
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            c.p.inventory.items[0] = new ItemStack(259, 1, 0);
            c.lines.add("held i:2 i:259 i:1 i:0");
            c.p.inventory.items[1] = new ItemStack(276, 1, 0);
            script(c);
        }
        if (i == 3) {
            c.server.queueCommand("op probe", c.server);
            c.lines.add("console i:3 u:" + utf16("op probe"));
        }
        if (i == 4) PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.ChatMessagePacket("/gamemode 1"));
        if (i == 6) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream out = new java.io.DataOutputStream(bo);
            out.writeByte(1 | 2 | 4 | 8);
            out.writeFloat(0.05F);
            out.writeFloat(0.1F);
            net.minecraft.network.packet.Packet ab = new net.minecraft.network.packet.PlayerAbilitiesPacket();
            ab.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, i, ab);
        }
        boolean chatted = false;
        int dim = c.p.dimension;
        if (dim != lastDim) {
            lastDim = dim;
            if (awaiting) {
                awaiting = false;
                pc++;
            }
            wake = Math.max(wake, i);
            step(c, 0, 0, false);
            return;
        }
        if (i >= 10) {
            while (pc < ops.size() && !chatted) {
                if (awaiting) {
                    if (i > awaitUntil) {
                        c.lines.add("nocross i:" + i);
                        awaiting = false;
                        pc++;
                        wake = i;
                        continue;
                    }
                    break;
                }
                if (i < wake) break;
                Op o = ops.get(pc++);
                switch (o.name) {
                    case "A":
                        pc--;
                        awaiting = true;
                        awaitUntil = i + (int) o.a[0];
                        break;
                    case "T":
                        wake = (int) o.a[0];
                        break;
                    case "W":
                        wake = i + (int) o.a[0];
                        break;
                    case "C":
                        PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.ChatMessagePacket(o.s));
                        chatted = true;
                        wake = i + 1;
                        break;
                    case "AWAY":
                        PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.ChatMessagePacket("/tp probe " + c.p.x + " " + (c.p.y + 4) + " " + c.p.z));
                        chatted = true;
                        wake = i + 1;
                        break;
                    case "B":
                        buildAt(c, (int) o.a[0], (int) o.a[1], (int) o.a[2], (int) o.a[3], (int) o.a[4]);
                        break;
                    case "K": {
                        int dm = (int) o.a[0], x = (int) o.a[1], y = (int) o.a[2], z = (int) o.a[3], axis = (int) o.a[4];
                        put(c, dm, axis == 0 ? x - 1 : x, y + 1, axis == 0 ? z : z - 1, 0, 3);
                        break;
                    }
                    case "FN": {
                        net.minecraft.server.world.ServerWorld nw = c.server.worlds[1];
                        int x0 = (int) o.a[0], y0 = (int) o.a[1], z0 = (int) o.a[2], x1 = (int) o.a[3], y1 = (int) o.a[4], z1 = (int) o.a[5], id = (int) o.a[6];
                        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) nw.setBlockWithMetadata(x, y, z, id, 0, 2);
                        c.lines.add("nfill i:" + i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
                        break;
                    }
                    case "HP":
                        hashReq.add(new int[]{c.p.dimension, MathHelper.floor(c.p.x), MathHelper.floor(c.p.z)});
                        break;
                    case "ITEM": {
                        double x = o.a[0] + 1.0, y = o.a[1] + 0.1, z = o.a[2] + 0.5;
                        net.minecraft.entity.ItemEntity item = new net.minecraft.entity.ItemEntity(c.world, x, y, z, new ItemStack(4, 3, 0));
                        c.world.addEntity(item);
                        c.lines.add("oitem i:" + i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:4 i:3 i:0");
                        break;
                    }
                    case "PIG": {
                        double x = o.a[0] + 1.0, y = o.a[1], z = o.a[2] + 0.5;
                        net.minecraft.entity.living.mob.MobEntity pig = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(90, c.world);
                        pig.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
                        c.world.addEntity(pig);
                        c.lines.add("omob i:" + i + " i:90 d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(90.0F) + " i:0");
                        break;
                    }
                    default:
                        throw new IllegalStateException(o.name);
                }
            }
        }
        if (!chatted) step(c, 0, 0, true);
    }

    static String utf16(String line) {
        StringBuilder u = new StringBuilder();
        for (int k = 0; k < line.length(); k++) u.append(String.format("%04x", (int) line.charAt(k)));
        return u.toString();
    }
}
