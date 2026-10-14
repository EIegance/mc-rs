package screens;

import java.io.File;
import java.io.FileOutputStream;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.math.BigInteger;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Properties;
import java.util.Random;
import java.util.concurrent.atomic.AtomicLong;

import net.minecraft.client.Minecraft;
import net.minecraft.client.entity.particle.Particle;
import net.minecraft.client.ParticleManager;
import net.minecraft.util.math.Box;
import oracle.Names;

/**
 * Particles of a scene (D178): {@code p<N>=<name> x y z vx vy vz [age=A] [fresh=1]} (fresh: not ticked yet, lastX / Y / Z stay 0 as the constructor left them) (the factory name of
 * {@code WorldRenderer.tryAddParticle}), {@code p<N>=break x y z} ({@code ParticleManager.handleBlockBreaking} of the block
 * there, the 2001 world event) and {@code p<N>=mine x y z face} ({@code handleBlockMining}, the block being hit). The keys
 * {@code pmath} / {@code pmgr} / {@code pworld} seed {@code Math.random()}, the manager's own Random and the client world's before the first particle is made.
 *
 * A particle's constructor draws from its entity's own unseeded {@code Random} ({@code new Random()}: the seed is
 * {@code seedUniquifier() ^ System.nanoTime()}), so the seeds are recovered afterwards: the Random's state is run backwards
 * through the LCG for every possible number of draws, and the one whose seed matches the uniquifier sequence and the
 * nanoTime window of the call is the particle's. The seeds are written to particles.txt (the Rust side makes the same
 * particles from them, drawing in the same order). The particles are frozen as constructed: every primitive field is
 * restored after each client tick (the age from the line), so the frame shows the state the constructor made.
 */
final class SceneParticles {
    static final class Spec {
        final int index;
        final String name;
        final String[] nums;
        final Map<String, String> kv = new LinkedHashMap<String, String>();

        Spec(int index, String line) {
            this.index = index;
            String[] t = line.trim().split("\\s+");
            this.name = t[0];
            List<String> n = new ArrayList<String>();
            for (int i = 1; i < t.length; i++) {
                int eq = t[i].indexOf('=');
                if (eq < 0) {
                    n.add(t[i]);
                } else {
                    kv.put(t[i].substring(0, eq), t[i].substring(eq + 1));
                }
            }
            this.nums = n.toArray(new String[0]);
        }

        double d(int i) {
            return Double.parseDouble(nums[i]);
        }
    }

    private static final class Frozen {
        Particle p;
        int age;
        final Map<Field, Object> fields = new LinkedHashMap<Field, Object>();
        double[] box;
        long seed;
        int draws;
    }

    private final List<Spec> specs = new ArrayList<Spec>();
    private final List<Frozen> frozen = new ArrayList<Frozen>();
    private boolean created;
    private ParticleManager pmRef;

    static final long MASK = (1L << 48) - 1;
    static final long MULT = 0x5DEECE66DL;

    SceneParticles(Properties scene) {
        for (int n = 1; scene.getProperty("p" + n) != null; n++) {
            specs.add(new Spec(n, scene.getProperty("p" + n)));
        }
    }

    boolean any() {
        return !specs.isEmpty();
    }

    boolean created() {
        return created;
    }

    @SuppressWarnings("unchecked")
    private static List<Particle>[] layers(ParticleManager pm) throws Exception {
        return (List<Particle>[]) Names.field(ParticleManager.class, "particles").get(pm);
    }

    private static List<Particle> all(ParticleManager pm) throws Exception {
        List<Particle> out = new ArrayList<Particle>();
        for (List<Particle> l : layers(pm)) {
            out.addAll(l);
        }
        return out;
    }

    private static Object g(Particle p, String n) throws Exception {
        return Names.field(Particle.class, n).get(p);
    }

    /** Makes the scene's particles (once), recovers their seeds and freezes them. */
    void create(Minecraft mc, Properties scene) throws Exception {
        created = true;
        ParticleManager pm = mc.particleManager;
        this.pmRef = pm;
        Class<?> holder = Class.forName("java.lang.Math$RandomNumberGeneratorHolder");
        Field mf = holder.getDeclaredField("randomNumberGenerator");
        mf.setAccessible(true);
        Random math = (Random) mf.get(null);
        long mathSeed = Long.parseLong(scene.getProperty("pmath", "1111"));
        long mgrSeed = Long.parseLong(scene.getProperty("pmgr", "2222"));
        math.setSeed(mathSeed);
        ((Random) Names.field(ParticleManager.class, "random").get(pm)).setSeed(mgrSeed);
        ((Random) Names.field(net.minecraft.world.World.class, "random").get(mc.world)).setSeed(Long.parseLong(scene.getProperty("pworld", "3333")));
        Field uf = Random.class.getDeclaredField("seedUniquifier");
        uf.setAccessible(true);
        AtomicLong uniq = (AtomicLong) uf.get(null);
        int savedOption = mc.options.particles;
        mc.options.particles = Integer.parseInt(scene.getProperty("popt", "0"));
        try {
            for (Spec s : specs) {
                IdentityHashMap<Particle, Boolean> before = new IdentityHashMap<Particle, Boolean>();
                for (Particle p : all(pm)) {
                    before.put(p, true);
                }
                long u0 = uniq.get();
                long t0 = System.nanoTime();
                if (s.name.equals("break")) {
                    int x = (int) s.d(0), y = (int) s.d(1), z = (int) s.d(2);
                    // break x y z [id meta]: the 2001 world event comes after the block went, so the block is given
                    int id = s.nums.length > 3 ? (int) s.d(3) : mc.world.getBlock(x, y, z);
                    int meta = s.nums.length > 4 ? (int) s.d(4) : mc.world.getBlockMetadata(x, y, z);
                    pm.handleBlockBreaking(x, y, z, id, meta);
                } else if (s.name.equals("mine")) {
                    pm.handleBlockMining((int) s.d(0), (int) s.d(1), (int) s.d(2), (int) s.d(3));
                } else {
                    mc.worldRenderer.tryAddParticle(s.name, s.d(0), s.d(1), s.d(2), s.d(3), s.d(4), s.d(5));
                }
                long t1 = System.nanoTime();
                int added = 0;
                for (Particle p : all(pm)) {
                    if (before.containsKey(p)) {
                        continue;
                    }
                    Frozen f = new Frozen();
                    f.p = p;
                    f.age = Integer.parseInt(s.kv.containsKey("age") ? s.kv.get("age") : "0");
                    recover(f, u0, t0, t1);
                    snapshot(f);
                    if (!s.kv.containsKey("fresh")) {
                        // as after the particle's first tick: lastX / Y / Z (what render interpolates from) are its position. A fresh
                        // particle's are 0 (the constructor sets prevX, not lastX), so its first frame draws it at the world's origin
                        Class<?> ec = net.minecraft.entity.Entity.class;
                        f.fields.put(Names.field(ec, "lastX"), f.p.x);
                        f.fields.put(Names.field(ec, "lastY"), f.p.y);
                        f.fields.put(Names.field(ec, "lastZ"), f.p.z);
                    }
                    frozen.add(f);
                    added++;
                }
                System.out.println("SceneParticles: p" + s.index + " " + s.name + " made " + added + " particle(s)");
                if (added == 0) {
                    throw new IllegalStateException("p" + s.index + " (" + s.name + ") made no particle");
                }
            }
        } finally {
            mc.options.particles = savedOption;
        }
    }

    /** Runs the entity Random's state back through the LCG until a seed of the uniquifier sequence and the time window fits. */
    private static void recover(Frozen f, long u0, long t0, long t1) throws Exception {
        Field sf = Random.class.getDeclaredField("seed");
        sf.setAccessible(true);
        long state = ((AtomicLong) sf.get(Names.field(net.minecraft.entity.Entity.class, "random").get(f.p))).get();
        long inv = BigInteger.valueOf(MULT).modInverse(BigInteger.ONE.shiftLeft(48)).longValue();
        long span = t1 - t0;
        long s = state;
        long foundSeed = 0;
        int foundDraws = -1;
        int matches = 0;
        for (int n = 0; n <= 200; n++) {
            long raw = (s ^ MULT) & MASK;
            long u = u0;
            for (int k = 1; k <= 400; k++) {
                u = u * 181783497276652981L;
                long nt = (raw ^ u) & MASK;
                if (((nt - (t0 & MASK)) & MASK) <= span) {
                    if (matches == 0) {
                        foundSeed = raw;
                        foundDraws = n;
                    }
                    matches++;
                }
            }
            s = ((s - 0xBL) * inv) & MASK;
        }
        if (matches != 1) {
            throw new IllegalStateException("seed recovery of " + Names.simpleName(f.p.getClass()) + ": " + matches + " candidates (window "
                + span + " ns)");
        }
        f.seed = foundSeed;
        f.draws = foundDraws;
    }

    private static void snapshot(Frozen f) throws Exception {
        for (Class<?> c = f.p.getClass(); c != null && c != Object.class; c = c.getSuperclass()) {
            for (Field fd : c.getDeclaredFields()) {
                if (Modifier.isStatic(fd.getModifiers()) || !fd.getType().isPrimitive()) {
                    continue;
                }
                fd.setAccessible(true);
                f.fields.put(fd, fd.get(f.p));
            }
        }
        Box b = f.p.shape;
        f.box = new double[] {b.minX, b.minY, b.minZ, b.maxX, b.maxY, b.maxZ};
    }

    /** After every client tick: the particles are as constructed (the age from the line). */
    void pin(Minecraft mc) throws Exception {
        List<Particle> alive = all(mc.particleManager);
        for (Frozen f : frozen) {
            boolean in = false;
            for (Particle p : alive) {
                in |= p == f.p;
            }
            if (!in) {
                throw new IllegalStateException(Names.simpleName(f.p.getClass()) + " left the particle manager (lifetime " + g(f.p, "lifetime") + ")");
            }
            for (Map.Entry<Field, Object> e : f.fields.entrySet()) {
                e.getKey().set(f.p, e.getValue());
            }
            Box b = f.p.shape;
            b.minX = f.box[0];
            b.minY = f.box[1];
            b.minZ = f.box[2];
            b.maxX = f.box[3];
            b.maxY = f.box[4];
            b.maxZ = f.box[5];
            Names.field(Particle.class, "age").setInt(f.p, f.age);
        }
    }

    private String removedFlags() throws Exception {
        StringBuilder b = new StringBuilder();
        for (Frozen f : frozen) {
            b.append(Names.field(net.minecraft.entity.Entity.class, "removed").getBoolean(f.p)).append(' ');
        }
        return b.toString();
    }

    /** particles.txt: per particle in creation order, its entity Random's seed and what it made of it. */
    void write(File file) throws Exception {
        System.out.println("SceneParticles: camera dx " + net.minecraft.client.render.Camera.dx + " dy " + net.minecraft.client.render.Camera.dy + " dz " + net.minecraft.client.render.Camera.dz + " fw " + net.minecraft.client.render.Camera.forwards + " sw " + net.minecraft.client.render.Camera.sideways + " cam " + net.minecraft.client.entity.particle.Particle.cameraX + " " + net.minecraft.client.entity.particle.Particle.cameraY + " " + net.minecraft.client.entity.particle.Particle.cameraZ);
        System.out.println("SceneParticles: manager holds " + all(pmRef).size() + " particle(s); removed flags " + removedFlags());
        Writer w = new OutputStreamWriter(new FileOutputStream(file), "UTF-8");
        for (Frozen f : frozen) {
            w.write(f.seed + " " + f.age + " " + Names.simpleName(f.p.getClass()) + " draws " + f.draws + " lifetime " + g(f.p, "lifetime")
                + " size " + g(f.p, "size") + " pos " + f.p.x + " " + f.p.y + " " + f.p.z + " rgba " + g(f.p, "red") + " " + g(f.p, "green") + " " + g(f.p, "blue")
                + " " + g(f.p, "alpha") + "\n");
        }
        w.close();
    }
}
