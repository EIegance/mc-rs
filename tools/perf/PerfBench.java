package perf;

import java.io.File;
import java.io.FileInputStream;
import java.io.InputStreamReader;
import java.io.PrintWriter;
import java.lang.reflect.Field;
import java.net.Proxy;
import java.util.ArrayList;
import java.util.List;
import java.util.Properties;

import net.minecraft.client.Minecraft;
import net.minecraft.client.Session;
import net.minecraft.client.gui.ToastGui;
import net.minecraft.client.gui.screen.Screen;
import net.minecraft.client.gui.screen.menu.TitleScreen;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.gen.WorldGeneratorType;
import oracle.Names;

/**
 * Slice Q19: the original 1.6.4 client on a scripted camera path, timed per frame. The Rust client runs the same path
 * (crates/client/src/bench.rs, MC_BENCH_SPEC) from the same spec file, so the two are measured like for like.
 *
 * The spec (key=value): seed, save, view (the integrated server's view distance; vanilla fixes it at 10), x y z (the
 * start, the camera = the player's eye), warm (ticks standing at the start while the terrain fills), spin (ticks of the
 * 360 degree look-around), fly (ticks of flight, speed blocks per tick along flyyaw), width, height, mode
 * (bench: the CSV is written; gen: the world is generated along the path and saved, no CSV).
 * Per frame the CSV gets: frame number, bench tick, wall ms since the previous frame, ticks run in the frame, their ms,
 * the chunk updates of the last second. The player flies without collision, pinned to the path after every tick.
 */
public final class PerfBench extends Minecraft {
    private final Properties spec;
    private final File out;
    private int phase; // 0 boot, 1 world starting, 2 in world
    private int ticksInWorld;
    private int commandStep;
    private final List<String> commands = new ArrayList<String>();
    private final StringBuilder csv = new StringBuilder();
    private long lastFrame;
    private long lastCpu;
    private final java.lang.management.ThreadMXBean mx = java.lang.management.ManagementFactory.getThreadMXBean();
    private long tickNanos;
    private int ticksThisFrame;
    private int frameNo;
    private boolean done;
    private int endTick = -1;

    private int warm, spin, fly;
    private double speed, flyYaw;
    private double sx, sy, sz;

    private PerfBench(Session s, File gameDir, File assets, Properties spec, File out) {
        super(s, Integer.parseInt(spec.getProperty("width", "1280")), Integer.parseInt(spec.getProperty("height", "720")),
              false, false, gameDir, assets, new File(gameDir, "resourcepacks"), Proxy.NO_PROXY, "1.6.4");
        this.spec = spec;
        this.out = out;
        warm = Integer.parseInt(spec.getProperty("warm", "1200"));
        spin = Integer.parseInt(spec.getProperty("spin", "200"));
        fly = Integer.parseInt(spec.getProperty("fly", "400"));
        speed = Double.parseDouble(spec.getProperty("speed", "0.5"));
        flyYaw = Double.parseDouble(spec.getProperty("flyyaw", "-90"));
        sx = Double.parseDouble(spec.getProperty("x", "0.5"));
        sy = Double.parseDouble(spec.getProperty("y", "100"));
        sz = Double.parseDouble(spec.getProperty("z", "0.5"));
        commands.add("/gamerule doDaylightCycle false");
        commands.add("/gamerule doMobSpawning false");
        commands.add("/gamerule doFireTick false");
        commands.add("/time set 6000");
        commands.add("/weather clear 1000000");
    }

    public static void main(String[] args) throws Exception {
        Properties p = new Properties();
        InputStreamReader r = new InputStreamReader(new FileInputStream(new File(args[0])), "UTF-8");
        p.load(r);
        r.close();
        System.setProperty("java.net.preferIPv4Stack", "true");
        PerfBench mc = new PerfBench(new Session("Bench", "-"), new File(args[1]), new File(args[2]), p, new File(args[3]));
        Thread.currentThread().setName("Minecraft main thread");
        mc.run();
    }

    @Override
    public void openScreen(Screen screen) {
        if (phase == 0 && screen instanceof TitleScreen) {
            this.toast = new Hook(this);
            phase = 1;
            super.openScreen(new Screen() {
                private boolean started;

                @Override
                public void tick() {
                    if (!started) {
                        started = true;
                        startWorld();
                    }
                }
            });
            return;
        }
        if (phase >= 1 && this.world != null) {
            if (this.screen != null) {
                this.screen.removed();
            }
            this.screen = null;
            return;
        }
        super.openScreen(screen);
    }

    private void startWorld() {
        final int view = Integer.parseInt(spec.getProperty("view", "10"));
        // the integrated player manager fixes the view distance at 10 before the server's thread makes the worlds' chunk maps: a
        // watcher sets it as soon as the server object exists
        Thread w = new Thread(new Runnable() {
            public void run() {
                try {
                    Field sf = Names.field(Minecraft.class, "server");
                    for (int i = 0; i < 100000; i++) {
                        Object srv = sf.get(PerfBench.this);
                        if (srv != null) {
                            net.minecraft.server.PlayerManager pm = ((net.minecraft.server.MinecraftServer) srv).getPlayerManager();
                            if (pm != null) {
                                Names.field(net.minecraft.server.PlayerManager.class, "viewDistance").setInt(pm, view);
                                System.out.println("PerfBench: view distance " + view);
                                return;
                            }
                        }
                        Thread.sleep(1);
                    }
                } catch (Exception e) {
                    e.printStackTrace();
                }
            }
        });
        w.setDaemon(true);
        w.start();
        WorldSettings ws = new WorldSettings(Long.parseLong(spec.getProperty("seed")), WorldSettings.GameMode.CREATIVE, true, false, WorldGeneratorType.DEFAULT);
        ws.enableCommands();
        String save = spec.getProperty("save", "bench");
        // a save that exists keeps its own settings (startGame ignores `ws` then)
        startGame(save, save, ws);
    }

    @Override
    public void lockMouse() {
    }

    @Override
    public void tick() {
        long t0 = System.nanoTime();
        super.tick();
        tickNanos += System.nanoTime() - t0;
        ticksThisFrame++;
        if (this.world == null || this.player == null) {
            return;
        }
        phase = 2;
        ticksInWorld++;
        if (ticksInWorld > 20 && commandStep < commands.size() && ticksInWorld % 5 == 0) {
            this.player.sendChat(commands.get(commandStep++));
        }
        pin();
    }

    private int benchTick() {
        return ticksInWorld - 40;
    }

    private void pin() {
        int bt = benchTick();
        double x = sx, y = sy, z = sz;
        float yaw = 0, pitch = 0;
        boolean gen = spec.getProperty("mode", "bench").equals("gen");
        if (bt >= warm && bt < warm + spin) {
            double a = (bt - warm) / (double) spin;
            yaw = (float) (360.0 * a);
            pitch = (float) (20.0 * Math.sin(2 * Math.PI * a));
        } else if (bt >= warm + spin && bt < warm + spin + fly) {
            int k = bt - warm - spin;
            double rad = Math.toRadians(flyYaw);
            // yaw 0 looks along +z, -90 along +x (Entity look: x = -sin(yaw), z = cos(yaw))
            x = sx + (-Math.sin(rad)) * speed * k;
            z = sz + Math.cos(rad) * speed * k;
            yaw = (float) (flyYaw + 25.0 * Math.sin(2 * Math.PI * k / 200.0));
            pitch = (float) (5.0 + 8.0 * Math.sin(2 * Math.PI * k / 130.0));
        } else if (bt >= warm + spin + fly) {
            // back at the start (the save keeps the player there), then a pause for the autosave of the server
            yaw = 0;
            if (endTick < 0) {
                endTick = bt;
            }
            if (bt >= endTick + (gen ? 200 : 2) && !done) {
                finish();
            }
        }
        net.minecraft.entity.living.player.PlayerEntity p = this.player;
        double ox = p.x, oy = p.y, oz = p.z;
        float oyaw = p.yaw, opitch = p.pitch;
        p.abilities.flying = true;
        p.noClip = true;
        p.velocityX = p.velocityY = p.velocityZ = 0.0;
        p.lastX = p.prevX = ox;
        p.lastY = p.prevY = oy;
        p.lastZ = p.prevZ = oz;
        if (bt <= 0) {
            p.lastX = p.prevX = x;
            p.lastY = p.prevY = y;
            p.lastZ = p.prevZ = z;
        }
        p.x = x;
        p.y = y;
        p.z = z;
        p.setPosition(x, y, z);
        p.yaw = yaw;
        p.pitch = pitch;
        p.lastYaw = bt <= 0 ? yaw : oyaw;
        p.lastPitch = bt <= 0 ? pitch : opitch;
        // the yaw must not jump 360 degrees in the interpolation
        if (p.yaw - p.lastYaw > 180f) {
            p.lastYaw += 360f;
        } else if (p.yaw - p.lastYaw < -180f) {
            p.lastYaw -= 360f;
        }
    }

    private void finish() {
        done = true;
        try {
            if (spec.getProperty("mode", "bench").equals("bench")) {
                PrintWriter w = new PrintWriter(out, "UTF-8");
                w.print("frame,bt,wall_ms,ticks,tick_ms,chunk_updates,cpu_ms\n");
                w.print(csv);
                w.close();
            }
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
        System.out.println("PerfBench: done, " + frameNo + " frames");
        this.stop();
    }

    /** Per frame, right after GameRenderer.render. */
    private final class Hook extends ToastGui {
        Hook(Minecraft mc) {
            super(mc);
        }

        @Override
        public void render() {
            long now = System.nanoTime();
            long cpu = mx.getCurrentThreadCpuTime();
            if (phase == 2 && lastFrame != 0 && !done && benchTick() > 0) {
                int updates = 0;
                try {
                    String s = PerfBench.this.fpsDebugInfo;
                    int i = s.indexOf(" fps, ");
                    int j = s.indexOf(" chunk");
                    if (i > 0 && j > i) {
                        updates = Integer.parseInt(s.substring(i + 6, j).trim());
                    }
                } catch (Exception e) {
                }
                csv.append(frameNo++).append(',').append(benchTick()).append(',').append(String.format("%.3f", (now - lastFrame) / 1e6))
                    .append(',').append(ticksThisFrame).append(',').append(String.format("%.3f", tickNanos / 1e6)).append(',').append(updates).append(',').append(String.format("%.3f", (cpu - lastCpu) / 1e6)).append('\n');
            }
            lastFrame = now;
            lastCpu = cpu;
            tickNanos = 0;
            ticksThisFrame = 0;
        }
    }
}
