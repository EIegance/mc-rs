package screens;

import java.awt.image.BufferedImage;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStreamReader;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.lang.reflect.Field;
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
import net.minecraft.client.render.GameRenderer;
import net.minecraft.client.render.world.WorldRenderer;
import net.minecraft.client.world.chunk.ClientChunkCache;
import net.minecraft.entity.Entity;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.gen.WorldGeneratorType;
import oracle.Names;

import org.lwjgl.BufferUtils;
import org.lwjgl.opengl.Display;
import org.lwjgl.opengl.DisplayMode;
import org.lwjgl.opengl.GL11;

/**
 * The visual oracle (D155): runs Mojang's ORIGINAL 1.6.4 client (compiled against the named jar, remapped to official
 * names like the oracle probes, D30) on a scene and saves the rendered world as a PNG.
 *
 * A scene file (key=value) gives the world seed, the camera (x y z = the player's position, which is its eye: the
 * local player's y holds the 1.62 eye height), yaw / pitch, the world time and weather and how long to wait; the
 * video settings come from the options.txt the driver (tools/scripts/screens.py) writes into the game dir. The client
 * starts a creative singleplayer world (cheats on, offline session, the integrated server on loopback only), the
 * player flies (so it does not move: the FOV carries vanilla's x1.1 flying factor), entities other than the player are
 * removed client-side each tick, and per tick the camera, the torch flicker (0), the animation counters
 * ({@code WorldRenderer.ticks}, {@code GameRenderer.ticks} = anim) and the partial tick (0) are pinned so the frame
 * is reproducible. The frame is read with glReadPixels from the back buffer in the per-frame hook that runs right
 * after {@code GameRenderer.render} ({@code ToastGui.render}, replaced: no achievement toast is drawn), only for a
 * frame whose ticks pinned the state, once the wait is over and the chunk renderer has nothing left to compile in that frame.
 *
 * Also written: chunks.txt (the client's loaded chunks; the Rust side renders the same set), and the world is saved
 * when the client stops (the Rust side renders that save).
 */
public final class SceneShot extends Minecraft {
    private final Properties scene;
    private final File out;
    private final String save;
    private int phase; // 0 boot, 1 world starting, 2 in world
    private int ticksInWorld;
    private int quietTicks;
    private boolean pinnedThisFrame;
    private boolean done;
    private int commandStep;
    private final List<String> commands = new ArrayList<String>();

    private SceneShot(Session s, File gameDir, File assets, Properties scene, File out) {
        super(s, Integer.parseInt(scene.getProperty("width", "854")), Integer.parseInt(scene.getProperty("height", "480")),
              false, false, gameDir, assets, new File(gameDir, "resourcepacks"), Proxy.NO_PROXY, "1.6.4");
        this.scene = scene;
        this.out = out;
        this.save = scene.getProperty("save", "scene");
        long time = Long.parseLong(scene.getProperty("time", "6000"));
        commands.add("/gamerule doDaylightCycle false");
        commands.add("/gamerule doMobSpawning false");
        commands.add("/gamerule doFireTick false");
        commands.add("/time set " + time);
        String w = scene.getProperty("weather", "clear");
        commands.add(w.equals("clear") ? "/weather clear 1000000" : "/weather " + w + " 1000000");
    }

    /** x / y / z = "spawn+N": relative to where the player first appears (scene exploration). */
    private void resolveCamera() {
        String[] k = {"x", "y", "z"};
        double[] at = {this.player.x, this.player.y, this.player.z};
        for (int i = 0; i < 3; i++) {
            String v = scene.getProperty(k[i]);
            if (v.startsWith("spawn")) {
                double off = v.length() > 5 ? Double.parseDouble(v.substring(5)) : 0.0;
                scene.setProperty(k[i], String.valueOf(Math.floor(at[i]) + 0.5 + off));
            }
        }
        System.out.println("SceneShot: camera " + scene.getProperty("x") + " " + scene.getProperty("y") + " " + scene.getProperty("z"));
        commands.add("/tp " + getSessionName() + " " + scene.getProperty("x") + " " + scene.getProperty("y") + " " + scene.getProperty("z"));
    }

    private String getSessionName() {
        return scene.getProperty("username", "Oracle");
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
        SceneShot mc = new SceneShot(new Session(p.getProperty("username", "Oracle"), "-"), gameDir, assets, p, out);
        Thread.currentThread().setName("Minecraft main thread");
        mc.run();
    }

    private double d(String k) {
        return Double.parseDouble(scene.getProperty(k));
    }

    private float f(String k, String def) {
        return Float.parseFloat(scene.getProperty(k, def));
    }

    @Override
    public void openScreen(Screen screen) {
        if (phase == 0 && screen instanceof TitleScreen) {
            // init() is done: the boot screen starts the world from its first tick (like a world list click)
            this.toast = new Hook(this);
            phase = 1;
            super.openScreen(new Screen() {
                private boolean started;

                @Override
                public void tick() {
                    if (!started) {
                        started = true;
                        WorldSettings ws = new WorldSettings(Long.parseLong(scene.getProperty("seed")), WorldSettings.GameMode.CREATIVE,
                            Boolean.parseBoolean(scene.getProperty("structures", "true")), false, WorldGeneratorType.DEFAULT);
                        ws.enableCommands();
                        SceneShot.this.startGame(save, save, ws);
                    }
                }
            });
            return;
        }
        if (phase >= 1 && this.world != null) {
            // in the world: never a screen (no pause menu, no downloading-terrain screen once there)
            if (this.screen != null) {
                this.screen.removed();
            }
            this.screen = null;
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
        if (this.world == null || this.player == null) {
            return;
        }
        phase = 2;
        ticksInWorld++;
        if (ticksInWorld == 1) {
            resolveCamera();
        }
        if (ticksInWorld > 20 && commandStep < commands.size() && ticksInWorld % 5 == 0) {
            this.player.sendChat(commands.get(commandStep++));
        }
        try {
            pin();
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    private void pin() throws Exception {
        this.options.hideGui = true;
        this.player.abilities.flying = true;
        this.player.noClip = true;
        double x = d("x"), y = d("y"), z = d("z");
        float yaw = f("yaw", "0"), pitch = f("pitch", "0");
        Entity p = this.player;
        p.x = p.lastX = p.prevX = x;
        p.y = p.lastY = p.prevY = y;
        p.z = p.lastZ = p.prevZ = z;
        p.velocityX = p.velocityY = p.velocityZ = 0.0;
        p.yaw = p.lastYaw = yaw;
        p.pitch = p.lastPitch = pitch;
        p.setPosition(x, y, z);
        // remove every other entity (the Rust side renders the save without them)
        List<Entity> others = new ArrayList<Entity>();
        for (Object o : this.world.entities) {
            if (o != this.player) {
                others.add((Entity) o);
            }
        }
        for (Entity e : others) {
            this.world.removeEntity(e.networkId);
        }
        GameRenderer gr = this.gameRenderer;
        for (String n : new String[] {"lightMapFlicker", "lightMapFlickerTotal", "lightMapFlicker2", "lightMapFlickerTotal2"}) {
            Names.field(GameRenderer.class, n).setFloat(gr, 0.0F);
        }
        int anim = Integer.parseInt(scene.getProperty("anim", "0"));
        Names.field(GameRenderer.class, "ticks").setInt(gr, anim);
        Names.field(WorldRenderer.class, "ticks").setInt(this.worldRenderer, anim);
        Field tf = Names.field(Minecraft.class, "timer");
        Object timer = tf.get(this);
        Field pt = Names.field(tf.getType(), "partialTick");
        pt.setAccessible(true);
        pt.setFloat(timer, 0.0F);
        List<?> dirty = (List<?>) Names.field(WorldRenderer.class, "dirtyChunks").get(this.worldRenderer);
        if (ticksInWorld % 100 == 0) {
            System.out.println("SceneShot: tick " + ticksInWorld + " dirty " + dirty.size() + " quiet " + quietTicks);
        }
        int sw = Integer.parseInt(scene.getProperty("width", "854")), sh = Integer.parseInt(scene.getProperty("height", "480"));
        if (Display.getWidth() != sw || Display.getHeight() != sh) {
            Display.setDisplayMode(new DisplayMode(sw, sh));
        }
        if (commandStep >= commands.size() && dirty.isEmpty() && this.width == sw && this.height == sh) {
            quietTicks++;
        } else {
            quietTicks = 0;
        }
        pinnedThisFrame = true;
    }

    /** Per frame, right after GameRenderer.render: reads the frame once the scene is ready. */
    private final class Hook extends ToastGui {
        Hook(Minecraft mc) {
            super(mc);
        }

        @Override
        public void render() {
            int wait = Integer.parseInt(scene.getProperty("wait", "200"));
            boolean pinned = pinnedThisFrame;
            pinnedThisFrame = false;
            if (done || !pinned || ticksInWorld < wait || quietTicks < 1) {
                return;
            }
            done = true;
            try {
                capture();
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
            SceneShot.this.stop();
        }
    }

    private void capture() throws Exception {
        int w = this.width, h = this.height;
        GL11.glPixelStorei(GL11.GL_PACK_ALIGNMENT, 1);
        GL11.glReadBuffer(GL11.GL_BACK);
        ByteBuffer buf = BufferUtils.createByteBuffer(w * h * 3);
        GL11.glReadPixels(0, 0, w, h, GL11.GL_RGB, GL11.GL_UNSIGNED_BYTE, buf);
        BufferedImage img = new BufferedImage(w, h, BufferedImage.TYPE_INT_RGB);
        for (int y = 0; y < h; y++) {
            for (int x = 0; x < w; x++) {
                int i = ((h - 1 - y) * w + x) * 3;
                img.setRGB(x, y, (buf.get(i) & 0xFF) << 16 | (buf.get(i + 1) & 0xFF) << 8 | (buf.get(i + 2) & 0xFF));
            }
        }
        out.getParentFile().mkdirs();
        ImageIO.write(img, "png", out);
        Writer cw = new OutputStreamWriter(new FileOutputStream(new File(out.getParentFile(), "chunks.txt")), "UTF-8");
        ClientChunkCache cache = (ClientChunkCache) this.world.chunkSource;
        List<?> chunks = (List<?>) Names.field(ClientChunkCache.class, "chunks").get(cache);
        for (Object o : chunks) {
            WorldChunk c = (WorldChunk) o;
            cw.write(c.chunkX + " " + c.chunkZ + "\n");
        }
        cw.write("# size " + w + "x" + h + " fov-multiplier-ticks " + ticksInWorld + "\n");
        cw.close();
        System.out.println("SceneShot: saved " + out + " (" + w + "x" + h + ", " + chunks.size() + " chunks, tick " + ticksInWorld + ")");
    }
}
