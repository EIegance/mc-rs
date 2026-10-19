package oracle;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.Inflater;

import net.minecraft.block.Block;
import net.minecraft.network.packet.Packet;
import net.minecraft.util.math.MathHelper;
import net.minecraft.world.LightType;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.chunk.WorldChunkSection;

/**
 * Variant "lightorigin" (VK-L step 1): where do the dark patches after world generation come from?
 *
 * <p>The player flies like in "lightstream" (creative from tick 2, stands still until 200, then east at 3 blocks a tick for 80
 * ticks, then hovers); chunk packets are heard on the connection ({@code tap}) so the light the client RECEIVES is known
 * (the last packet that carried each section; a section the packet left out is empty for the client: sky light 15 above
 * its height map, else 0). At the ticks in {@link #DUMPS} (before the tick), for every loaded chunk within {@link #R} of the
 * player's chunk whose 8 neighbours are loaded ("interior": a light value depends on blocks at most 15 away), the stored
 * light of the server (what a chunk save or a chunk packet sent now would carry) and the received light are compared with a
 * full correct relight of the same blocks: the least fixed point of {@code World.findLight} (the rule of
 * {@code World.updateLight}) with sky sources where {@code y >= height} (height recomputed from the blocks).
 *
 * <pre>
 * lohead  i:t i:loadedChunks i:interiorChunks i:cells i:sentChunks
 * lochunk i:t i:cx i:cz i:hmWrong i:skyDark i:skyBright i:blkDark i:blkBright i:sent i:sSkyDark i:sSkyBright i:sBlkDark i:sBlkBright
 * lohist  i:t i:set(0 stored, 1 received) i:kind(0 sky, 1 block) i:dir(0 too dark, 1 too bright)
 *         i:count i:sumAbs i:maxAbs  i:edge0..edge7 (min distance to a chunk side)  i:open i:d1_4 i:d5_15 i:d16up (y vs height)  i:tree
 * losample i:t i:set i:kind i:x i:y i:z i:value i:ref i:blockId i:hmRecomputed i:hmStored
 * loid    i:t i:set i:kind i:dir (i:blockId i:count)...   the block at the wrong cells
 * lofix   i:t i:cellsForced i:fixedBefore i:remaining                           (last dump only: updateLight on every wrong cell)
 * </pre>
 * The dump at tick {@code LAST + 1000} is the same analysis after the forced vanilla updates.
 */
final class ScenarioLightorigin extends Scenario {
    static final int[] DUMPS = {50, 100, 200, 280, 320};
    static final int LAST = 320;
    static final int R = 6;
    static final int SAMPLES = 8;

    double x0, y0, z0;
    final Map<Long, byte[][][]> sent = new HashMap<Long, byte[][][]>(); // chunk -> [0 blocklight, 1 skylight][16 sections] -> 2048 bytes
    boolean tapped;

    boolean secondPlayer() {
        return false;
    }

    // ---- the received light (the packets) ----

    static long key(int cx, int cz) {
        return ((long) cx << 32) ^ (cz & 0xFFFFFFFFL);
    }

    void feed(int cx, int cz, boolean full, int mask, int upper, byte[] d, int off) {
        int n = Integer.bitCount(mask & 0xFFFF);
        int nu = Integer.bitCount(upper & 0xFFFF);
        byte[][][] ch = sent.get(key(cx, cz));
        if (full || ch == null) {
            ch = new byte[2][16][];
            if (full && mask == 0) {
                sent.remove(key(cx, cz));
                return;
            }
            sent.put(key(cx, cz), ch);
        }
        int blk = off + 4096 * n + 2048 * n;
        int sky = blk + 2048 * n;
        int k = 0;
        for (int s = 0; s < 16; s++) {
            if ((mask >> s & 1) == 0) continue;
            ch[0][s] = java.util.Arrays.copyOfRange(d, blk + 2048 * k, blk + 2048 * (k + 1));
            ch[1][s] = java.util.Arrays.copyOfRange(d, sky + 2048 * k, sky + 2048 * (k + 1));
            k++;
        }
    }

    static byte[] inflate(byte[] z, int zoff, int zlen, int max) throws Exception {
        Inflater inf = new Inflater();
        inf.setInput(z, zoff, zlen);
        byte[] out = new byte[max];
        int got = inf.inflate(out);
        inf.end();
        return java.util.Arrays.copyOf(out, got);
    }

    void hear(Packet p) {
        try {
            int id = p.getId();
            if (id != 51 && id != 56) return;
            ByteArrayOutputStream bo = new ByteArrayOutputStream();
            p.write(new DataOutputStream(bo));
            DataInputStream in = new DataInputStream(new ByteArrayInputStream(bo.toByteArray()));
            if (id == 51) {
                int cx = in.readInt(), cz = in.readInt();
                boolean full = in.readBoolean();
                int mask = in.readShort() & 0xFFFF, upper = in.readShort() & 0xFFFF;
                int zl = in.readInt();
                byte[] z = new byte[zl];
                in.readFully(z);
                int n = Integer.bitCount(mask);
                byte[] d = inflate(z, 0, zl, 12288 * n + 2048 * Integer.bitCount(upper) + 256 + 16);
                feed(cx, cz, full, mask, upper, d, 0);
            } else {
                int cnt = in.readShort();
                int zl = in.readInt();
                boolean light = in.readBoolean();
                byte[] z = new byte[zl];
                in.readFully(z);
                byte[] d = inflate(z, 0, zl, 196864 * Math.max(cnt, 1));
                int off = 0;
                for (int i = 0; i < cnt; i++) {
                    int cx = in.readInt(), cz = in.readInt();
                    int mask = in.readShort() & 0xFFFF, upper = in.readShort() & 0xFFFF;
                    int n = Integer.bitCount(mask), nu = Integer.bitCount(upper);
                    int len = 8192 * n + 256 + 2048 * nu + (light ? 2048 * n : 0);
                    feed(cx, cz, true, mask, upper, d, off);
                    off += len;
                }
            }
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    // ---- the reference relight ----

    /** The loaded region: chunk rectangle [ox, ox + w) x [oz, oz + w). */
    int ox, oz, w;
    WorldChunk[] chunks;
    short[] ids; // [(y * W + z) * W + x] over the region's blocks; -1 = chunk not loaded
    int[] hm;    // recomputed height per column
    byte[][] ref = new byte[2][];

    int bw() {
        return w * 16;
    }

    int at(int x, int y, int z) { // x, z relative to the region
        return (y * bw() + z) * bw() + x;
    }

    static int opacityOf(int id) {
        int v = Block.OPACITIES[id];
        if (v >= 15 && Block.LIGHT[id] > 0) v = 1;
        if (v < 1) v = 1;
        return v;
    }

    void load(Ctx c, int pcx, int pcz) {
        ox = pcx - R;
        oz = pcz - R;
        w = 2 * R + 1;
        chunks = new WorldChunk[w * w];
        int bw = bw();
        ids = new short[256 * bw * bw];
        java.util.Arrays.fill(ids, (short) -1);
        hm = new int[bw * bw];
        for (int a = 0; a < w; a++) {
            for (int b = 0; b < w; b++) {
                if (!c.world.chunkCache.hasChunk(ox + a, oz + b)) continue;
                WorldChunk ch = c.world.chunkCache.getChunk(ox + a, oz + b);
                chunks[a * w + b] = ch;
                for (int lx = 0; lx < 16; lx++) {
                    for (int lz = 0; lz < 16; lz++) {
                        int x = a * 16 + lx, z = b * 16 + lz;
                        for (int y = 0; y < 256; y++) ids[at(x, y, z)] = (short) ch.getBlockAt(lx, y, lz);
                        int h = 0;
                        for (int y = 255; y >= 0; y--) {
                            if (Block.OPACITIES[ids[at(x, y, z)]] != 0) {
                                h = y + 1;
                                break;
                            }
                        }
                        hm[z * bw + x] = h;
                    }
                }
            }
        }
    }

    boolean loadedAt(int a, int b) {
        return a >= 0 && b >= 0 && a < w && b < w && chunks[a * w + b] != null;
    }

    boolean interior(int a, int b) {
        for (int da = -1; da <= 1; da++) for (int db = -1; db <= 1; db++) if (!loadedAt(a + da, b + db)) return false;
        return true;
    }

    static final int[] DX = {-1, 1, 0, 0, 0, 0}, DY = {0, 0, -1, 1, 0, 0}, DZ = {0, 0, 0, 0, -1, 1};

    /** The least fixed point of World.findLight, over the loaded blocks (sky: sources at y >= recomputed height). */
    void relight(int kind) {
        int bw = bw();
        byte[] L = new byte[256 * bw * bw];
        int[] q = new int[1 << 22];
        int head = 0, tail = 0; // circular
        int mask = q.length - 1;
        for (int y = 0; y < 256; y++) {
            for (int z = 0; z < bw; z++) {
                for (int x = 0; x < bw; x++) {
                    int i = at(x, y, z);
                    int id = ids[i];
                    if (id < 0) continue;
                    int v = 0;
                    if (kind == 0) {
                        int h = hm[z * bw + x];
                        if (y >= h) {
                            L[i] = 15;
                            // a source is queued only where a neighbour is not one (below, or a column with a higher height)
                            boolean edge = y == h;
                            for (int d = 0; d < 4 && !edge; d++) {
                                int nx = x + (d == 0 ? -1 : d == 1 ? 1 : 0), nz = z + (d == 2 ? -1 : d == 3 ? 1 : 0);
                                if (nx < 0 || nz < 0 || nx >= bw || nz >= bw) continue;
                                if (ids[at(nx, y, nz)] >= 0 && hm[nz * bw + nx] > y) edge = true;
                            }
                            if (edge) v = 15;
                        }
                    } else {
                        v = Block.LIGHT[id];
                        if (opacityOf(id) >= 15) v = 0;
                    }
                    if (v > 0) {
                        L[i] = (byte) v;
                        if (tail - head > mask) throw new IllegalStateException("queue");
                        q[tail++ & mask] = i;
                    }
                }
            }
        }
        while (head < tail) {
            int i = q[head++ & mask];
            int x = i % bw, z = i / bw % bw, y = i / bw / bw;
            int l = L[i];
            if (l <= 1) continue;
            for (int d = 0; d < 6; d++) {
                int nx = x + DX[d], ny = y + DY[d], nz = z + DZ[d];
                if (nx < 0 || nz < 0 || nx >= bw || nz >= bw || ny < 0 || ny > 255) continue;
                int ni = at(nx, ny, nz);
                int id = ids[ni];
                if (id < 0) continue;
                int v = opacityOf(id);
                if (v >= 15) continue;
                int cand = l - v;
                if (cand > L[ni]) {
                    L[ni] = (byte) cand;
                    if (tail - head > mask) throw new IllegalStateException("queue");
                    q[tail++ & mask] = ni;
                }
            }
        }
        ref[kind] = L;
    }

    static final class Stat {
        int count, sumAbs, maxAbs, open, d1, d5, d16, tree;
        int[] edge = new int[8];
        int samples;
        java.util.TreeMap<Integer, Integer> ids = new java.util.TreeMap<Integer, Integer>();
    }

    int value(WorldChunk ch, int kind, int lx, int y, int lz) {
        return ch.getLightAt(kind == 0 ? LightType.SKY : LightType.BLOCK, lx, y, lz);
    }

    int received(byte[][][] sc, int kind, int lx, int y, int lz, int hmY) {
        byte[] sec = sc[kind == 0 ? 1 : 0][y >> 4];
        if (sec == null) return kind == 0 ? (y >= hmY ? 15 : 0) : 0;
        int idx = (y & 15) << 8 | lz << 4 | lx;
        int b = sec[idx >> 1];
        return (idx & 1) == 0 ? b & 15 : b >> 4 & 15;
    }

    boolean treeNear(int x, int y, int z) {
        for (int d = -1; d < 6; d++) {
            int nx = d < 0 ? x : x + DX[d], ny = d < 0 ? y : y + DY[d], nz = d < 0 ? z : z + DZ[d];
            if (nx < 0 || nz < 0 || nx >= bw() || nz >= bw() || ny < 0 || ny > 255) continue;
            int id = ids[at(nx, ny, nz)];
            if (id == 17 || id == 18) return true;
        }
        return false;
    }

    /** The cells whose stored light is wrong, in order (x, y, z in the world; kind). */
    final List<int[]> wrong = new ArrayList<int[]>();

    void analyze(Ctx c, int t, int tag, boolean withSent) {
        int bw = bw();
        wrong.clear();
        int loaded = 0, inner = 0, sentChunks = 0;
        for (int a = 0; a < w; a++) for (int b = 0; b < w; b++) if (chunks[a * w + b] != null) loaded++;
        List<String> body = new ArrayList<String>();
        Stat[][][] st = new Stat[2][2][2]; // [set][kind][dir]
        for (int s = 0; s < 2; s++) for (int k = 0; k < 2; k++) for (int d = 0; d < 2; d++) st[s][k][d] = new Stat();
        long cells = 0;
        for (int a = 0; a < w; a++) {
            for (int b = 0; b < w; b++) {
                if (!interior(a, b)) continue;
                inner++;
                WorldChunk ch = chunks[a * w + b];
                int cx = ox + a, cz = oz + b;
                byte[][][] sc = withSent ? sent.get(key(cx, cz)) : null;
                if (sc != null) sentChunks++;
                int hmWrong = 0;
                int[][] cnt = new int[2][4]; // [set][sky dark, sky bright, blk dark, blk bright]
                for (int lz = 0; lz < 16; lz++) {
                    for (int lx = 0; lx < 16; lx++) {
                        int x = a * 16 + lx, z = b * 16 + lz;
                        int hr = hm[z * bw + x];
                        if (ch.heightMap[lz << 4 | lx] != hr) hmWrong++;
                        int edge = Math.min(Math.min(lx, 15 - lx), Math.min(lz, 15 - lz));
                        for (int y = 0; y < 256; y++) {
                            cells++;
                            for (int kind = 0; kind < 2; kind++) {
                                int r = ref[kind][at(x, y, z)];
                                for (int set = 0; set < 2; set++) {
                                    int v;
                                    if (set == 0) v = value(ch, kind, lx, y, lz);
                                    else if (sc != null) v = received(sc, kind, lx, y, lz, hr);
                                    else continue;
                                    if (v == r) continue;
                                    int dir = v < r ? 0 : 1;
                                    Stat s = st[set][kind][dir];
                                    int ab = Math.abs(v - r);
                                    s.count++;
                                    s.sumAbs += ab;
                                    s.maxAbs = Math.max(s.maxAbs, ab);
                                    s.edge[Math.min(edge, 7)]++;
                                    int dep = hr - y;
                                    if (dep <= 0) s.open++;
                                    else if (dep <= 4) s.d1++;
                                    else if (dep <= 15) s.d5++;
                                    else s.d16++;
                                    if (treeNear(x, y, z)) s.tree++;
                                    s.ids.merge((int) ids[at(x, y, z)], 1, Integer::sum);
                                    cnt[set][kind * 2 + dir]++;
                                    if (s.samples < SAMPLES) {
                                        s.samples++;
                                        body.add("losample i:" + tag + " i:" + set + " i:" + kind + " i:" + ((ox << 4) + x) + " i:" + y + " i:" + ((oz << 4) + z)
                                                + " i:" + v + " i:" + r + " i:" + ids[at(x, y, z)] + " i:" + hr + " i:" + ch.heightMap[lz << 4 | lx]);
                                    }
                                    if (set == 0) wrong.add(new int[] {(ox << 4) + x, y, (oz << 4) + z, kind});
                                }
                            }
                        }
                    }
                }
                c.lines.add("lochunk i:" + tag + " i:" + cx + " i:" + cz + " i:" + hmWrong + " i:" + cnt[0][0] + " i:" + cnt[0][1] + " i:" + cnt[0][2] + " i:" + cnt[0][3]
                        + " i:" + (sc != null ? 1 : 0) + " i:" + cnt[1][0] + " i:" + cnt[1][1] + " i:" + cnt[1][2] + " i:" + cnt[1][3]);
            }
        }
        c.lines.add("lohead i:" + tag + " i:" + loaded + " i:" + inner + " i:" + cells + " i:" + sentChunks);
        for (int s = 0; s < 2; s++) {
            for (int k = 0; k < 2; k++) {
                for (int d = 0; d < 2; d++) {
                    Stat x = st[s][k][d];
                    StringBuilder sb = new StringBuilder("lohist i:" + tag + " i:" + s + " i:" + k + " i:" + d + " i:" + x.count + " i:" + x.sumAbs + " i:" + x.maxAbs);
                    for (int e : x.edge) sb.append(" i:").append(e);
                    sb.append(" i:").append(x.open).append(" i:").append(x.d1).append(" i:").append(x.d5).append(" i:").append(x.d16).append(" i:").append(x.tree);
                    c.lines.add(sb.toString());
                    if (x.count > 0) {
                        StringBuilder si = new StringBuilder("loid i:" + tag + " i:" + s + " i:" + k + " i:" + d);
                        for (Map.Entry<Integer, Integer> e : x.ids.entrySet()) si.append(" i:").append(e.getKey()).append(" i:").append(e.getValue());
                        c.lines.add(si.toString());
                    }
                }
            }
        }
        c.lines.addAll(body);
    }

    void dump(Ctx c, int t) {
        int pcx = MathHelper.floor(c.p.x) >> 4, pcz = MathHelper.floor(c.p.z) >> 4;
        load(c, pcx, pcz);
        relight(0);
        relight(1);
        analyze(c, t, t, true);
        if (t == LAST) {
            // a vanilla block update at every wrong cell (updateLight of the cell's light type), then the same analysis
            int forced = wrong.size();
            List<int[]> cells = new ArrayList<int[]>(wrong);
            for (int[] e : cells) c.world.updateLight(e[3] == 0 ? LightType.SKY : LightType.BLOCK, e[0], e[1], e[2]);
            int before = forced;
            load(c, pcx, pcz);
            relight(0);
            relight(1);
            analyze(c, t, 1000 + t, false);
            c.lines.add("lofix i:" + t + " i:" + forced + " i:" + before + " i:" + wrong.size());
        }
    }

    void before(Ctx c) throws Exception {
        if (!tapped) {
            tapped = true;
            c.conn.tap = new java.util.function.Consumer<Packet>() {
                public void accept(Packet p) {
                    hear(p);
                }
            };
        }
        if (c.i == 1) {
            x0 = c.p.x;
            y0 = c.p.y;
            z0 = c.p.z;
            PlayerProbe.queue(c.conn, c.lines, 1, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            c.world.getGameRules().set("doMobSpawning", "false");
        } else {
            int t = Math.max(Math.min(c.i, 281) - 200, 0);
            double x = x0 + 3.0 * t;
            double y = y0 + 40;
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(x, c.i < 200 ? y0 : y, (c.i < 200 ? y0 : y) + 1.62, z0, 0.0F, 0.0F, c.i < 200));
        }
        if (c.i == 2) {
            c.p.setGameMode(net.minecraft.world.WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:2 i:1");
        }
        for (int d : DUMPS) {
            if (c.i == d) dump(c, d);
        }
    }
}
