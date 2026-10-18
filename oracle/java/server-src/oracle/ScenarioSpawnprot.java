package oracle;

import java.util.ArrayList;
import java.util.List;
import java.util.TreeMap;
import java.util.TreeSet;

import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "spawnprot" (S4, G4): {@code DedicatedServer.isSpawnProtected} and {@code World.canModify}. The dedicated server refuses a
 * non-operator's dig start, block use (every item's {@code useOn}) and the water / lily pad / glass bottle / spawn egg uses within
 * {@code spawn-protection} blocks (Chebyshev distance, {@code Math.max(|dx|, |dz|) <= radius}) of the world spawn point in the
 * overworld, unless the operator list is empty, the radius is not positive or the player is an operator.
 *
 * <p>The world spawn point is moved (recorded as {@code wspawn i:tick i:x i:y i:z}) to the block a player stands on, and a stage
 * around it (a stone floor, air above; {@code put}/{@code fill} at 2, {@code putlate} later) gets, for every spot at the distances
 * {0, r-1, r, r+1, r+2} along the four axes and a few diagonals: a torch dug, a lever and a door used, a chest opened, leaves dug, stone
 * placed, bone meal on grass, flint and steel then the fire put out, and (on the +x axis) a water bucket, a lily pad, a glass bottle.
 * The rounds change who is protected: no operators (control), only probe2 (probe is protected), probe and probe2 (nobody), then the
 * second player (joined at 40) with the spawn moved to it: protected (probe is the only operator), then an operator too.
 * The static {@code Item.random} is pinned at 1; the operator changes are console lines ({@code console i:tick u:hex}). The second player's
 * stacks are {@code give2 i:tick i:slot i:id i:count i:damage}.
 */
final class ScenarioSpawnprot extends CmdBase {
    interface Step {
        void run(Ctx c) throws Exception;
    }

    final TreeMap<Integer, List<Step>> sched = new TreeMap<Integer, List<Step>>();
    int t;
    int radius;

    boolean enbt() {
        return false;
    }

    void at(Step s) {
        List<Step> l = sched.get(t);
        if (l == null) {
            l = new ArrayList<Step>();
            sched.put(t, l);
        }
        l.add(s);
    }

    void next() {
        t++;
    }

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    PlayerEntity who(Ctx c, boolean two) {
        return two ? ScenarioPvp.second(c) : c.p;
    }

    void send(Ctx c, boolean two, net.minecraft.network.packet.Packet pk) throws Exception {
        if (two) PlayerProbe.queue2(c.conn2, c.lines, c.i, pk);
        else PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    /** A block set between ticks (flags 2, as the stage test replays `putlate`). */
    void setLate(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void giveTo(Ctx c, boolean two, int slot, int id, int count, int damage) {
        if (!two) {
            give(c, slot, id, count, damage);
        } else {
            net.minecraft.item.ItemStack s = new net.minecraft.item.ItemStack(id, count, damage);
            ScenarioPvp.second(c).inventory.items[slot] = s;
            c.lines.add("give2 i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage);
        }
    }

    void slot(Ctx c, boolean two, int slot) throws Exception {
        send(c, two, new net.minecraft.network.packet.SelectSlotPacket(slot));
    }

    void dig(Ctx c, boolean two, int action, int x, int y, int z) throws Exception {
        send(c, two, PlayerProbe.hand(action, x, y, z, 1));
    }

    /** A right-click on a block's face with the stack in hand (item -1: none). */
    void useOn(Ctx c, boolean two, int x, int y, int z, int face, int item, int count, int damage) throws Exception {
        send(c, two, PlayerProbe.use(x, y, z, face, item, count, damage, 0.5F, 1.0F, 0.5F));
    }

    /** The client looks at a point (a move packet at its position with the new angles), then right-clicks in the air. */
    void useAir(Ctx c, boolean two, double tx, double ty, double tz, int item, int count, int damage) throws Exception {
        PlayerEntity p = who(c, two);
        double dx = tx - p.x, dy = ty - (p.y + 1.62), dz = tz - p.z;
        float yaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
        float pitch = (float) (-Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)) * 180.0 / Math.PI);
        send(c, two, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, yaw, pitch, true));
        send(c, two, PlayerProbe.use(-1, -1, -1, 255, item, count, damage, 0.5F, 0.5F, 0.5F));
    }

    /** The distances along the axes: {0, r-1, r, r+1, r+2} (and 1, 5 for a large radius), within the reach of a player at the spawn. */
    int[] distances() {
        TreeSet<Integer> d = new TreeSet<Integer>();
        d.add(0);
        for (int k = radius - 1; k <= radius + 2; k++) if (k >= 0 && k <= 5) d.add(k);
        if (radius >= 6) {
            d.add(1);
            d.add(3);
            d.add(5);
        }
        int[] r = new int[d.size()];
        int k = 0;
        for (int v : d) r[k++] = v;
        return r;
    }

    /** The spots (dx, dz) from the spawn, and for the first few the heavy actions (the +x axis). */
    List<int[]> spots() {
        List<int[]> l = new ArrayList<int[]>();
        for (int d : distances()) {
            l.add(new int[]{d, 0});
            if (d > 0) {
                l.add(new int[]{-d, 0});
                l.add(new int[]{0, d});
                l.add(new int[]{0, -d});
            }
        }
        int[][] diag = {{radius, radius}, {radius + 1, radius}, {radius, -(radius + 1)}, {-radius, radius + 1}};
        for (int[] g : diag) {
            if (Math.abs(g[0]) <= 4 && Math.abs(g[1]) <= 4 && (g[0] != 0 || g[1] != 0) && Math.max(Math.abs(g[0]), Math.abs(g[1])) > 0) {
                boolean dup = false;
                for (int[] s : l) if (s[0] == g[0] && s[1] == g[1]) dup = true;
                if (!dup) l.add(g);
            }
        }
        return l;
    }

    /** One round: every spot's actions by `two`, the spawn at (sx, py, sz). */
    void round(final boolean two, final int sx, final int py, final int sz, final boolean eggs) {
        for (final int[] s : spots()) {
            final int tx = sx + s[0], tz = sz + s[1];
            final boolean heavy = s[1] == 0 && s[0] >= 0 && s[0] <= 4;
            // leaves above the head: the dig starts now, finishes after the other actions of the spot
            at(new Step() {
                public void run(Ctx c) throws Exception {
                    slot(c, two, 0);
                    setLate(c, tx, py + 2, tz, 18, 0);
                    dig(c, two, 0, tx, py + 2, tz);
                }
            });
            final int finishAt = t + 12;
            // the empty hand: a torch dug at once
            next();
            at(new Step() {
                public void run(Ctx c) throws Exception {
                    setLate(c, tx, py, tz, 50, 5);
                    dig(c, two, 0, tx, py, tz);
                }
            });
            next();
            // a lever, used
            at(new Step() {
                public void run(Ctx c) throws Exception {
                    setLate(c, tx, py, tz, 69, 5);
                    useOn(c, two, tx, py, tz, 1, -1, 0, 0);
                }
            });
            next();
            // a door, used
            at(new Step() {
                public void run(Ctx c) throws Exception {
                    setLate(c, tx, py, tz, 64, 0);
                    setLate(c, tx, py + 1, tz, 64, 8);
                    useOn(c, two, tx, py, tz, 1, -1, 0, 0);
                }
            });
            next();
            // stone placed on the floor
            at(new Step() {
                public void run(Ctx c) throws Exception {
                    setLate(c, tx, py, tz, 0, 0);
                    setLate(c, tx, py + 1, tz, 0, 0);
                    slot(c, two, 1);
                    giveTo(c, two, 1, 1, 5, 0);
                    useOn(c, two, tx, py - 1, tz, 1, 1, 5, 0);
                }
            });
            next();
            // bone meal on grass
            at(new Step() {
                public void run(Ctx c) throws Exception {
                    setLate(c, tx, py, tz, 0, 0);
                    setLate(c, tx, py - 1, tz, 2, 0);
                    giveTo(c, two, 1, 351, 3, 15);
                    useOn(c, two, tx, py - 1, tz, 1, 351, 3, 15);
                }
            });
            next();
            // flint and steel: fire above the floor, put out by a dig start on the floor's top face
            at(new Step() {
                public void run(Ctx c) throws Exception {
                    setLate(c, tx, py, tz, 0, 0);
                    setLate(c, tx, py - 1, tz, 1, 0);
                    giveTo(c, two, 1, 259, 1, 0);
                    useOn(c, two, tx, py - 1, tz, 1, 259, 1, 0);
                }
            });
            next();
            at(new Step() {
                public void run(Ctx c) throws Exception {
                    dig(c, two, 0, tx, py - 1, tz);
                }
            });
            next();
            if (heavy) {
                // a chest opened with the empty hand (closed again by the next step)
                at(new Step() {
                    public void run(Ctx c) throws Exception {
                        setLate(c, tx, py, tz, 0, 0);
                        setLate(c, tx, py, tz, 54, 2);
                        slot(c, two, 0);
                        useOn(c, two, tx, py, tz, 1, -1, 0, 0);
                    }
                });
                next();
                at(new Step() {
                    public void run(Ctx c) throws Exception {
                        PlayerEntity p = who(c, two);
                        if (p.menu != p.playerMenu) send(c, two, new CloseInventoryMenuPacket(p.menu.networkId));
                        setLate(c, tx, py, tz, 0, 0);
                    }
                });
                next();
                // a water bucket emptied on the floor (the look at the floor's top face)
                at(new Step() {
                    public void run(Ctx c) throws Exception {
                        setLate(c, tx, py - 1, tz, 1, 0);
                        slot(c, two, 1);
                        giveTo(c, two, 1, 326, 1, 0);
                        useAir(c, two, tx + 0.5, py - 0.3, tz + 0.5, 326, 1, 0);
                    }
                });
                next();
                // (the water goes before it flows)
                at(new Step() {
                    public void run(Ctx c) throws Exception {
                        setLate(c, tx, py, tz, 0, 0);
                    }
                });
                next();
                // a lily pad on a water block
                at(new Step() {
                    public void run(Ctx c) throws Exception {
                        setLate(c, tx, py - 1, tz, 9, 0);
                        setLate(c, tx, py, tz, 0, 0);
                        giveTo(c, two, 1, 111, 2, 0);
                        useAir(c, two, tx + 0.5, py - 0.3, tz + 0.5, 111, 2, 0);
                    }
                });
                next();
                // a glass bottle filled from it
                at(new Step() {
                    public void run(Ctx c) throws Exception {
                        setLate(c, tx, py, tz, 0, 0);
                        giveTo(c, two, 1, 374, 2, 0);
                        useAir(c, two, tx + 0.5, py - 0.3, tz + 0.5, 374, 2, 0);
                    }
                });
                next();
                if (eggs) {
                    // a pig egg on the water
                    at(new Step() {
                        public void run(Ctx c) throws Exception {
                            giveTo(c, two, 1, 383, 1, 90);
                            useAir(c, two, tx + 0.5, py - 0.3, tz + 0.5, 383, 1, 90);
                        }
                    });
                    next();
                }
                at(new Step() {
                    public void run(Ctx c) throws Exception {
                        setLate(c, tx, py - 1, tz, 1, 0);
                        setLate(c, tx, py, tz, 0, 0);
                    }
                });
                next();
            }
            // the leaves' finish (action 2)
            t = Math.max(t, finishAt);
            at(new Step() {
                public void run(Ctx c) throws Exception {
                    slot(c, two, 0);
                    dig(c, two, 2, tx, py + 2, tz);
                }
            });
            next();
            // clean the spot
            at(new Step() {
                public void run(Ctx c) throws Exception {
                    setLate(c, tx, py + 2, tz, 0, 0);
                    setLate(c, tx, py + 1, tz, 0, 0);
                    setLate(c, tx, py, tz, 0, 0);
                    setLate(c, tx, py - 1, tz, 1, 0);
                }
            });
            next();
        }
    }

    void consoleAt(final String line) {
        at(new Step() {
            public void run(Ctx c) throws Exception {
                console(c, c.i, line);
            }
        });
        next();
        next();
    }

    boolean phase1;

    /** The first player's rounds, built at 2 (the stage is around the player). */
    void buildFirst(Ctx c) {
        final int sx = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), sz = MathHelper.floor(c.p.z);
        radius = c.server.getSpawnProtectionRadius();
        c.lines.add("sprot i:" + radius + " i:" + sx + " i:" + py + " i:" + sz);
        fill(c, sx - 7, py - 1, sz - 7, sx + 7, py - 1, sz + 7, 1);
        fill(c, sx - 7, py, sz - 7, sx + 7, py + 3, sz + 7, 0);
        t = 3;
        at(new Step() {
            public void run(Ctx c) throws Exception {
                c.world.getData().setSpawnPoint(sx, py, sz);
                c.lines.add("wspawn i:" + c.i + " i:" + sx + " i:" + py + " i:" + sz);
            }
        });
        next();
        round(false, sx, py, sz, false); // no operators: nothing is protected
        consoleAt("op probe2"); // probe2 is not online: probe is protected
        round(false, sx, py, sz, true);
        consoleAt("op probe"); // probe is an operator
        round(false, sx, py, sz, false);
        consoleAt("deop probe");
        consoleAt("deop probe2"); // empty again
        round(false, sx, py, sz, true);
        consoleAt("op nobody"); // protected again; the eggs of the last round were thrown into an empty list
        phaseTwoAt = t;
    }

    int phaseTwoAt;
    boolean builtSecond;

    /** The second player's rounds, built at 41: the spawn moves to it. */
    void buildSecond(Ctx c) {
        PlayerEntity p2 = ScenarioPvp.second(c);
        final int sx = MathHelper.floor(p2.x), py = MathHelper.floor(p2.y), sz = MathHelper.floor(p2.z);
        t = Math.max(phaseTwoAt, 44);
        // the stage of the second player: the floor and the air above it, between ticks
        at(new Step() {
            public void run(Ctx c) throws Exception {
                for (int x = sx - 7; x <= sx + 7; x++)
                    for (int z = sz - 7; z <= sz + 7; z++) {
                        setLate(c, x, py - 1, z, 1, 0);
                        for (int y = py; y <= py + 3; y++) setLate(c, x, y, z, 0, 0);
                    }
                c.world.getData().setSpawnPoint(sx, py, sz);
                c.lines.add("wspawn i:" + c.i + " i:" + sx + " i:" + py + " i:" + sz);
            }
        });
        next();
        round(true, sx, py, sz, true); // probe2 is not an operator
        consoleAt("op probe2");
        round(true, sx, py, sz, false); // probe2 is
    }

    void before(Ctx c) throws Exception {
        start(c);
        if (c.i == 2) buildFirst(c);
        if (c.i == 41) buildSecond(c);
        // the menu a chest opened for the first player is closed by the schedule; run what is due
        List<Step> due = sched.get(c.i);
        if (due != null) for (Step s : due) s.run(c);
    }
}
