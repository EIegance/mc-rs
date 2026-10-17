package oracle;

/**
 * Variant "savesoak" (B2, saves and chunk unloading): the bordersoak contraption (hopper chains, rail lanes with hopper / chest /
 * rideable carts, a repeater-ring clock whose sticky piston pushes a row across the chunk border, sand / gravel columns, water and
 * lava, a seeded random contraption, waves of mobs, items, boats and carts) built 400 blocks east of the spawn, where no spawn chunk
 * keeps it in memory, by an operator who flies there with {@code /tp} (as tpfar). Then:
 * <ul>
 * <li>260: {@code save-all} on the console in the middle of it (pistons extending, items and carts in flight);
 * <li>300: {@code /tp} back to the spawn: the 21 x 21 chunks round the contraption leave the player's view and are unloaded and
 *     saved (entities, block entities, pending ticks) over the next ticks; the probe touches nothing there (its snapshots skip
 *     unloaded chunks);
 * <li>400: {@code /tp} back: the chunks are read from the files again (pistons, items, boats, carts and mobs resume);
 * <li>600: another {@code save-all}; 640 away again, 740 back; the box is compared tick by tick throughout (a cell keeps its last
 *     loaded value while its chunk is out: a reload that changed anything shows).
 * </ul>
 * A second player joins at 40 and stays at the spawn (which keeps the spawn area loaded).
 */
class ScenarioSavesoak extends ScenarioBordersoak {
    int sx, sy, sz;
    double spx, spy, spz;
    int destX, destZ;

    long seed() {
        return 4401L;
    }

    int ticks() {
        return 1000;
    }

    int t0() {
        return 20;
    }

    /** Windows (first tick away, first tick after it) in which the area is out. */
    int[][] windows() {
        return new int[][]{{300, 410}, {640, 750}};
    }

    /** Ticks of the console's save-all. */
    int[] saves() {
        return new int[]{260, 600};
    }

    boolean away(Ctx c) {
        for (int[] w : windows()) {
            if (c.i >= w[0] - 1 && c.i < w[1]) return true;
        }
        return false;
    }

    void corner(Ctx c) {
        // (the player is at the destination now: the spawn was taken at 2)
        px = destX;
        pz = destZ;
        py = 100;
        BX = ((px + 15) >> 4) << 4;
        BZ = ((pz + 8) >> 4) << 4;
    }

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        putLate(c, x, y, z, id, meta, 2);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) putLate(c, x, y, z, id, 0, 2);
    }

    /** The cells of the loaded chunks only (a chunk read by {@code getBlock} would be loaded again). */
    void snapshot(Ctx c, boolean record) {
        StringBuilder sb = new StringBuilder();
        int n = 0;
        for (int x = bx0; x <= bx1; x++) {
            for (int y = by0; y <= by1; y++) {
                for (int z = bz0; z <= bz1; z++) {
                    if (!c.world.chunkCache.hasChunk(x >> 4, z >> 4)) continue;
                    int idx = ((x - bx0) * bh + (y - by0)) * bd + (z - bz0);
                    int v = cell(c, x, y, z);
                    if (v != prev[idx]) {
                        n++;
                        sb.append(" i:").append(idx).append(" i:").append(v);
                        prev[idx] = v;
                    }
                }
            }
        }
        if (record && n > 0) c.lines.add("cdelta i:" + c.i + " i:" + n + sb);
    }

    /** Nothing is edited while the area is out. */
    void runSched(Ctx c) {
        if (away(c)) {
            for (java.util.Iterator<int[]> it = sched.iterator(); it.hasNext(); ) {
                if (it.next()[0] == c.i) it.remove();
            }
            return;
        }
        super.runSched(c);
    }

    void command(Ctx c, int tick, String line) {
        if (c.i != tick) return;
        c.server.queueCommand(line, c.server);
        c.lines.add("console i:" + c.i + " " + units(line));
    }

    void chat(Ctx c, int tick, String line) throws Exception {
        if (c.i == tick) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.ChatMessagePacket(line));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 208);
        if (i == 2) {
            spx = c.p.x;
            spy = c.p.y;
            spz = c.p.z;
            sx = net.minecraft.util.math.MathHelper.floor(spx);
            sz = net.minecraft.util.math.MathHelper.floor(spz);
            destX = sx + 400;
            destZ = sz;
        }
        if (i >= 41) {
            net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
            if (i == 41) {
                PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
            } else {
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeBoolean(true);
                net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue2(c.conn2, c.lines, i, mv);
            }
        }
        command(c, 3, "op probe");
        chat(c, 4, "/gamemode 1");
        if (i == 6) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream out = new java.io.DataOutputStream(bo);
            out.writeByte(1 | 2 | 4 | 8);
            out.writeFloat(0.05F);
            out.writeFloat(0.1F);
            net.minecraft.network.packet.Packet ab = new net.minecraft.network.packet.PlayerAbilitiesPacket();
            ab.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, ab);
        }
        chat(c, 8, "/tp probe " + (sx + 400) + " 140 " + sz);
        super.before(c);
        for (int t : saves()) command(c, t, "save-all");
        String home = "/tp probe " + spx + " " + spy + " " + spz;
        String dest = "/tp probe " + (sx + 400) + " 140 " + sz;
        java.util.List<Integer> answers = new java.util.ArrayList<Integer>();
        answers.add(9);
        for (int[] w : windows()) {
            chat(c, w[0], home);
            chat(c, w[1] - 10, dest);
            answers.add(w[0] + 1);
            answers.add(w[1] - 9);
        }
        // the client answers each teleport with its position (the server moves the chunk watchers when a position packet comes in)
        if (answers.contains(i)) answerTeleport(c);
    }
}

/**
 * Variant "savesoak2": the same with other seeds and timings - the area goes out while the pistons are mid-stroke (60 ticks after the
 * first save, short absences of 25 and 40 ticks, three of them) and the saves come right before and during an absence.
 */
final class ScenarioSavesoak2 extends ScenarioSavesoak {
    long seed() {
        return 4402L;
    }

    int ticks() {
        return 900;
    }

    int airPercent() {
        return 35;
    }

    int toggleEvery() {
        return 1;
    }

    int[][] windows() {
        return new int[][]{{237, 262}, {330, 370}, {451, 480}};
    }

    int[] saves() {
        return new int[]{236, 331, 700};
    }
}
