package screens;

import java.awt.image.BufferedImage;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStreamReader;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.net.Proxy;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.Properties;

import javax.imageio.ImageIO;

import net.minecraft.client.Minecraft;
import net.minecraft.client.Session;
import net.minecraft.client.gui.ToastGui;
import net.minecraft.client.gui.screen.Screen;
import net.minecraft.client.gui.screen.menu.TitleScreen;
import net.minecraft.client.gui.screen.menu.multiplayer.DownloadingTerrainScreen;
import net.minecraft.client.entity.living.player.InputClientPlayerEntity;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.gen.WorldGeneratorType;

import org.lwjgl.BufferUtils;
import org.lwjgl.opengl.GL11;

/**
 * P7-1: the ORIGINAL 1.6.4 client walking into a lit nether portal on its integrated server, with one log row per drawn frame (the
 * Rust client's MC_PHASE_LOG has the same columns), to time the phases of a dimension change side by side.
 *
 * Scene (properties file): save, seed, width, height, username, tp=x:y:z (a chat /tp after the world is up), yaw, start=<client tick
 * after the /tp that forward goes down>, hold=<ticks forward stays down>, run=<ticks the run lasts after the walk starts>, shots=<ms
 * between frames kept as pictures (0: none)>.
 *
 * Row: t_ms frame screen dim chunks dirty compiled total portal started age x y z, as the Rust log: here `chunks` is the client chunk
 * cache's size, `dirty` -1 (no queue exposed), `compiled` / `total` the F3 "C:" counts, `started` always 1 (vanilla's flag is private
 * to the network handler), `age` the client ticks since the walk began.
 */
public final class PortalWalk extends Minecraft {
    private final Properties scene;
    private final File out;
    private int phase;
    private int ticksInWorld;
    private int walkTick = -1;
    private long t0;
    private long frame;
    private final List<String> rows = new ArrayList<String>();
    private boolean tpSent;
    private boolean yawSet;
    private int hold, runTicks, startAt;
    private long shotEveryNs, lastShot;
    private final List<long[]> shotTimes = new ArrayList<long[]>();
    private final List<byte[]> shotData = new ArrayList<byte[]>();
    private int shotW, shotH;
    private boolean done, finished;

    private PortalWalk(Session s, File gameDir, File assets, Properties scene, File out) {
        super(s, Integer.parseInt(scene.getProperty("width", "854")), Integer.parseInt(scene.getProperty("height", "480")),
              false, false, gameDir, assets, new File(gameDir, "resourcepacks"), Proxy.NO_PROXY, "1.6.4");
        this.scene = scene;
        this.out = out;
        this.hold = Integer.parseInt(scene.getProperty("hold", "40"));
        this.runTicks = Integer.parseInt(scene.getProperty("run", "600"));
        this.startAt = Integer.parseInt(scene.getProperty("start", "60"));
        this.shotEveryNs = Long.parseLong(scene.getProperty("shots", "0")) * 1000000L;
    }

    public static void main(String[] args) throws Exception {
        File sceneFile = new File(args[0]);
        File gameDir = new File(args[1]);
        File assets = new File(args[2]);
        File out = new File(args[3]);
        Properties p = new Properties();
        InputStreamReader r = new InputStreamReader(new FileInputStream(sceneFile), "UTF-8");
        p.load(r);
        r.close();
        System.setProperty("java.net.preferIPv4Stack", "true");
        PortalWalk mc = new PortalWalk(new Session(p.getProperty("username", "Oracle"), "-"), gameDir, assets, p, out);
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
                        WorldSettings ws = new WorldSettings(Long.parseLong(scene.getProperty("seed")), WorldSettings.GameMode.CREATIVE, true, false,
                            WorldGeneratorType.DEFAULT);
                        ws.enableCommands();
                        PortalWalk.this.startGame(scene.getProperty("save", "scene"), scene.getProperty("save", "scene"), ws);
                    }
                }
            });
            return;
        }
        super.openScreen(screen);
    }

    @Override
    public void lockMouse() {
        // never grab the user's mouse
    }

    @Override
    public void tick() {
        super.tick();
        if (this.world == null || this.player == null || done) {
            return;
        }
        phase = 2;
        ticksInWorld++;
        // (the world starts on the downloading screen; the script begins once the player is in)
        if (this.screen != null) {
            return;
        }
        if (!tpSent && ticksInWorld > 20) {
            tpSent = true;
            String[] t = scene.getProperty("tp").split(":");
            this.player.sendChat("/tp " + scene.getProperty("username", "Oracle") + " " + t[0] + " " + t[1] + " " + t[2]);
            ticksInWorld = 0;
            return;
        }
        if (tpSent && !yawSet && ticksInWorld == 20) {
            yawSet = true;
            this.player.yaw = Float.parseFloat(scene.getProperty("yaw", "180"));
            this.player.pitch = Float.parseFloat(scene.getProperty("pitch", "0"));
        }
        if (yawSet && walkTick < 0 && ticksInWorld >= startAt) {
            walkTick = 0;
            t0 = System.nanoTime();
            this.options.forwardKey.pressed = true;
            System.out.println("PW walk start t=0 x=" + this.player.x + " y=" + this.player.y + " z=" + this.player.z);
        }
        if (walkTick >= 0) {
            walkTick++;
            if (walkTick == hold) {
                this.options.forwardKey.pressed = false;
            }
            if (walkTick >= runTicks) {
                done = true;
            }
        }
    }

    private String row() {
        InputClientPlayerEntity p = (InputClientPlayerEntity) this.player;
        String screenName = this.screen == null ? "game" : (this.screen instanceof DownloadingTerrainScreen ? "download" : "screen");
        String info = this.worldRenderer.getChunkDebugInfo();
        // "C: 12/34. F: ..."
        String c = info.substring(3, info.indexOf('.'));
        String[] cs = c.split("/");
        String cache = this.world.getChunkSource().getDebugInfo();
        String chunks = cache.substring(cache.indexOf(':') + 2);
        return String.format(java.util.Locale.ROOT, "%.1f %d %s %d %s -1 %s %s %.3f 1 %d %.2f %.2f %.2f", (System.nanoTime() - t0) / 1e6, frame, screenName,
            this.player.dimension, chunks, cs[0], cs[1], p.portalTime, walkTick, this.player.x, this.player.shape.minY, this.player.z);
    }

    private void maybeShot(long now) {
        if (shotEveryNs <= 0 || now - lastShot < shotEveryNs) {
            return;
        }
        lastShot = now;
        int w = this.width, h = this.height;
        GL11.glPixelStorei(GL11.GL_PACK_ALIGNMENT, 1);
        GL11.glReadBuffer(GL11.GL_BACK);
        ByteBuffer buf = BufferUtils.createByteBuffer(w * h * 3);
        GL11.glReadPixels(0, 0, w, h, GL11.GL_RGB, GL11.GL_UNSIGNED_BYTE, buf);
        int sw = w / 2, sh = h / 2;
        byte[] small = new byte[sw * sh * 3];
        for (int y = 0; y < sh; y++) {
            for (int x = 0; x < sw; x++) {
                int i = ((h - 1 - y * 2) * w + x * 2) * 3;
                int o = (y * sw + x) * 3;
                small[o] = buf.get(i);
                small[o + 1] = buf.get(i + 1);
                small[o + 2] = buf.get(i + 2);
            }
        }
        shotW = sw;
        shotH = sh;
        shotData.add(small);
        shotTimes.add(new long[] {(now - t0) / 1000000L, frame});
    }

    private void finish() {
        try {
            out.getParentFile().mkdirs();
            Writer w = new OutputStreamWriter(new java.io.FileOutputStream(out), "UTF-8");
            for (String r : rows) {
                w.write(r);
                w.write("\n");
            }
            w.close();
            File dir = new File(out.getParentFile(), "shots");
            for (int i = 0; i < shotData.size(); i++) {
                dir.mkdirs();
                byte[] d = shotData.get(i);
                BufferedImage img = new BufferedImage(shotW, shotH, BufferedImage.TYPE_INT_RGB);
                for (int y = 0; y < shotH; y++) {
                    for (int x = 0; x < shotW; x++) {
                        int o = (y * shotW + x) * 3;
                        img.setRGB(x, y, (d[o] & 0xFF) << 16 | (d[o + 1] & 0xFF) << 8 | (d[o + 2] & 0xFF));
                    }
                }
                ImageIO.write(img, "png", new File(dir, String.format("s%04d_t%05d_f%d.png", i, shotTimes.get(i)[0], shotTimes.get(i)[1])));
            }
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    /** Per frame, right after GameRenderer.render. */
    private final class Hook extends ToastGui {
        Hook(Minecraft mc) {
            super(mc);
        }

        @Override
        public void render() {
            if (walkTick < 0 || PortalWalk.this.world == null || PortalWalk.this.player == null) {
                return;
            }
            frame++;
            long now = System.nanoTime();
            rows.add(row());
            maybeShot(now);
            if (done && !finished) {
                finished = true;
                finish();
                PortalWalk.this.stop();
            }
        }
    }
}
