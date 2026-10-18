package perf;

import java.io.File;
import java.io.FileInputStream;
import java.io.InputStreamReader;
import java.io.PrintWriter;
import java.lang.reflect.Field;
import java.net.Proxy;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Properties;
import java.util.Set;

import net.minecraft.client.Minecraft;
import net.minecraft.client.Session;
import net.minecraft.client.gui.ToastGui;
import net.minecraft.client.gui.screen.Screen;
import net.minecraft.client.gui.screen.menu.TitleScreen;
import net.minecraft.client.render.world.RenderChunk;
import net.minecraft.client.render.world.WorldRenderer;
import oracle.Names;

/**
 * Slice P6-7: the original 1.6.4 client's render chunk window after a respawn and a teleport, one line per frame (the same lines
 * as the Rust client's MC_MESH_ORDER_LOG `D` rows): `D <tick> <cx> <cz> <R> <meshed> <loaded>`, two hex bitmaps of the columns
 * round the camera's chunk (row-major, z from -R, x from -R, 4 cells a digit, first cell the high bit): the columns whose render
 * chunks hold a display list (`!layerEmpty`), and the columns the client world has loaded.
 *
 * Scenario (ticks since the player exists; chat commands, the same as the Rust client's `--do` script): setup, stand `stand`
 * ticks, `/kill` (respawn 25 ticks after the death), at `tp` the player teleports `tpx tpy tpz`, at `kill2` `/kill` again (the
 * respawn is then far from the death), end at `end`. Properties: save, view, stand, tp, tpx tpy tpz, kill2, end, width, height.
 */
public final class GapProbe extends Minecraft {
    private final Properties spec;
    private final File out;
    private int phase;
    private int ticksInWorld;
    private int commandStep;
    private final List<String> commands = new ArrayList<String>();
    private final StringBuilder log = new StringBuilder();
    private boolean done;
    private int deadTicks;
    private int stand, tp, kill2, end;
    private double tpx, tpy, tpz;
    private final List<Integer> eventTicks = new ArrayList<Integer>();
    private final List<String> eventCmds = new ArrayList<String>();
    private Field chunksField;
    private long t0;

    private GapProbe(Session s, File gameDir, File assets, Properties spec, File out) {
        super(s, Integer.parseInt(spec.getProperty("width", "854")), Integer.parseInt(spec.getProperty("height", "480")),
              false, false, gameDir, assets, new File(gameDir, "resourcepacks"), Proxy.NO_PROXY, "1.6.4");
        this.spec = spec;
        this.out = out;
        stand = Integer.parseInt(spec.getProperty("stand", "700"));
        tp = Integer.parseInt(spec.getProperty("tp", "1500"));
        kill2 = Integer.parseInt(spec.getProperty("kill2", "2300"));
        end = Integer.parseInt(spec.getProperty("end", "3100"));
        tpx = Double.parseDouble(spec.getProperty("tpx", "200.5"));
        tpy = Double.parseDouble(spec.getProperty("tpy", "100"));
        tpz = Double.parseDouble(spec.getProperty("tpz", "0.5"));
        // events=<tick>:<chat line>;<tick>:<chat line>;...
        String ev = spec.getProperty("events", "");
        if (ev.length() > 0) {
            for (String e : ev.split(";")) {
                int c = e.indexOf(':');
                eventTicks.add(Integer.parseInt(e.substring(0, c).trim()));
                eventCmds.add(e.substring(c + 1).trim());
            }
        } else {
            eventTicks.add(stand);
            eventCmds.add("/kill");
            eventTicks.add(tp);
            eventCmds.add("/tp Bench " + tpx + " " + tpy + " " + tpz);
            eventTicks.add(kill2);
            eventCmds.add("/kill");
        }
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
        GapProbe mc = new GapProbe(new Session("Bench", "-"), new File(args[1]), new File(args[2]), p, new File(args[3]));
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
        Thread w = new Thread(new Runnable() {
            public void run() {
                try {
                    Field sf = Names.field(Minecraft.class, "server");
                    for (int i = 0; i < 100000; i++) {
                        Object srv = sf.get(GapProbe.this);
                        if (srv != null) {
                            net.minecraft.server.PlayerManager pm = ((net.minecraft.server.MinecraftServer) srv).getPlayerManager();
                            if (pm != null) {
                                Names.field(net.minecraft.server.PlayerManager.class, "viewDistance").setInt(pm, view);
                                System.out.println("GapProbe: view distance " + view);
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
        String save = spec.getProperty("save", "bench");
        // the save exists (a copy of the bench world): its own settings
        startGame(save, save, new net.minecraft.world.WorldSettings(0L, net.minecraft.world.WorldSettings.GameMode.CREATIVE, true, false, net.minecraft.world.gen.WorldGeneratorType.DEFAULT));
    }

    @Override
    public void lockMouse() {
    }

    @Override
    public void tick() {
        super.tick();
        if (this.world == null || this.player == null) {
            return;
        }
        phase = 2;
        ticksInWorld++;
        int t = ticksInWorld;
        if (t > 20 && commandStep < commands.size() && t % 5 == 0) {
            this.player.sendChat(commands.get(commandStep++));
        }
        for (int i = 0; i < eventTicks.size(); i++) {
            if (eventTicks.get(i) == t) {
                this.player.sendChat(eventCmds.get(i));
            }
        }
        if (this.player.getHealth() <= 0.0F) {
            deadTicks++;
            if (deadTicks == 25) {
                this.player.respawn();
            }
        } else {
            deadTicks = 0;
        }
        if (t >= end && !done) {
            finish();
        }
    }

    private void finish() {
        done = true;
        try {
            PrintWriter w = new PrintWriter(out, "UTF-8");
            w.print(log);
            w.close();
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
        System.out.println("GapProbe: done");
        this.stop();
    }

    private static final int R = 12;

    private String hex(boolean[] cells) {
        StringBuilder sb = new StringBuilder();
        int acc = 0, n = 0;
        for (boolean c : cells) {
            acc = acc << 1 | (c ? 1 : 0);
            if (++n == 4) {
                sb.append(Character.forDigit(acc, 16));
                acc = 0;
                n = 0;
            }
        }
        if (n > 0) {
            sb.append(Character.forDigit(acc << (4 - n), 16));
        }
        return sb.toString();
    }

    /** Per frame, right after GameRenderer.render. */
    private void frame() {
        if (t0 == 0) {
            t0 = System.nanoTime();
        }
        if (this.world == null || this.player == null || this.worldRenderer == null) {
            return;
        }
        try {
            if (chunksField == null) {
                chunksField = Names.field(WorldRenderer.class, "chunks");
            }
            RenderChunk[] chunks = (RenderChunk[]) chunksField.get(this.worldRenderer);
            int cx = ((int) Math.floor(this.player.x)) >> 4, cz = ((int) Math.floor(this.player.z)) >> 4;
            int side = 2 * R + 1;
            boolean[] meshed = new boolean[side * side];
            boolean[] loaded = new boolean[side * side];
            boolean[] drawn = new boolean[side * side];
            for (RenderChunk c : chunks) {
                if (c == null) {
                    continue;
                }
                int x = (c.originX >> 4) - (cx - R), z = (c.originZ >> 4) - (cz - R);
                if (x >= 0 && x < side && z >= 0 && z < side) {
                    if (!(c.layerEmpty[0] && c.layerEmpty[1])) {
                        meshed[z * side + x] = true;
                    }
                    // (cullChunks never tests a compiled empty section again: its flag is stale, so it does not count)
                    if (c.visible && !c.isEmpty()) {
                        drawn[z * side + x] = true;
                    }
                }
            }
            for (int z = 0; z < side; z++) {
                for (int x = 0; x < side; x++) {
                    loaded[z * side + x] = !this.world.getChunkAt(cx - R + x, cz - R + z).isEmpty();
                }
            }
            double ms = (System.nanoTime() - t0) / 1e6;
            log.append(String.format("%.1f", ms)).append(" D ").append(ticksInWorld).append(' ').append(cx).append(' ').append(cz).append(' ').append(R)
                .append(' ').append(hex(meshed)).append(' ').append(hex(loaded)).append(' ').append(hex(drawn)).append('\n');
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    private final class Hook extends ToastGui {
        Hook(Minecraft mc) {
            super(mc);
        }

        @Override
        public void render() {
            if (phase == 2 && !done) {
                frame();
            }
        }
    }
}
