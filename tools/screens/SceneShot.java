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
import java.util.Map;
import java.util.Properties;
import java.util.TreeMap;

import javax.imageio.ImageIO;

import net.minecraft.client.Minecraft;
import net.minecraft.client.Session;
import net.minecraft.client.gui.ToastGui;
import net.minecraft.client.gui.screen.Screen;
import net.minecraft.client.gui.screen.menu.StatsScreen;
import net.minecraft.client.gui.screen.menu.TitleScreen;
import net.minecraft.client.render.GameRenderer;
import net.minecraft.client.render.texture.TextureAtlas;
import net.minecraft.client.render.texture.TextureAtlasSprite;
import net.minecraft.client.render.texture.TextureUtil;
import net.minecraft.client.render.world.WorldRenderer;
import net.minecraft.client.resource.metadata.AnimationMetadata;
import net.minecraft.client.world.chunk.ClientChunkCache;
import net.minecraft.entity.Entity;
import net.minecraft.network.LocalConnection;
import net.minecraft.server.integrated.IntegratedServer;
import net.minecraft.util.math.MathHelper;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.chunk.storage.io.ChunkIo;
import net.minecraft.world.gen.WorldGeneratorType;
import oracle.Names;

import org.lwjgl.BufferUtils;
import org.lwjgl.opengl.Display;
import org.lwjgl.opengl.DisplayMode;
import org.lwjgl.opengl.EXTFramebufferObject;
import org.lwjgl.opengl.GL11;

/**
 * The visual oracle (D155): runs Mojang's ORIGINAL 1.6.4 client (compiled against the named jar, remapped to official
 * names like the oracle probes, D30) on a scene and saves the rendered world as a PNG.
 *
 * A scene file (key=value) gives the world seed, the camera (x y z = the player's position, which is its eye: the
 * local player's y holds the 1.62 eye height), yaw / pitch, the world time and weather and how long to wait; the
 * video settings come from the options.txt the driver (tools/scripts/screens.py) writes into the game dir. The client
 * starts a creative singleplayer world (cheats on, offline session, the integrated server on loopback only), the
 * player flies (so it does not move), entities other than the player are removed client-side each tick, and per tick
 * the camera, the torch flicker (0), the animation counters ({@code WorldRenderer.ticks}, {@code GameRenderer.ticks}
 * = anim), the animated block sprites (frame anim % frames, frozen), the smoothed fog brightness and the flying FOV
 * multiplier (their limits: the fog brightness of the camera cell, 1.1) and the partial tick (0) are pinned so the
 * frame is reproducible.
 *
 * Once the wait is over the integrated server is paused through the local connection (as the pause menu does): it
 * saves the world and stops ticking, so the save is the world the frame shows (the client keeps processing the
 * packets already sent). The frame is read with glReadPixels from the back buffer in the per-frame hook that runs
 * right after {@code GameRenderer.render} ({@code ToastGui.render}, replaced: no achievement toast is drawn), only
 * for a frame whose ticks pinned the state, after the save, once the chunk renderer has nothing left to compile.
 *
 * Also written: chunks.txt (the client's loaded chunks; the Rust side renders the same set) and atlas.txt (the
 * stitched block atlas: size and every sprite's place, to check the Rust stitcher against).
 */
public final class SceneShot extends Minecraft {
    private final Properties scene;
    private final File out;
    private final String save;
    private int phase; // 0 boot, 1 world starting, 2 in world
    private int ticksInWorld;
    private int quietTicks;
    private boolean pinnedThisFrame;
    /**
     * The frame is drawn into a framebuffer object of the scene's size and read from there when the window cannot be that size: Windows
     * clamps a window to the desktop (+ borders), the part beyond is never drawn and the capture has black bars (2026-10-16: a 1440 px wide
     * desktop and the 2000x1125 leaves scenes; the bars started at 1444 px). The port draws such a scene into a framebuffer object too
     * ({@code # offscreen} in chunks.txt, screens.py sets MC_SCENE_FBO): the same GPU rasterizes the default framebuffer and a framebuffer
     * object slightly differently (isolated pixels on shared edges and depth ties). SCENESHOT_FBO=1 forces it, =0 forbids it.
     */
    private int fbo, fboColor, fboDepth;
    private boolean done;
    private int commandStep;
    private final List<String> commands = new ArrayList<String>();
    /** 0: playing, 1: pause requested, 2: the server reported paused (saved) at {@link #pausedAt}. */
    private int savePhase;
    private int pausedAt;
    private boolean spritesPinned;
    /** The scene's entities (D170): built once the world is up, re-pinned after every client tick. */
    private java.util.List<SceneEntities.Spec> specs;
    private boolean entitiesCreated;
    /** The scene's moving piston blocks (D214, mb<N>): made on the client world once it is up, progress re-pinned after every tick. */
    private final List<int[]> movingBlocks = new ArrayList<int[]>();
    private final List<float[]> movingProgress = new ArrayList<float[]>();
    private boolean movingCreated;
    /** inventory=&lt;mouseX&gt;:&lt;mouseY&gt; (D214): the survival inventory opens at tick 100 with the mouse pinned there (GUI units). */
    private boolean allowScreen;
    private boolean inventoryOpened;
    /** screen=achievements | screen=stats:general|blocks|items (A2b): the statistics screens open at tick 100, the mouse pinned off the lists. */
    private boolean screenOpened;
    /** ingui=<name> (GUI-AUDIT): the game screen has been opened. */
    private boolean inGuiOpened;
    /** toast=<index>:<age>[:hint] (A2b): the achievement toast drawn on the captured frame with the clock pinned to TOAST_NOW. */
    private int toastIndex = -1;
    private long toastAge;
    private boolean toastHint;
    /** The pinned Minecraft.getTime() of the toast (ms): the toast starts at TOAST_NOW - age. */
    static final long TOAST_NOW = 100000L;
    /** The scene's particles (D178): made once the world is up, frozen as constructed after every client tick. */
    private SceneParticles particles;
    /**
     * sim=&lt;base&gt; (P18b): live physics. The player is pinned (flying, noClip, at the scene's x y z) until client tick {@code base}; from the next
     * tick it is a real walking player (gravity, collisions, {@code InputClientPlayerEntity.tick}) driven by the key script
     * {@code simkeys=&lt;tick&gt;:&lt;keys&gt;;...} (keys: f b l r j s; from live tick N on, until the next entry) and the client stops ticking after
     * live tick {@code simfreeze}: the frame (at the scene's partial tick) shows the state those ticks left.
     */
    private boolean simOn;
    /** simlive=1 (P18c): the timer's partial tick is not pinned once the live ticks run, and every frame logs the camera's eye height (LIVEFRAME). */
    private boolean simLiveLog;
    private boolean simBoundsLog;
    private int simBase;
    private boolean simFrozen;
    private int simFreeze;
    private final java.util.TreeMap<Integer, String> simKeys = new java.util.TreeMap<Integer, String>();
    /** simlook=&lt;tick&gt;:&lt;yaw&gt;,&lt;pitch&gt;;... (P8-6): the player's angles from live tick N on (set before the tick reads the keys). */
    private final java.util.TreeMap<Integer, float[]> simLook = new java.util.TreeMap<Integer, float[]>();
    /** simuse=&lt;tick&gt;:&lt;0|1&gt;;... (P8-6): the use key (right mouse button) held from live tick N on. */
    private final java.util.TreeMap<Integer, Boolean> simUse = new java.util.TreeMap<Integer, Boolean>();
    /** simattack=&lt;tick&gt;:&lt;hold&gt;,&lt;click&gt;;... (check_dig_hold.py): the attack key (left mouse button) held from live tick N on; a click (`KeyBinding.click`) only
     *  in the live tick named. The mouse counts as grabbed (`focused`), as in play. */
    private final java.util.TreeMap<Integer, int[]> simAttack = new java.util.TreeMap<Integer, int[]>();
    /** simslot=&lt;tick&gt;:&lt;slot&gt;;... (SNDAUDIT): the selected hotbar slot from live tick N on (set before the tick reads the keys). */
    private final java.util.TreeMap<Integer, Integer> simSlot = new java.util.TreeMap<Integer, Integer>();
    /** sndev=&lt;tick&gt;:&lt;type&gt;:&lt;x&gt;:&lt;y&gt;:&lt;z&gt;:&lt;data&gt;:&lt;global 0|1&gt;:&lt;seed&gt;;... (SNDAUDIT): a packet 61's event handled by the world renderer at the start of live tick N, the world's Random seeded first. */
    private final java.util.List<long[]> simSndEv = new java.util.ArrayList<long[]>();
    /** simwatch=&lt;x&gt;:&lt;y&gt;:&lt;z&gt;;... (P8-6b): more cells of the client world logged every live tick (id/metadata), besides the player's column. */
    private final java.util.ArrayList<int[]> simWatch = new java.util.ArrayList<int[]>();

    /** simpkt=1 (INTERACT-AUDIT): every packet the client sends is logged as `PKT id=.. len=.. hex=..` (the wire bytes of `Packet.write`; a use packet also its exact cursor). */
    private boolean simPkt;
    private boolean pktInstalled;
    /** simscreens=1 (INTERACT-AUDIT): the screens the server opens in the live ticks (a container window, the sign editor) are opened, as in play. */
    private boolean simScreens;
    private Object pktReal;
    /** simsrv=1 (INTERACT-AUDIT): the integrated server's watched cells, the player's inventory and the entity count, logged as `SRVST` when they change. */
    private boolean simSrv;
    private double srvAtX, srvAtZ;
    private java.util.HashSet<Object> srvKnown;
    private String lastSrv = "";
    /** simesc=&lt;tick&gt;;... (INTERACT-AUDIT): the open container screen is closed (the escape key: `closeMenu` sends the close packet) at that live tick. */
    private final java.util.TreeSet<Integer> simEsc = new java.util.TreeSet<Integer>();

    private SceneShot(Session s, File gameDir, File assets, Properties scene, File out) {
        super(s, Integer.parseInt(scene.getProperty("width", "854")), Integer.parseInt(scene.getProperty("height", "480")),
              false, false, gameDir, assets, new File(gameDir, "resourcepacks"), Proxy.NO_PROXY, "1.6.4");
        this.scene = scene;
        this.out = out;
        this.save = scene.getProperty("save", "scene");
        if (scene.getProperty("sim") != null) {
            simOn = true;
            simBoundsLog = scene.getProperty("simbounds") != null;
            simLiveLog = scene.getProperty("simlive") != null && !scene.getProperty("simlive").trim().equals("0");
            simBase = Integer.parseInt(scene.getProperty("sim").trim());
            simFreeze = Integer.parseInt(scene.getProperty("simfreeze", "0").trim());
            String ks = scene.getProperty("simkeys", "");
            for (String e : ks.split(";")) {
                if (e.trim().isEmpty()) {
                    continue;
                }
                String[] kv = e.trim().split(":", -1);
                simKeys.put(Integer.parseInt(kv[0].trim()), kv.length > 1 ? kv[1].trim() : "");
            }
            for (String e : scene.getProperty("simlook", "").split(";")) {
                if (!e.trim().isEmpty()) {
                    String[] kv = e.trim().split(":", -1);
                    String[] a = kv[1].split(",");
                    simLook.put(Integer.parseInt(kv[0].trim()), new float[] {Float.parseFloat(a[0].trim()), Float.parseFloat(a[1].trim())});
                }
            }
            for (String e : scene.getProperty("simwatch", "").split(";")) {
                if (!e.trim().isEmpty()) {
                    String[] a = e.trim().split(":");
                    simWatch.add(new int[] {Integer.parseInt(a[0].trim()), Integer.parseInt(a[1].trim()), Integer.parseInt(a[2].trim())});
                }
            }
            for (String e : scene.getProperty("simattack", "").split(";")) {
                if (!e.trim().isEmpty()) {
                    String[] kv = e.trim().split(":", -1);
                    String[] hc = kv[1].trim().split(",");
                    simAttack.put(Integer.parseInt(kv[0].trim()), new int[] {Integer.parseInt(hc[0].trim()), Integer.parseInt(hc[1].trim())});
                }
            }
            simPkt = scene.getProperty("simpkt") != null && !scene.getProperty("simpkt").trim().equals("0");
            simSrv = scene.getProperty("simsrv") != null && !scene.getProperty("simsrv").trim().equals("0");
            if (simSrv && scene.getProperty("simsrv").contains(":")) {
                srvAtX = Double.parseDouble(scene.getProperty("simsrv").split(":")[0].trim());
                srvAtZ = Double.parseDouble(scene.getProperty("simsrv").split(":")[1].trim());
            }
            simScreens = scene.getProperty("simscreens") != null && !scene.getProperty("simscreens").trim().equals("0");
            for (String e : scene.getProperty("simesc", "").split(";")) {
                if (!e.trim().isEmpty()) {
                    simEsc.add(Integer.parseInt(e.trim()));
                }
            }
            for (String e : scene.getProperty("sndev", "").split(";")) {
                if (!e.trim().isEmpty()) {
                    String[] kv = e.trim().split(":", -1);
                    long[] ev = new long[kv.length];
                    for (int q = 0; q < kv.length; q++) {
                        ev[q] = Long.parseLong(kv[q].trim());
                    }
                    simSndEv.add(ev);
                }
            }
            for (String e : scene.getProperty("simslot", "").split(";")) {
                if (!e.trim().isEmpty()) {
                    String[] kv = e.trim().split(":", -1);
                    simSlot.put(Integer.parseInt(kv[0].trim()), Integer.parseInt(kv[1].trim()));
                }
            }
            for (String e : scene.getProperty("simuse", "").split(";")) {
                if (!e.trim().isEmpty()) {
                    String[] kv = e.trim().split(":", -1);
                    simUse.put(Integer.parseInt(kv[0].trim()), kv[1].trim().equals("1"));
                }
            }
        }
        long time = Long.parseLong(scene.getProperty("time", "6000"));
        commands.add("/gamerule doDaylightCycle false");
        commands.add("/gamerule doMobSpawning false");
        commands.add("/gamerule doFireTick false");
        commands.add("/time set " + time);
        String w = scene.getProperty("weather", "clear");
        commands.add(w.equals("clear") ? "/weather clear 1000000" : "/weather " + w + " 1000000");
        // cmds=/give Oracle 1 64;/gamemode 0 (P8-6): more chat commands, sent after the ones above (every 5 ticks)
        if (scene.getProperty("cmds") != null) {
            for (String c : scene.getProperty("cmds").split(";")) {
                if (!c.trim().isEmpty()) {
                    commands.add(c.trim());
                }
            }
        }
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
        // tpfeet=1 (P8-6): the scene's y is the eye of the pinned client player; the server's player is at the feet (its yOffset is 0), so the
        // command gets y - 1.62 and the server agrees with the client about where the player stands
        String tpY = scene.getProperty("y");
        if (scene.getProperty("tpfeet") != null && !scene.getProperty("tpfeet").equals("0")) {
            tpY = String.valueOf(Math.round((d("y") - 1.62) * 1000000.0) / 1000000.0);
        }
        commands.add("/tp " + getSessionName() + " " + scene.getProperty("x") + " " + tpY + " " + scene.getProperty("z"));
        // hand=<id>[:<damage>] (D176): that item in the first hotbar slot, which is selected; the first person hand is drawn
        String hand = scene.getProperty("hand");
        if (hand != null && !hand.split(":")[0].equals("0")) {
            String[] h = hand.split(":");
            commands.add("/give " + getSessionName() + " " + h[0] + " 1 " + (h.length > 1 ? h[1] : "0"));
        }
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
        if (phase >= 1 && this.world != null && !allowScreen && !(simScreens && simLive())) {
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

    /** simbounds=1 (P7-2): the bounds the shared Block singletons of stairs / slab / fence hold when a tick starts (what the last frame and tick left). */
    private String simPre = "";

    private static String simBounds(int id) {
        net.minecraft.block.Block b = net.minecraft.block.Block.BY_ID[id];
        return id + "[" + b.getMinX() + "," + b.getMinY() + "," + b.getMinZ() + "," + b.getMaxX() + "," + b.getMaxY() + "," + b.getMaxZ() + "]";
    }

    @Override
    public void tick() {
        if (simBoundsLog) {
            simPre = simBounds(67) + ";" + simBounds(44) + ";" + simBounds(85) + ";" + simBounds(53) + ";" + simBounds(126);
        }
        if (!simFrozen) {
            super.tick();
        }
        if (this.world == null || this.player == null) {
            return;
        }
        phase = 2;
        ticksInWorld++;
        if (ticksInWorld == 1) {
            if (scene.getProperty("sndlog") != null) {
                try {
                    SoundLog.install(this);
                } catch (Exception e) {
                    throw new RuntimeException(e);
                }
            }
            resolveCamera();
            if (simBoundsLog) {
                installUseLog();
            }
        }
        if (ticksInWorld > 20 && commandStep < commands.size() && ticksInWorld % 5 == 0) {
            this.player.sendChat(commands.get(commandStep++));
        }
        try {
            pin();
            simStep();
            HudState.apply(this, scene);
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    /** simbounds=1: the interaction manager is replaced by one that logs every block use (the click's target and the bounds the singletons hold at that moment). */
    private void installUseLog() {
        try {
            net.minecraft.client.ClientPlayerInteractionManager old = this.interactionManager;
            UseLog m = new UseLog(this, this.player.networkHandler);
            for (Field f : net.minecraft.client.ClientPlayerInteractionManager.class.getDeclaredFields()) {
                if (java.lang.reflect.Modifier.isFinal(f.getModifiers()) || java.lang.reflect.Modifier.isStatic(f.getModifiers())) {
                    continue;
                }
                f.setAccessible(true);
                f.set(m, f.get(old));
            }
            this.interactionManager = m;
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    private class UseLog extends net.minecraft.client.ClientPlayerInteractionManager {
        UseLog(net.minecraft.client.Minecraft mc, net.minecraft.client.network.handler.ClientNetworkHandler h) {
            super(mc, h);
        }

        @Override
        public boolean useBlock(net.minecraft.entity.living.player.PlayerEntity player, net.minecraft.world.World world, net.minecraft.item.ItemStack item,
                                int x, int y, int z, int face, net.minecraft.util.math.Vec3d facePos) {
            System.out.println("USE s=" + (ticksInWorld - simBase) + " at=" + x + ":" + y + ":" + z + ":" + face + " cursor=" + ((float)facePos.x - x) + "," + ((float)facePos.y - y) + ","
                + ((float)facePos.z - z) + " b=" + simBounds(67) + ";" + simBounds(44) + ";" + simBounds(85) + ";" + simBounds(53) + ";" + simBounds(126));
            int px = x + (face == 4 ? -1 : face == 5 ? 1 : 0), py = y + (face == 0 ? -1 : face == 1 ? 1 : 0), pz = z + (face == 2 ? -1 : face == 3 ? 1 : 0);
            int before = world.getBlock(px, py, pz);
            int size0 = item == null ? 0 : item.size;
            boolean ret = super.useBlock(player, world, item, x, y, z, face, facePos);
            System.out.println("USERET s=" + (ticksInWorld - simBase) + " ret=" + ret + " cell=" + px + ":" + py + ":" + pz + " before=" + before + " after=" + world.getBlock(px, py, pz)
                + "/" + world.getBlockMetadata(px, py, pz) + " size " + size0 + "->" + (item == null ? 0 : item.size) + " box=" + player.shape.minX + "," + player.shape.minY + "," + player.shape.minZ
                + ".." + player.shape.maxX + "," + player.shape.maxY + "," + player.shape.maxZ + " b=" + simBounds(67));
            return ret;
        }
    }

    /** SNDAUDIT: the client ticks in the world so far (the stamp of a sound line: a sound made in the tick whose SIM line is s has stamp s + simBase - 1). */
    int soundTicks() {
        return ticksInWorld;
    }

    private boolean simLive() {
        return simOn && ticksInWorld > simBase;
    }

    /** The live physics of {@code sim=}: the switch at the base tick, the state log, the freeze, the keys of the next tick. */
    private void simStep() throws Exception {
        if (!simOn) {
            return;
        }
        int s = ticksInWorld - simBase;
        net.minecraft.entity.living.player.PlayerEntity pl = this.player;
        if (s == 0) {
            pl.abilities.flying = false;
            pl.noClip = false;
            pl.velocityX = pl.velocityY = pl.velocityZ = 0.0;
            pl.walkAnimationSpeed = pl.lastWalkAnimationSpeed = pl.walkAnimationProgress = 0.0F;
            pl.eyeHeightSneakOffset = 0.0F;
        }
        if (s >= 0 && !simFrozen) {
            System.out.println("SIM s=" + s + " x=" + pl.x + " y=" + pl.y + " z=" + pl.z + " lastX=" + pl.lastX + " lastY=" + pl.lastY + " lastZ=" + pl.lastZ
                + " off=" + pl.eyeHeightSneakOffset + " limbAmt=" + pl.walkAnimationSpeed + " lastLimbAmt=" + pl.lastWalkAnimationSpeed
                + " limbSwing=" + pl.walkAnimationProgress + " yaw=" + pl.yaw + " bodyYaw=" + pl.bodyYaw + " lastBodyYaw=" + pl.lastBodyYaw + " ticks=" + pl.ticks
                + " pitch=" + pl.pitch + " lastPitch=" + pl.lastPitch + " lastYaw=" + pl.lastYaw + " ground=" + pl.onGround + " vy=" + pl.velocityY + " minY=" + pl.shape.minY + " blk=" + this.world.getBlock(MathHelper.floor(pl.x), 3, MathHelper.floor(pl.z)) + " noClip=" + pl.noClip + " fly=" + pl.abilities.flying + simMove(pl) + simColumn(pl) + simTarget());
        }
        if (s == 0 && simPkt) {
            installPktLog();
        }
        if (s >= 0 && simSrv && !simFrozen) {
            simSrvState(s);
        }
        if (simEsc.contains(s + 1) && this.screen != null) {
            // (the escape key: a container screen closes the menu, which sends the close packet; any other screen just closes - the sign editor sends its text then)
            if (this.screen instanceof net.minecraft.client.gui.screen.game.inventory.InventoryMenuScreen) {
                this.player.closeMenu();
            } else {
                this.openScreen(null);
            }
        }
        if (s >= simFreeze && s >= 1 && !simFrozen) {
            simFrozen = true;
            System.out.println("SIM frozen after live tick " + s);
        }
        if (simFrozen) {
            return;
        }
        // the keys the next tick (s + 1) reads: the last entry at or before it
        java.util.Map.Entry<Integer, String> e = simKeys.floorEntry(s + 1);
        String k = e == null ? "" : e.getValue();
        this.options.forwardKey.pressed = k.indexOf('f') >= 0;
        this.options.backKey.pressed = k.indexOf('b') >= 0;
        this.options.leftKey.pressed = k.indexOf('l') >= 0;
        this.options.rightKey.pressed = k.indexOf('r') >= 0;
        this.options.jumpKey.pressed = k.indexOf('j') >= 0;
        this.options.sneakKey.pressed = k.indexOf('s') >= 0;
        java.util.Map.Entry<Integer, float[]> le = simLook.floorEntry(s + 1);
        if (le != null) {
            pl.yaw = le.getValue()[0];
            pl.pitch = le.getValue()[1];
        }
        for (long[] ev : simSndEv) {
            if (ev[0] == s + 1) {
                ((java.util.Random) Names.field(net.minecraft.world.World.class, "random").get(this.world)).setSeed(ev[7]);
                if (ev[6] != 0) {
                    this.worldRenderer.doGlobalEvent((int) ev[1], (int) ev[2], (int) ev[3], (int) ev[4], (int) ev[5]);
                } else {
                    this.worldRenderer.doEvent(this.player, (int) ev[1], (int) ev[2], (int) ev[3], (int) ev[4], (int) ev[5]);
                }
            }
        }
        java.util.Map.Entry<Integer, Integer> sle = simSlot.floorEntry(s + 1);
        if (sle != null) {
            pl.inventory.selectedSlot = sle.getValue();
        }
        java.util.Map.Entry<Integer, Boolean> ue = simUse.floorEntry(s + 1);
        this.options.useKey.pressed = ue != null && ue.getValue();
        if (!simAttack.isEmpty()) {
            java.util.Map.Entry<Integer, int[]> ae = simAttack.floorEntry(s + 1);
            this.options.attackKey.pressed = ae != null && ae.getValue()[0] == 1;
            this.focused = true;
            int[] exact = simAttack.get(s + 1);
            if (exact != null && exact[1] == 1) {
                net.minecraft.client.options.KeyBinding.click(this.options.attackKey.keyCode);
            }
        }
    }

    /** simpkt=1: the connection of the client's network handler is wrapped by a proxy that logs every packet sent (the bytes the wire would carry). */
    private void installPktLog() throws Exception {
        if (pktInstalled) {
            return;
        }
        pktInstalled = true;
        final net.minecraft.client.network.handler.ClientNetworkHandler nh = this.player.networkHandler;
        final Field f = Names.field(net.minecraft.client.network.handler.ClientNetworkHandler.class, "connection");
        final Object real = f.get(nh);
        pktReal = real;
        final java.lang.reflect.Method send = Names.method(net.minecraft.network.Connection.class, "send", net.minecraft.network.packet.Packet.class);
        Object proxy = java.lang.reflect.Proxy.newProxyInstance(real.getClass().getClassLoader(), new Class<?>[] {net.minecraft.network.Connection.class},
            new java.lang.reflect.InvocationHandler() {
                public Object invoke(Object p, java.lang.reflect.Method m, Object[] a) throws Throwable {
                    if (m.equals(send)) {
                        pktLog((net.minecraft.network.packet.Packet) a[0]);
                    }
                    try {
                        return m.invoke(real, a);
                    } catch (java.lang.reflect.InvocationTargetException e) {
                        throw e.getCause();
                    }
                }
            });
        f.set(nh, proxy);
    }

    private void pktLog(net.minecraft.network.packet.Packet pk) {
        try {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            pk.write(new java.io.DataOutputStream(bo));
            StringBuilder hex = new StringBuilder();
            for (byte b : bo.toByteArray()) {
                hex.append(String.format("%02x", b & 255));
            }
            String extra = "";
            if (pk instanceof net.minecraft.network.packet.PlayerUsePacket) {
                net.minecraft.network.packet.PlayerUsePacket u = (net.minecraft.network.packet.PlayerUsePacket) pk;
                extra = " cur=" + Integer.toHexString(Float.floatToIntBits(u.getFaceX())) + "," + Integer.toHexString(Float.floatToIntBits(u.getFaceY())) + "," + Integer.toHexString(Float.floatToIntBits(u.getFaceZ()));
            }
            System.out.println("PKT id=" + pk.getId() + " len=" + bo.size() + " hex=" + hex + extra);
        } catch (Exception e) {
            System.out.println("PKT id=" + pk.getId() + " err=" + e);
        }
    }

    private static String stackText(net.minecraft.item.ItemStack st) {
        return st == null ? "-" : st.id + "x" + st.size + "d" + st.getMetadata() + (st.getNbt() != null ? "t" : "");
    }

    /** simsrv=1: the integrated server's view (a read of its last state from this thread): watched cells, the player's inventory, food, the entity count. */
    private void simSrvState(int s) {
        try {
            IntegratedServer srv = (IntegratedServer) Names.field(Minecraft.class, "server").get(this);
            net.minecraft.server.world.ServerWorld sw = srv == null ? null : srv.worlds[0];
            if (sw == null || sw.players.isEmpty()) {
                return;
            }
            net.minecraft.entity.living.player.PlayerEntity sp = sw.players.get(0);
            StringBuilder b = new StringBuilder(" cells=");
            for (int[] c : simWatch) {
                b.append(sw.getBlock(c[0], c[1], c[2])).append('/').append(sw.getBlockMetadata(c[0], c[1], c[2])).append(',');
            }
            b.append(" inv=");
            for (int i = 0; i < sp.inventory.items.length; i++) {
                if (sp.inventory.items[i] != null) {
                    b.append(i).append(':').append(stackText(sp.inventory.items[i])).append(',');
                }
            }
            for (int i = 0; i < sp.inventory.armor.length; i++) {
                if (sp.inventory.armor[i] != null) {
                    b.append('a').append(i).append(':').append(stackText(sp.inventory.armor[i])).append(',');
                }
            }
            b.append(" food=").append(sp.getHungerManager().getFoodLevel());
            int n = 0;
            // (the entities that were not there at the first sample: what the click made; the wandering mobs of the spots around are not counted)
            boolean first = srvKnown == null;
            if (first) {
                srvKnown = new java.util.HashSet<Object>();
            }
            for (int i = 0; i < sw.entities.size(); i++) {
                net.minecraft.entity.Entity e = sw.entities.get(i);
                if (first) {
                    srvKnown.add(e);
                } else if (!(e instanceof net.minecraft.entity.living.player.PlayerEntity) && !srvKnown.contains(e)
                    && (e.x - srvAtX) * (e.x - srvAtX) + (e.z - srvAtZ) * (e.z - srvAtZ) <= 64.0) {
                    n++;
                }
            }
            b.append(" ents=").append(n);
            if (s == 0 || s == 3) {
                // (INTERACT-AUDIT: what stands round the spot, to see why a mob was not under the crosshair)
                StringBuilder eb = new StringBuilder();
                for (int i = 0; i < sw.entities.size(); i++) {
                    net.minecraft.entity.Entity e = sw.entities.get(i);
                    if (!(e instanceof net.minecraft.entity.living.player.PlayerEntity) && (e.x - srvAtX) * (e.x - srvAtX) + (e.z - srvAtZ) * (e.z - srvAtZ) <= 36.0) {
                        eb.append(Names.simpleName(e.getClass())).append('@').append(e.x).append(',').append(e.y).append(',').append(e.z).append(';');
                    }
                }
                System.out.println("SRVENTS s=" + s + " " + eb);
                StringBuilder cb = new StringBuilder();
                for (int i = 0; i < this.world.entities.size(); i++) {
                    net.minecraft.entity.Entity e = this.world.entities.get(i);
                    if (!(e instanceof net.minecraft.entity.living.player.PlayerEntity) && (e.x - srvAtX) * (e.x - srvAtX) + (e.z - srvAtZ) * (e.z - srvAtZ) <= 36.0) {
                        cb.append(Names.simpleName(e.getClass())).append('@').append(e.x).append(',').append(e.y).append(',').append(e.z).append(';');
                    }
                }
                System.out.println("CLIENTENTS s=" + s + " " + cb);
            }
            String now = b.toString();
            if (!now.equals(lastSrv)) {
                lastSrv = now;
                System.out.println("SRVST s=" + s + now);
            }
        } catch (Exception e) {
            // (a read that raced the server thread: the next tick's will do)
        }
    }

    /** simbounds=1: the pick the tick's click used (the target at the end of the tick's start) and the bounds at the start of the tick. */
    private String simTarget() {
        if (!simBoundsLog) {
            return "";
        }
        net.minecraft.world.HitResult h = this.crosshairTarget;
        String t = h == null ? "none" : h.type == net.minecraft.world.HitResult.Type.BLOCK
            ? h.x + ":" + h.y + ":" + h.z + ":" + h.face + ":" + (float)(h.facePos.x - h.x) + ":" + (float)(h.facePos.y - h.y) + ":" + (float)(h.facePos.z - h.z) : "entity";
        return " ct=" + t + " pre=" + simPre;
    }

    /** MVAUDIT (check_move_audit.py): the flags and counters the movement chain leaves (fall distance, collision flags, sprint / sneak, water, walk distances,
     *  the double-tap timers) and what {@code sendMovement} last remembered of its packets (the cadence of packets 10 to 13). */
    private static String rv(Object o, String name) {
        try {
            return String.valueOf(SceneEntities.field(o.getClass(), name).get(o));
        } catch (Exception e) {
            return "err:" + name;
        }
    }

    private String simMove(net.minecraft.entity.living.player.PlayerEntity pl) {
        StringBuilder b = new StringBuilder();
        for (String[] n : new String[][] {{"fd", "fallDistance"}, {"chz", "collidingHorizontally"}, {"cvt", "collidingVertically"}, {"inw", "inWater"}, {"wd", "walkDistance"},
            {"dm", "distanceMoved"}, {"web", "inCobweb"}, {"dts", "doubleTapSprintTime"}, {"spt", "sprintTimer"}, {"pjt", "pressedJumpTwiceTimer"}}) {
            b.append(' ').append(n[0]).append('=').append(rv(pl, n[1]));
        }
        b.append(" spr=").append(pl.isSprinting()).append(" snk=").append(pl.isSneaking());
        b.append(" spd=").append(pl.getAttribute(net.minecraft.entity.living.attribute.EntityAttributes.MOVEMENT_SPEED).get());
        // the integrated server's own copy of the player (its thread runs apart: a read of the last state): sprint flag and speed
        try {
            IntegratedServer srv = (IntegratedServer) Names.field(Minecraft.class, "server").get(this);
            net.minecraft.server.world.ServerWorld sw0 = srv == null ? null : srv.worlds[0];
            if (sw0 != null && !sw0.players.isEmpty()) {
                net.minecraft.entity.living.player.PlayerEntity sp = sw0.players.get(0);
                b.append(" shp=").append(sp.getHealth()).append(" sfd=").append(rv(sp, "fallDistance")).append(" ssy=").append(sp.shape.minY).append(" ssv=").append(sp.velocityY);
                b.append(" ssp=").append(sp.isSprinting()).append(" sspd=").append(sp.getAttribute(net.minecraft.entity.living.attribute.EntityAttributes.MOVEMENT_SPEED).get());
            }
        } catch (Exception e) {
            b.append(" ssp=err");
        }
        if (pl instanceof net.minecraft.client.entity.living.player.LocalClientPlayerEntity) {
            b.append(" sent=");
            for (String n : new String[] {"sentX", "sentMinY", "sentY", "sentZ", "sentYaw", "sentPitch", "sentOnGround", "sentSneaking", "sentSprinting", "ticksSinceSentPosition"}) {
                b.append(rv(pl, n)).append(',');
            }
        }
        return b.toString();
    }

    /** P8-6: the client world's blocks in the player's column (y 3 up to 30, the non-air ones as y:id/meta) and the held stack. */
    private String simColumn(net.minecraft.entity.living.player.PlayerEntity pl) {
        StringBuilder b = new StringBuilder(" vx=" + pl.velocityX + " vz=" + pl.velocityZ + " col=");
        int bx = MathHelper.floor(pl.x), bz = MathHelper.floor(pl.z);
        for (int y = 3; y <= 30; y++) {
            int id = this.world.getBlock(bx, y, bz);
            if (id != 0) {
                b.append(y).append(':').append(id).append('/').append(this.world.getBlockMetadata(bx, y, bz)).append(',');
            }
        }
        net.minecraft.item.ItemStack held = pl.inventory.getSelectedItem();
        // (P8-8: the hand's drop (`ItemInHandRenderer.handHeight`, set to 0 by `onItemUsed` / `onBlockUsed`) and the arm's swing)
        float handHeight = -1.0F;
        try {
            handHeight = Names.field(net.minecraft.client.render.ItemInHandRenderer.class, "handHeight").getFloat(this.gameRenderer.itemInHandRenderer);
        } catch (Exception e) {
            // (a scene whose hand is replaced)
        }
        b.append(" handh=").append(handHeight).append(" swing=").append(pl.attackAnimationProgress);
        // (SNDAUDIT: the interaction manager's digging state, as the port's `dig_trace` prints it)
        try {
            Object im = this.interactionManager;
            Class<?> ic = net.minecraft.client.ClientPlayerInteractionManager.class;
            b.append(" dig=").append(rv(im, "miningProgress")).append(',').append(rv(im, "miningSoundTimer")).append(',').append(rv(im, "miningCooldown")).append(',')
                .append(rv(im, "isMiningBlock")).append(',').append(rv(im, "targetBlockX")).append(',').append(rv(im, "targetBlockY")).append(',').append(rv(im, "targetBlockZ"));
        } catch (Exception e) {
            b.append(" dig=err");
        }
        b.append(" held=").append(held == null ? "-" : held.id + "x" + held.size);
        // (P8-6b: the held stack's damage and the watched cells)
        b.append(" heldd=").append(held == null ? "-" : String.valueOf(held.getMetadata())).append(" watch=");
        for (int[] c : simWatch) {
            b.append(c[0]).append(':').append(c[1]).append(':').append(c[2]).append('=').append(this.world.getBlock(c[0], c[1], c[2])).append('/')
                .append(this.world.getBlockMetadata(c[0], c[1], c[2])).append(',');
        }
        if (simBoundsLog) {
            // the integrated server's own blocks in the watched cells (its thread runs apart from this one; a read of the last state)
            b.append(" swatch=");
            try {
                IntegratedServer srv = (IntegratedServer) Names.field(Minecraft.class, "server").get(this);
                net.minecraft.server.world.ServerWorld sw0 = srv == null ? null : srv.worlds[0];
                for (int[] c : simWatch) {
                    b.append(c[0]).append(':').append(c[1]).append(':').append(c[2]).append('=').append(sw0 == null ? -1 : sw0.getBlock(c[0], c[1], c[2])).append('/')
                        .append(sw0 == null ? -1 : sw0.getBlockMetadata(c[0], c[1], c[2])).append(',');
                }
            } catch (Exception e) {
                b.append("err");
            }
        }
        return b.toString();
    }

    private void pin() throws Exception {
        if (scene.getProperty("toast") != null) {
            String[] t = scene.getProperty("toast").trim().split(":");
            toastIndex = Integer.parseInt(t[0].trim());
            toastAge = Long.parseLong(t[1].trim());
            toastHint = t.length > 2 && t[2].trim().equals("hint");
        }
        // nametags=1: the GUI counts as displayed (name tags, `Minecraft.isDisplayGui()`) but nothing of the HUD is drawn
        boolean nameTags = scene.getProperty("nametags") != null && !scene.getProperty("nametags").equals("0");
        // hand=...: the GUI counts as displayed (the hand is drawn: `GameRenderer.renderItemInHand`) but nothing of the HUD is
        boolean hand = scene.getProperty("hand") != null;
        // debug=1: the F3 lines (`options.debugEnabled`) on the HUD, which is drawn as in vanilla (the real GameGui and the hand)
        // inventory=...: a screen is open: the GUI is drawn around it (hearts, hotbar, chat) unless replaced by the HUD that draws nothing
        boolean screenScene = scene.getProperty("inventory") != null || scene.getProperty("enchgui") != null || scene.getProperty("signgui") != null || scene.getProperty("cmdgui") != null || scene.getProperty("respacks") != null || scene.getProperty("flatgui") != null || scene.getProperty("optgui") != null || scene.getProperty("ingui") != null;
        boolean debug = scene.getProperty("debug") != null && !scene.getProperty("debug").equals("0");
        this.options.debugEnabled = debug;
        if (debug) {
            // the server's replies to the scene's commands ("Set the time to 6000") are not part of the frame
            this.gui.getChat().clear();
        }
        // a screen scene draws the GameGui too (GameRenderer: `!hideGui || screen != null`): the chat then shows the replies to the
        // commands, which the Rust side never gets (cleared every tick)
        if (scene.getProperty("screen") != null) {
            this.gui.getChat().clear();
        }
        // outline=<x>:<y>:<z> (D209): the block outline is drawn (it needs hideGui off) around the block the camera looks at; that block
        // has been collided with once (a player near it does that every tick: some blocks keep their bounds from `addCollisions`)
        boolean outline = scene.getProperty("outline") != null;
        // hotbar=<id>:<count>:<damage>:<pop>,... (D209): the real HUD is drawn (creative: the hotbar and the crosshair) with those stacks in
        // the hotbar slots, each with that `popAnimationTime`; no hand, no chat lines, no item name
        boolean hud = scene.getProperty("hotbar") != null;
        // hudstate=... (GUI-AUDIT, HudState.java): the real HUD of a survival player (status bars, experience, item name, overlay message)
        boolean hudState = scene.getProperty("hudstate") != null;
        this.options.hideGui = !(nameTags || hand || debug || outline || hud || hudState);
        if (hud || hudState) {
            if (!(this.gameRenderer.itemInHandRenderer instanceof NoHand)) {
                this.gameRenderer.itemInHandRenderer = new NoHand(this);
            }
            this.gui.getChat().clear();
            Names.field(net.minecraft.client.gui.GameGui.class, "itemSelectedTimer").setInt(this.gui, 0);
            String[] stacks = hud ? scene.getProperty("hotbar").split(",") : new String[0];
            for (int i = 0; i < (hud ? 9 : 0); i++) {
                String[] f = i < stacks.length ? stacks[i].trim().split(":") : new String[] {"0"};
                int id = Integer.parseInt(f[0]);
                if (id == 0) {
                    this.player.inventory.items[i] = null;
                } else {
                    net.minecraft.item.ItemStack st = new net.minecraft.item.ItemStack(id, f.length > 1 ? Integer.parseInt(f[1]) : 1, f.length > 2 ? Integer.parseInt(f[2]) : 0);
                    st.popAnimationTime = f.length > 3 ? Integer.parseInt(f[3]) : 0;
                    this.player.inventory.items[i] = st;
                }
            }
            if (hud) {
                this.player.inventory.selectedSlot = Integer.parseInt(scene.getProperty("hotbarsel", "0"));
            }
        }
        // invitems=<slot>:<id>:<count>:<damage>,... (D22x): stacks in the player's inventory slots (0-8 the hotbar, 9-35 the main part),
        // for the inventory screens
        if (scene.getProperty("invitems") != null) {
            for (String it : scene.getProperty("invitems").split(",")) {
                String[] f = it.trim().split(":");
                int slot = Integer.parseInt(f[0]);
                if (this.player.inventory.items[slot] == null) {
                    this.player.inventory.items[slot] = new net.minecraft.item.ItemStack(Integer.parseInt(f[1]), f.length > 2 ? Integer.parseInt(f[2]) : 1,
                        f.length > 3 ? Integer.parseInt(f[3]) : 0);
                }
            }
        }
        // invbook=<slot>:<title>[:<author>],... (Q27 leftover): a written book's NBT title and author on the stack in that slot
        if (scene.getProperty("invbook") != null) {
            for (String it : scene.getProperty("invbook").split(",")) {
                String[] f = it.trim().split(":");
                net.minecraft.nbt.NbtCompound tag = new net.minecraft.nbt.NbtCompound();
                tag.putString("title", f[1]);
                if (f.length > 2) {
                    tag.putString("author", f[2]);
                }
                this.player.inventory.items[Integer.parseInt(f[0])].setNbt(tag);
            }
        }
        // invdye=<slot>:<rgb>,... (PARITY-CLIENT): the stack's display.color (a dyed leather piece)
        if (scene.getProperty("invdye") != null) {
            for (String it : scene.getProperty("invdye").split(",")) {
                String[] f = it.trim().split(":");
                net.minecraft.nbt.NbtCompound tag = new net.minecraft.nbt.NbtCompound();
                net.minecraft.nbt.NbtCompound display = new net.minecraft.nbt.NbtCompound();
                display.putInt("color", Integer.parseInt(f[1]));
                tag.put("display", display);
                this.player.inventory.items[Integer.parseInt(f[0])].setNbt(tag);
            }
        }
        // invfw=<slot>:<flight>:<type>:<c1>+<c2>:<f1>+<f2>:<trail>:<flicker>,... (PARITY-CLIENT): a firework star (402: Explosion) or a rocket
        // (401: Fireworks with Flight and that one explosion); an empty colour list is left out
        if (scene.getProperty("invfw") != null) {
            for (String it : scene.getProperty("invfw").split(",")) {
                String[] f = it.trim().split(":", -1);
                net.minecraft.item.ItemStack st = this.player.inventory.items[Integer.parseInt(f[0])];
                net.minecraft.nbt.NbtCompound ex = new net.minecraft.nbt.NbtCompound();
                ex.putByte("Type", Byte.parseByte(f[2]));
                for (int k = 0; k < 2; k++) {
                    String list = f[3 + k];
                    if (list.length() > 0) {
                        String[] cs = list.split("\\+");
                        int[] arr = new int[cs.length];
                        for (int i = 0; i < cs.length; i++) {
                            arr[i] = Integer.parseInt(cs[i]);
                        }
                        ex.putIntArray(k == 0 ? "Colors" : "FadeColors", arr);
                    }
                }
                if (f[5].equals("1")) {
                    ex.putBoolean("Trail", true);
                }
                if (f[6].equals("1")) {
                    ex.putBoolean("Flicker", true);
                }
                net.minecraft.nbt.NbtCompound tag = new net.minecraft.nbt.NbtCompound();
                if (st.id == 402) {
                    tag.put("Explosion", ex);
                } else {
                    net.minecraft.nbt.NbtCompound fw = new net.minecraft.nbt.NbtCompound();
                    fw.putByte("Flight", Byte.parseByte(f[1]));
                    net.minecraft.nbt.NbtList explosions = new net.minecraft.nbt.NbtList("Explosions");
                    explosions.addElement(ex);
                    fw.put("Explosions", explosions);
                    tag.put("Fireworks", fw);
                }
                st.setNbt(tag);
            }
        }
        // invstored=<slot>:<id>-<lvl>+<id>-<lvl>,... (PARITY-CLIENT): an enchanted book's StoredEnchantments (the anvil's combination)
        if (scene.getProperty("invstored") != null) {
            for (String it : scene.getProperty("invstored").split(",")) {
                String[] f = it.trim().split(":");
                net.minecraft.nbt.NbtList list = new net.minecraft.nbt.NbtList("StoredEnchantments");
                for (String e : f[1].split("\\+")) {
                    String[] pair = e.split("-");
                    net.minecraft.nbt.NbtCompound c = new net.minecraft.nbt.NbtCompound();
                    c.putShort("id", Short.parseShort(pair[0]));
                    c.putShort("lvl", Short.parseShort(pair[1]));
                    list.addElement(c);
                }
                net.minecraft.nbt.NbtCompound tag = new net.minecraft.nbt.NbtCompound();
                tag.put("StoredEnchantments", list);
                this.player.inventory.items[Integer.parseInt(f[0])].setNbt(tag);
            }
        }
        // (debug=1 keeps the real GameGui: the F3 lines are its own)
        if ((nameTags || hand || outline || screenScene) && !debug && !(this.gui instanceof NoHud)) {
            // (ingui=chat|sleep: the real GameGui stays, the chat lines and the scroll bar are its)
            String ig0 = scene.getProperty("ingui");
            if (ig0 == null || !(ig0.equals("chat") || ig0.equals("sleep"))) {
                this.gui = new NoHud(this);
            }
            if (!hand) {
                this.gameRenderer.itemInHandRenderer = new NoHand(this);
            }
        }
        if (outline) {
            String[] o = scene.getProperty("outline").split(":");
            int ox = Integer.parseInt(o[0].trim()), oy = Integer.parseInt(o[1].trim()), oz = Integer.parseInt(o[2].trim());
            int oid = this.world.getBlock(ox, oy, oz);
            if (oid > 0) {
                net.minecraft.block.Block.BY_ID[oid].addCollisions(this.world, ox, oy, oz,
                    net.minecraft.util.math.Box.of(ox - 1, oy - 1, oz - 1, ox + 2, oy + 2, oz + 2), new ArrayList<net.minecraft.util.math.Box>(), null);
            }
        }
        // crack=<x>:<y>:<z>:<stage>: the block's crack overlay (WorldRenderer.updateBlockMiningProgress, what a block being broken shows)
        if (scene.getProperty("crack") != null) {
            String[] c = scene.getProperty("crack").split(":");
            this.worldRenderer.updateBlockMiningProgress(0, Integer.parseInt(c[0].trim()), Integer.parseInt(c[1].trim()), Integer.parseInt(c[2].trim()),
                Integer.parseInt(c[3].trim()));
        }
        if (scene.getProperty("swing") != null) {
            // the arm's swing progress of this frame (the partial tick is pinned: getAttackAnimationProgress returns the last value)
            float swing = f("swing", "0");
            this.player.lastAttackAnimationProgress = swing;
            this.player.attackAnimationProgress = swing;
        }
        if (scene.getProperty("sleep") != null) {
            // sleep=<x>:<y>:<z>: the player lies in the bed whose head block is there (the client's part of `trySleep`: the pose, the
            // eyes 0.2 up, the camera offset); the scene's x y z must be where that puts it. The tick counter is pinned for the idle
            // arm sway of the model
            String[] b = scene.getProperty("sleep").split(":");
            if (!this.player.isSleeping()) {
                this.player.trySleep(Integer.parseInt(b[0]), Integer.parseInt(b[1]), Integer.parseInt(b[2]));
            }
            this.player.ticks = 200;
        }
        if (scene.getProperty("inventory") != null) {
            // (the model in the inventory idles with the tick counter)
            this.player.ticks = 200;
        }
        if (scene.getProperty("view") != null) {
            // view=<N> (D214): options.perspective (1 behind the player, 2 in front of it); the player is drawn, its tick counter pinned
            // for the idle arm sway of the model
            this.options.perspective = Integer.parseInt(scene.getProperty("view"));
            if (!simLive()) {
                this.player.ticks = 200;
            }
        }
        if (scene.getProperty("hurt") != null) {
            // hurt=<damagedTimer>:<damagedTime>:<damagedSwingDir>: the camera's tilt after a hit (applyHurtCam)
            String[] h = scene.getProperty("hurt").split(":");
            this.player.damagedTimer = Integer.parseInt(h[0]);
            this.player.damagedTime = Integer.parseInt(h[1]);
            this.player.damagedSwingDir = Float.parseFloat(h[2]);
        }
        if (scene.getProperty("nightvision") != null) {
            // nightvision=<ticks left> (D209): the player has the night vision effect with that duration (it counts down each tick:
            // pinned again after it)
            net.minecraft.entity.living.effect.StatusEffectInstance inst = this.player.getEffectInstance(net.minecraft.entity.living.effect.StatusEffect.NIGHTVISION);
            if (inst == null) {
                this.player.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(16, 1000));
                inst = this.player.getEffectInstance(net.minecraft.entity.living.effect.StatusEffect.NIGHTVISION);
            }
            Names.field(net.minecraft.entity.living.effect.StatusEffectInstance.class, "duration").setInt(inst, Integer.parseInt(scene.getProperty("nightvision")));
        }
        if (scene.getProperty("blindness") != null) {
            // blindness=<ticks left> (E1): the player is blind with that duration (pinned each tick like nightvision)
            net.minecraft.entity.living.effect.StatusEffectInstance binst = this.player.getEffectInstance(net.minecraft.entity.living.effect.StatusEffect.BLINDNESS);
            if (binst == null) {
                this.player.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(15, 1000));
                binst = this.player.getEffectInstance(net.minecraft.entity.living.effect.StatusEffect.BLINDNESS);
            }
            Names.field(net.minecraft.entity.living.effect.StatusEffectInstance.class, "duration").setInt(binst, Integer.parseInt(scene.getProperty("blindness")));
        }
        if (scene.getProperty("portal") != null) {
            // portal=<f> (Q8): portalTime and lastPortalTime of the local player (the camera's swirl and the purple overlay), pinned each tick
            float pf = Float.parseFloat(scene.getProperty("portal"));
            Names.field(net.minecraft.client.entity.living.player.InputClientPlayerEntity.class, "portalTime").setFloat(this.player, pf);
            Names.field(net.minecraft.client.entity.living.player.InputClientPlayerEntity.class, "lastPortalTime").setFloat(this.player, pf);
        }
        if (scene.getProperty("inveffects") != null) {
            // inveffects=<id>:<amplifier>,... (E1): permanent status effects of the player (what a server's packet 41 with the duration
            // 32767 makes): the inventory's effect list shows `**:**`, whatever the ticks that passed
            for (String it : scene.getProperty("inveffects").split(",")) {
                String[] f = it.trim().split(":");
                int eid = Integer.parseInt(f[0]);
                if (this.player.getEffectInstance(net.minecraft.entity.living.effect.StatusEffect.BY_ID[eid]) == null) {
                    net.minecraft.entity.living.effect.StatusEffectInstance inst = new net.minecraft.entity.living.effect.StatusEffectInstance(eid, 100000, f.length > 1 ? Integer.parseInt(f[1]) : 0);
                    inst.setPermanent(true);
                    this.player.addStatusEffect(inst);
                }
            }
        }
        if (scene.getProperty("fire") != null) {
            // fire=1: the player burns (the flames at the edges of the view)
            this.player.setOnFireFor(100);
        }
        if (scene.getProperty("use") != null && this.player.inventory.getSelectedItem() != null) {
            // use=<timer>: the selected item is in use with that much time left (eating, drinking, a drawn bow, a raised sword);
            // after the tick that counted it down
            Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "itemInUse").set(this.player, this.player.inventory.getSelectedItem());
            Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "itemUseTimer").setInt(this.player, Integer.parseInt(scene.getProperty("use")));
        }
        if (!simLive()) {
            this.player.abilities.flying = true;
            this.player.noClip = true;
        }
        double x = d("x"), y = d("y"), z = d("z");
        float yaw = f("yaw", "0"), pitch = f("pitch", "0");
        Entity p = this.player;
        if (!simLive()) {
        p.x = p.lastX = p.prevX = x;
        p.y = p.lastY = p.prevY = y;
        p.z = p.lastZ = p.prevZ = z;
        p.velocityX = p.velocityY = p.velocityZ = 0.0;
        p.yaw = p.lastYaw = yaw;
        p.pitch = p.lastPitch = pitch;
        p.setPosition(x, y, z);
        // lastx lasty lastz lastyaw lastpitch (leaves_far_lerp): where the camera was at the last tick (lastX and the world renderer's prevX); the frame is drawn between
        // that and x y z / yaw pitch at the pinned partial tick (GameRenderer.transformCamera lerps all of them)
        if (scene.getProperty("lastx") != null) {
            p.lastX = p.prevX = Double.parseDouble(scene.getProperty("lastx"));
        }
        if (scene.getProperty("lasty") != null) {
            p.lastY = p.prevY = Double.parseDouble(scene.getProperty("lasty"));
        }
        if (scene.getProperty("lastz") != null) {
            p.lastZ = p.prevZ = Double.parseDouble(scene.getProperty("lastz"));
        }
        p.lastYaw = f("lastyaw", String.valueOf(yaw));
        p.lastPitch = f("lastpitch", String.valueOf(pitch));
        }
        if (!simLive() && scene.getProperty("view") != null && scene.getProperty("lastyaw") != null) {
            // a third person frame drawn mid-turn (U3): the head's yaw lerps from the previous tick's (the tick's baseTick made
            // lastHeadYaw = headYaw, the mobTick headYaw = yaw); the camera lerps lastYaw / lastPitch the same way
            this.player.headYaw = yaw;
            this.player.lastHeadYaw = p.lastYaw;
        }
        // remove every other entity (the Rust side renders the save without them)
        List<Entity> others = new ArrayList<Entity>();
        if (specs == null) {
            specs = SceneEntities.parse(scene);
        }
        for (Object o : this.world.entities) {
            boolean ours = false;
            for (SceneEntities.Spec sp : specs) {
                ours |= sp.entity == o;
            }
            if (o != this.player && !ours) {
                others.add((Entity) o);
            }
        }
        for (Entity e : others) {
            // (INTERACT-AUDIT, simpkt=1: the entities the server tells about stay - they are what the clicks are made on)
            if (!(simOn && simPkt)) {
                this.world.removeEntity(e.networkId);
            }
        }
        if (!entitiesCreated && ticksInWorld >= 30) {
            entitiesCreated = true;
            SceneEntities.me = this.player;
            SceneEntities.all = specs;
            for (SceneEntities.Spec sp : specs) {
                Entity en = SceneEntities.create(this.world, sp);
                if (!this.world.addEntity(en)) {
                    throw new IllegalStateException("scene entity " + sp.index + " (" + sp.kind + ") was not added: chunk not loaded?");
                }
            }
            for (SceneEntities.Spec sp : specs) {
                if (sp.has("leash")) {
                    // attachLeash(entity N, false)
                    ((net.minecraft.entity.living.mob.MobEntity) sp.entity).attachLeash(specs.get(sp.i("leash", 1) - 1).entity, false);
                }
            }
            for (SceneEntities.Spec sp : specs) {
                if (sp.has("ride")) {
                    // startRiding(entity N)
                    sp.entity.startRiding(specs.get(sp.i("ride", 1) - 1).entity);
                }
            }
        }
        if (entitiesCreated) {
            for (SceneEntities.Spec sp : specs) {
                SceneEntities.pin(sp);
            }
        }
        if (entitiesCreated && scene.getProperty("rideme") != null) {
            // rideme=<N> (Q9): the camera's player rides scene entity N (`startRiding` on the client's own player, as `handleAttachEntity`
            // does); the pinned place below stays the scene's x y z
            Entity mount = specs.get(Integer.parseInt(scene.getProperty("rideme").trim()) - 1).entity;
            if (this.player.vehicle != mount) {
                this.player.startRiding(mount);
            }
        }
        if (scene.getProperty("horsejump") != null) {
            // horsejump=<size> (Q9): `InputClientPlayerEntity.horseJumpSize`, the charge of the jump bar (a player on a horse), pinned after
            // each tick
            Names.field(net.minecraft.client.entity.living.player.InputClientPlayerEntity.class, "horseJumpSize").setFloat(this.player, Float.parseFloat(scene.getProperty("horsejump").trim()));
        }
        pinMovingBlocks();
        String inv = scene.getProperty("inventory");
        if (inv != null && ticksInWorld >= 100 && (!inventoryOpened || this.screen == null)) {
            // (opened once; opened again if anything closed it - the server's pause does)
            System.out.println("SceneShot: opening the inventory at tick " + ticksInWorld + (inventoryOpened ? " (again)" : ""));
            inventoryOpened = true;
            String[] m = inv.split(":");
            allowScreen = true;
            if (scene.getProperty("creative") != null) {
                // creative=<tab> (D22x): the creative screen (the player is in creative mode) at that tab instead of the survival inventory
                this.interactionManager.setGameMode(WorldSettings.GameMode.CREATIVE);
                Names.field(net.minecraft.client.gui.screen.game.inventory.CreativeInventoryScreen.class, "selectedTab").setInt(null, Integer.parseInt(scene.getProperty("creative").trim()));
                this.openScreen(new PinnedCreative(this.player, Integer.parseInt(m[0].trim()), Integer.parseInt(m[1].trim())));
            } else {
                this.openScreen(new PinnedInventory(this.player, Integer.parseInt(m[0].trim()), Integer.parseInt(m[1].trim())));
            }
            allowScreen = false;
        }
        // stats=<id>:<amount>,... (A2b): the statistics of the screens are pinned to these values at every tick (PlayerStats.stats, the
        // map the screens read). The original's own counts (startGame's games started, the integrated login, the minutes played of
        // the ticks since the join) are overwritten: the Rust side starts from the values as they are. Minutes played moves at most one
        // tick between two frames (0.0008 min: the same two decimals)
        if (scene.getProperty("stats") != null) {
            @SuppressWarnings("unchecked")
            java.util.Map<Integer, net.minecraft.stat.Stat> byId = (java.util.Map<Integer, net.minecraft.stat.Stat>) Names.field(net.minecraft.stat.Stats.class, "BY_ID").get(null);
            @SuppressWarnings("unchecked")
            java.util.Map<net.minecraft.stat.Stat, Integer> shown = (java.util.Map<net.minecraft.stat.Stat, Integer>) Names.field(net.minecraft.stat.PlayerStats.class, "stats").get(this.stats);
            for (String it : scene.getProperty("stats").split(",")) {
                String[] f = it.trim().split(":");
                shown.put(byId.get(Integer.parseInt(f[0].trim())), Integer.parseInt(f[1].trim()));
            }
        }
        String scr = scene.getProperty("screen");
        if (scr != null && ticksInWorld >= 100 && (!screenOpened || this.screen == null)) {
            // screen=achievements | screen=stats:<general|blocks|items> (A2b): the GameMenu's screens over the world
            screenOpened = true;
            allowScreen = true;
            if (scr.startsWith("achievements")) {
                this.openScreen(new PinnedAchievements(this.stats));
            } else {
                String tab = scr.contains(":") ? scr.substring(scr.indexOf(':') + 1).trim() : "general";
                PinnedStats ps = new PinnedStats(this.stats);
                this.openScreen(ps);
                // the lists are private: the tab button's click (StatsScreen.buttonClicked) selects the list
                String field = tab.equals("blocks") ? "blockStats" : tab.equals("items") ? "itemStats" : "generalStats";
                Names.field(StatsScreen.class, "selectedStatsList").set(ps, Names.field(StatsScreen.class, field).get(ps));
            }
            allowScreen = false;
        }
        String eg = scene.getProperty("enchgui");
        if (eg != null && ticksInWorld >= 100) {
            // enchgui=<mouseX>:<mouseY> (EN): the enchanting table's screen (its menu on the client world, no table needed); enchcosts=a:b:c,
            // enchseed, enchitem=<id>, enchlevel, enchbook=<pageAngle>:<nextPageAngle>:<turningSpeed>:<nextTurningSpeed> are pinned after every
            // tick (the screen's own Random is unseeded)
            if (!(this.screen instanceof PinnedEnchant)) {
                System.out.println("SceneShot: opening the enchanting screen at tick " + ticksInWorld);
                String[] m = eg.split(":");
                allowScreen = true;
                this.openScreen(new PinnedEnchant(this.player, this.world, Integer.parseInt(m[0].trim()), Integer.parseInt(m[1].trim())));
                allowScreen = false;
            }
            if (this.screen instanceof PinnedEnchant) {
                Object menu = Names.field(net.minecraft.client.gui.screen.game.inventory.EnchantingTableScreen.class, "enchantingMenu").get(this.screen);
                int item = Integer.parseInt(scene.getProperty("enchitem", "0").trim());
                net.minecraft.inventory.menu.EnchantingTableMenu em = (net.minecraft.inventory.menu.EnchantingTableMenu) menu;
                net.minecraft.item.ItemStack stack = item == 0 ? null : new net.minecraft.item.ItemStack(item, 1, 0);
                if (!net.minecraft.item.ItemStack.matches(em.getSlot(0).getItem(), stack)) {
                    em.getSlot(0).setItem(stack);
                }
                String[] c = scene.getProperty("enchcosts", "0:0:0").trim().split(":");
                int[] costs = (int[]) Names.field(net.minecraft.inventory.menu.EnchantingTableMenu.class, "enchantingCosts").get(menu);
                for (int i = 0; i < 3; i++) {
                    costs[i] = Integer.parseInt(c[i].trim());
                }
                Names.field(net.minecraft.inventory.menu.EnchantingTableMenu.class, "seed").setLong(menu, Long.parseLong(scene.getProperty("enchseed", "0").trim()));
                Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "xpLevel").setInt(this.player, Integer.parseInt(scene.getProperty("enchlevel", "0").trim()));
                String[] b = scene.getProperty("enchbook", "0:0:0:0").trim().split(":");
                Class<?> sc = net.minecraft.client.gui.screen.game.inventory.EnchantingTableScreen.class;
                float pa = Float.parseFloat(b[0]), npa = Float.parseFloat(b[1]), ts = Float.parseFloat(b[2]), nts = Float.parseFloat(b[3]);
                Names.field(sc, "pageAngle").setFloat(this.screen, pa);
                Names.field(sc, "nextPageAngle").setFloat(this.screen, npa);
                Names.field(sc, "approximatePageAngle").setFloat(this.screen, npa);
                Names.field(sc, "pageRotationSpeed").setFloat(this.screen, 0.0F);
                Names.field(sc, "turningSpeed").setFloat(this.screen, ts);
                Names.field(sc, "nextTurningSpeed").setFloat(this.screen, nts);
                Names.field(sc, "itemToEnchant").set(this.screen, em.getSlot(0).getItem());
            }
        }
        String rp = scene.getProperty("respacks");
        if (rp != null && ticksInWorld >= 100 && !(this.screen instanceof PinnedPacks)) {
            // respacks=<mouseX>:<mouseY> (RP1): the Resource Packs screen over the world, the mouse where the scene says
            System.out.println("SceneShot: opening the resource packs screen at tick " + ticksInWorld);
            String[] m = rp.split(":");
            allowScreen = true;
            this.openScreen(new PinnedPacks(this.options, Integer.parseInt(m[0].trim()), Integer.parseInt(m[1].trim())));
            allowScreen = false;
        }
        String ogui = scene.getProperty("optgui");
        if (ogui != null && ticksInWorld >= 100 && !(this.screen instanceof PinnedOptions) && !(this.screen instanceof PinnedControls) && !(this.screen instanceof PinnedVideo)) {
            // optgui=options|controls|video:<mouseX>:<mouseY> (EXT-UI parity): vanilla's Options / Controls / Video Settings over the world, the mouse pinned
            String[] m = ogui.split(":");
            int ox = Integer.parseInt(m[1].trim()), oy = Integer.parseInt(m[2].trim());
            System.out.println("SceneShot: opening the " + m[0] + " screen at tick " + ticksInWorld);
            allowScreen = true;
            if (m[0].trim().equals("options")) {
                this.openScreen(new PinnedOptions(this.options, ox, oy));
            } else if (m[0].trim().equals("controls")) {
                this.openScreen(new PinnedControls(this.options, ox, oy));
            } else {
                this.openScreen(new PinnedVideo(this.options, ox, oy));
            }
            allowScreen = false;
        }
        String ingui = scene.getProperty("ingui");
        if (ingui != null && ticksInWorld >= 100 && !inGuiOpened) {
            // ingui=gamemenu|death|chat|sleep|lan|book (GUI-AUDIT, InGui.java): a screen of the game over the world, held still
            inGuiOpened = true;
            System.out.println("SceneShot: opening the " + ingui + " screen at tick " + ticksInWorld);
            allowScreen = true;
            try {
                this.openScreen(InGui.open(this, scene));
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
            allowScreen = false;
        }
        String sgui = scene.getProperty("signgui");
        if (sgui != null && ticksInWorld >= 100) {
            // signgui=<x>:<y>:<z>:<row>:<ticks>:<mouseX>:<mouseY> (Q6): the sign editor on the client world's sign block entity there, its row and
            // ticks pinned after every tick, the mouse where the scene says
            String[] m = sgui.split(":");
            if (!(this.screen instanceof PinnedSign)) {
                System.out.println("SceneShot: opening the sign editor at tick " + ticksInWorld);
                Object be = this.world.getBlockEntity(Integer.parseInt(m[0].trim()), Integer.parseInt(m[1].trim()), Integer.parseInt(m[2].trim()));
                if (!(be instanceof net.minecraft.block.entity.SignBlockEntity)) {
                    throw new IllegalStateException("signgui: no sign at " + sgui);
                }
                allowScreen = true;
                this.openScreen(new PinnedSign((net.minecraft.block.entity.SignBlockEntity) be, Integer.parseInt(m[5].trim()), Integer.parseInt(m[6].trim())));
                allowScreen = false;
            }
            if (this.screen instanceof PinnedSign) {
                Class<?> sc = net.minecraft.client.gui.screen.game.SignEditScreen.class;
                Names.field(sc, "row").setInt(this.screen, Integer.parseInt(m[3].trim()));
                Names.field(sc, "ticks").setInt(this.screen, Integer.parseInt(m[4].trim()));
            }
        }
        String cgui = scene.getProperty("cmdgui");
        if (cgui != null && ticksInWorld >= 100) {
            // cmdgui=<ticks>:<mouseX>:<mouseY>:<command> (S6): the command block editor on a command block entity of its own (not in the
            // world) holding that command, the text field's blink counter pinned after every tick, the mouse where the scene says
            String[] m = cgui.split(":", 4);
            if (!(this.screen instanceof PinnedCommand)) {
                System.out.println("SceneShot: opening the command block editor at tick " + ticksInWorld);
                net.minecraft.block.entity.CommandBlockBlockEntity be = new net.minecraft.block.entity.CommandBlockBlockEntity();
                be.setCommand(m[3]);
                allowScreen = true;
                this.openScreen(new PinnedCommand(be, Integer.parseInt(m[1].trim()), Integer.parseInt(m[2].trim())));
                allowScreen = false;
            }
            if (this.screen instanceof PinnedCommand) {
                Object input = Names.field(net.minecraft.client.gui.screen.game.CommandBlockScreen.class, "input").get(this.screen);
                Names.field(net.minecraft.client.gui.widget.TextFieldWidget.class, "focusedTicks").setInt(input, Integer.parseInt(m[0].trim()));
            }
        }
        String fgui = scene.getProperty("flatgui");
        if (fgui != null && ticksInWorld >= 100) {
            // flatgui=customize|presets:<mouseX>:<mouseY>:<selected entry or -1>:<generator options> (F1-FLAT2): the superflat Customize
            // screen (its parent a Create World screen that is never shown), or the Presets screen on top of it, the mouse where the scene
            // says; the entry is selected the way a click does it (`entryClicked`: on the presets it also puts the preset's string in
            // the text field)
            String[] m = fgui.split(":", 5);
            if (!(this.screen instanceof PinnedCustomize) && !(this.screen instanceof PinnedPresets)) {
                System.out.println("SceneShot: opening the superflat " + m[0] + " screen at tick " + ticksInWorld);
                int fx = Integer.parseInt(m[1].trim()), fy = Integer.parseInt(m[2].trim()), sel = Integer.parseInt(m[3].trim());
                net.minecraft.client.gui.screen.menu.world.CreateWorldScreen parent = new net.minecraft.client.gui.screen.menu.world.CreateWorldScreen(null);
                PinnedCustomize cs = new PinnedCustomize(parent, m[4], fx, fy);
                allowScreen = true;
                this.openScreen(cs);
                if (m[0].trim().equals("customize")) {
                    Object list = Names.field(net.minecraft.client.gui.screen.menu.world.CustomizeFlatWorldScreen.class, "layers").get(cs);
                    Names.field(list.getClass(), "focusedEntry").setInt(list, sel);
                    cs.setActive();
                } else {
                    PinnedPresets ps = new PinnedPresets(cs, fx, fy);
                    this.openScreen(ps);
                    if (sel >= 0) {
                        Object list = Names.field(net.minecraft.client.gui.screen.menu.world.FlatWorldPresetsScreen.class, "listWidget").get(ps);
                        Names.method(list.getClass(), "entryClicked", int.class, boolean.class).invoke(list, sel, false);
                    }
                }
                allowScreen = false;
            }
            if (scene.getProperty("flatscroll") != null && (this.screen instanceof PinnedCustomize || this.screen instanceof PinnedPresets)) {
                // flatscroll=<amount>: the list's scroll position, pinned (the wheel is not scripted)
                Object list = this.screen instanceof PinnedCustomize
                    ? Names.field(net.minecraft.client.gui.screen.menu.world.CustomizeFlatWorldScreen.class, "layers").get(this.screen)
                    : Names.field(net.minecraft.client.gui.screen.menu.world.FlatWorldPresetsScreen.class, "listWidget").get(this.screen);
                Names.field(net.minecraft.client.gui.widget.ListWidget.class, "scrollAmount").setFloat(list, Float.parseFloat(scene.getProperty("flatscroll").trim()));
            }
        }
        if (particles == null) {
            particles = new SceneParticles(scene);
        }
        if (particles.any() && !particles.created() && ticksInWorld >= 30) {
            particles.create(this, scene);
        }
        if (particles.created()) {
            particles.pin(this);
        }
        GameRenderer gr = this.gameRenderer;
        for (String n : new String[] {"lightMapFlicker", "lightMapFlickerTotal", "lightMapFlicker2", "lightMapFlickerTotal2"}) {
            Names.field(GameRenderer.class, n).setFloat(gr, 0.0F);
        }
        int anim = Integer.parseInt(scene.getProperty("anim", "0"));
        Names.field(GameRenderer.class, "ticks").setInt(gr, anim);
        Names.field(WorldRenderer.class, "ticks").setInt(this.worldRenderer, anim);
        // the smoothed values at their limits: the fog brightness of the camera cell (GameRenderer.tick) and the
        // flying FOV multiplier (InputClientPlayerEntity.getAdjustedMovementSpeed: 1.1F)
        float cell = this.world.getBrightness(MathHelper.floor(x), MathHelper.floor(y), MathHelper.floor(z));
        float far = (3 - this.options.viewDistance) / 3.0F;
        float fogBrightness = cell * (1.0F - far) + far;
        Names.field(GameRenderer.class, "fogBrightness").setFloat(gr, fogBrightness);
        Names.field(GameRenderer.class, "lastFogBrightness").setFloat(gr, fogBrightness);
        // (sim=: a walking player's multiplier is 1.0)
        // (simlive=1: pinned only until the live ticks run - P18d, the sprint / sneak FOV easing is the point of the scene)
        if (!(simLiveLog && simLive())) {
            Names.field(GameRenderer.class, "movementFovMultiplier").setFloat(gr, simOn ? 1.0F : 1.1F);
            Names.field(GameRenderer.class, "lastFov").setFloat(gr, simOn ? 1.0F : 1.1F);
        }
        Field tf = Names.field(Minecraft.class, "timer");
        Object timer = tf.get(this);
        Field pt = Names.field(tf.getType(), "partialTick");
        pt.setAccessible(true);
        if (!(simLiveLog && simLive())) {
            pt.setFloat(timer, f("partial", "0"));
        }
        pinSprites(anim);
        pinBlockEntities();
        List<?> dirty = (List<?>) Names.field(WorldRenderer.class, "dirtyChunks").get(this.worldRenderer);
        if (ticksInWorld % 100 == 0) {
            System.out.println("SceneShot: tick " + ticksInWorld + " dirty " + dirty.size() + " quiet " + quietTicks + " save " + savePhase);
        }
        int sw = Integer.parseInt(scene.getProperty("width", "854")), sh = Integer.parseInt(scene.getProperty("height", "480"));
        if (Display.getWidth() != sw || Display.getHeight() != sh) {
            Display.setDisplayMode(new DisplayMode(sw, sh));
        }
        int wait = Integer.parseInt(scene.getProperty("wait", "200"));
        if (savePhase == 0 && commandStep >= commands.size() && ticksInWorld >= wait) {
            // pause the integrated server as the pause menu does: it saves the world and stops ticking
            ((LocalConnection) (pktReal != null ? pktReal : this.player.networkHandler.getConnection())).setPaused(true);
            savePhase = 1;
            System.out.println("SceneShot: pause requested at tick " + ticksInWorld);
        }
        if (savePhase == 1) {
            Field sf = Names.field(Minecraft.class, "server");
            IntegratedServer server = (IntegratedServer) sf.get(this);
            if (server != null && Names.field(IntegratedServer.class, "paused").getBoolean(server)) {
                savePhase = 2;
                pausedAt = ticksInWorld;
                System.out.println("SceneShot: server paused (saved) at tick " + ticksInWorld);
            }
        }
        if (savePhase == 2 && ticksInWorld == pausedAt + 5 && scene.getProperty("rebuild") != null) {
            // rebuild=1 (GFXFIX-3): every render chunk compiled again from the client world as it is now. A chunk compiled while its neighbours
            // were still arriving keeps that light / those blocks until something marks it dirty; the port draws the world as it ends up
            this.worldRenderer.reload();
        }
        if (savePhase == 2 && ticksInWorld >= pausedAt + 40 && dirty.isEmpty() && this.width == sw && this.height == sh) {
            quietTicks++;
        } else {
            quietTicks = 0;
        }
        if (savePhase == 2) {
            // the frame that follows this tick is the one the Hook captures: draw it into the framebuffer object if the window is too small
            bindCaptureFramebuffer(sw, sh);
        }
        // endseed=<n>: EndermanRenderer's own Random (`new Random()`, unseeded: an angry enderman's shake draws two gaussians from it per frame)
        // is `new Random(n)` for the frame that follows this tick; the Rust side starts every frame from the same seed
        if (scene.getProperty("endseed") != null) {
            Object er = net.minecraft.client.render.entity.EntityRenderDispatcher.INSTANCE.getRenderer(net.minecraft.entity.living.mob.monster.EndermanEntity.class);
            Names.field(net.minecraft.client.render.entity.EndermanRenderer.class, "random").set(er, new java.util.Random(Long.parseLong(scene.getProperty("endseed").trim())));
        }
        pinnedThisFrame = true;
    }

    /**
     * mb&lt;N&gt;=x y z movedBlock movedMetadata facing extending source worldMetadata progress lastProgress (D214): the client world gets a
     * MOVING_BLOCK there with the block entity of a piston's move (as {@code PistonBaseBlock.onEvent} makes it), its progress and last
     * progress pinned after every client tick (which advances them by 0.5).
     */
    private void pinMovingBlocks() throws Exception {
        if (!movingCreated && ticksInWorld >= 30) {
            movingCreated = true;
            for (int n = 1; scene.getProperty("mb" + n) != null; n++) {
                String[] t = scene.getProperty("mb" + n).trim().split("\\s+");
                int[] v = new int[9];
                for (int i = 0; i < 9; i++) {
                    v[i] = Integer.parseInt(t[i]);
                }
                this.world.setBlockWithMetadata(v[0], v[1], v[2], net.minecraft.block.Block.MOVING_BLOCK.id, v[8], 3);
                this.world.setBlockEntity(v[0], v[1], v[2], net.minecraft.block.MovingBlock.createMovingBlockEntity(v[3], v[4], v[5], v[6] != 0, v[7] != 0));
                movingBlocks.add(v);
                movingProgress.add(new float[] {Float.parseFloat(t[9]), Float.parseFloat(t[10])});
            }
        }
        for (int i = 0; i < movingBlocks.size(); i++) {
            int[] v = movingBlocks.get(i);
            Object be = this.world.getBlockEntity(v[0], v[1], v[2]);
            if (be instanceof net.minecraft.block.entity.MovingBlockEntity) {
                Names.field(be.getClass(), "progress").setFloat(be, movingProgress.get(i)[0]);
                Names.field(be.getClass(), "lastProgress").setFloat(be, movingProgress.get(i)[1]);
            }
        }
    }

    /** The client ticks its block entities: an enchanting table's book animation is pinned to the resting state. */
    private void pinBlockEntities() throws Exception {
        for (Object o : new ArrayList<Object>(this.world.blockEntities)) {
            if (o instanceof net.minecraft.block.entity.EnchantingTableBlockEntity) {
                for (String n : new String[] {"pageAngle", "lastPageAngle", "flip", "lastFlip", "pageTurningSpeed", "lastPageTurningSpeed",
                    "pageRotation", "lastPageRotation", "rotation"}) {
                    Names.field(o.getClass(), n).setFloat(o, 0.0F);
                }
                Names.field(o.getClass(), "ticks").setInt(o, 0);
            }
        }
        // chestlid=<ticks>:<viewers> (Q3): every chest and ender chest has that many viewers and the lid after that many ticks of its tick() from
        // rest (redone after every client tick, which has ticked them itself)
        String lid = scene.getProperty("chestlid");
        if (lid != null) {
            String[] ls = lid.split(":");
            int n = Integer.parseInt(ls[0].trim());
            int viewers = Integer.parseInt(ls[1].trim());
            for (Object o : new ArrayList<Object>(this.world.blockEntities)) {
                boolean chest = o instanceof net.minecraft.block.entity.ChestBlockEntity;
                if (chest || o instanceof net.minecraft.block.entity.EnderChestBlockEntity) {
                    Names.field(o.getClass(), "animationProgress").setFloat(o, 0.0F);
                    Names.field(o.getClass(), "lastAnimationProgress").setFloat(o, 0.0F);
                    Names.field(o.getClass(), "viewerCount").setInt(o, viewers);
                    java.lang.reflect.Method tick = Names.method(o.getClass(), "tick");
                    for (int i = 0; i < n; i++) {
                        tick.invoke(o);
                    }
                }
            }
        }
        // table=<ticks>:<seed> (D202): the tables' books after that many ticks of EnchantingTableBlockEntity.tick (the camera's player
        // near) from rest with the shared static RANDOM = new Random(seed); redone after every client tick, which has ticked them itself
        String table = scene.getProperty("table");
        if (table != null) {
            String[] ts = table.split(":");
            int n = Integer.parseInt(ts[0].trim());
            long seed = Long.parseLong(ts[1].trim());
            Names.field(net.minecraft.block.entity.EnchantingTableBlockEntity.class, "RANDOM").set(null, new java.util.Random(seed));
            java.lang.reflect.Method tick = Names.method(net.minecraft.block.entity.EnchantingTableBlockEntity.class, "tick");
            List<Object> tables = new ArrayList<Object>();
            for (Object o : new ArrayList<Object>(this.world.blockEntities)) {
                if (o instanceof net.minecraft.block.entity.EnchantingTableBlockEntity) {
                    tables.add(o);
                }
            }
            for (int i = 0; i < n; i++) {
                for (Object o : tables) {
                    tick.invoke(o);
                }
            }
        }
    }

    /** Every animated sprite of the block atlas shows frame anim % frames and never advances. */
    private void pinSprites(int anim) throws Exception {
        TextureAtlas atlas = (TextureAtlas) this.getTextureManager().get(TextureAtlas.BLOCKS_LOCATION);
        List<?> animated = (List<?>) Names.field(TextureAtlas.class, "animatedSprites").get(atlas);
        // the sprite's members and TextureUtil's statics are not public in the original jar: reflection, like the probes
        Field animField = Names.field(TextureAtlasSprite.class, "animation");
        Field activeFrame = Names.field(TextureAtlasSprite.class, "activeFrame");
        Field frameTicks = Names.field(TextureAtlasSprite.class, "frameTicks");
        Field frames = Names.field(TextureAtlasSprite.class, "frames");
        Field fw = Names.field(TextureAtlasSprite.class, "width"), fh = Names.field(TextureAtlasSprite.class, "height");
        Field fx = Names.field(TextureAtlasSprite.class, "x"), fy = Names.field(TextureAtlasSprite.class, "y");
        java.lang.reflect.Method upload = Names.method(TextureUtil.class, "upload", int[].class, int.class, int.class, int.class, int.class,
            boolean.class, boolean.class);
        boolean bound = false;
        for (Object s : animated) {
            AnimationMetadata meta = (AnimationMetadata) animField.get(s);
            List<?> fr = (List<?>) frames.get(s);
            int count = meta.getFrameCount() == 0 ? fr.size() : meta.getFrameCount();
            int want = anim % count;
            if (!spritesPinned || activeFrame.getInt(s) != want) {
                if (!bound) {
                    GL11.glBindTexture(GL11.GL_TEXTURE_2D, atlas.getGlId());
                    bound = true;
                }
                activeFrame.setInt(s, want);
                int idx = meta.getFrameIndex(want);
                upload.invoke(null, fr.get(idx), fw.getInt(s), fh.getInt(s), fx.getInt(s), fy.getInt(s), false, false);
            }
            frameTicks.setInt(s, Integer.MIN_VALUE / 2);
        }
        spritesPinned = true;
    }

    /** The player's inventory screen with the mouse where the scene says (the screen reads it for the model turned towards it). */
    /** AchievementsScreen with the mouse off the map (the hover check only reads the mouse position it is given). */
    private static final class PinnedAchievements extends net.minecraft.client.gui.screen.menu.AchievementsScreen {
        PinnedAchievements(net.minecraft.stat.PlayerStats stats) {
            super(stats);
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(-1, -1, delta);
        }
    }

    /** StatsScreen with the mouse off the lists. */
    private static final class PinnedStats extends net.minecraft.client.gui.screen.menu.StatsScreen {
        PinnedStats(net.minecraft.stat.PlayerStats stats) {
            super(null, stats);
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(-1, -1, delta);
        }
    }

    private static final class PinnedInventory extends net.minecraft.client.gui.screen.game.inventory.SurvivalInventoryScreen {
        private final int pinX, pinY;

        PinnedInventory(net.minecraft.entity.living.player.PlayerEntity p, int x, int y) {
            super(p);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** The enchanting table's screen with the mouse where the scene says (no title: the translated "Enchant"). */
    private static final class PinnedEnchant extends net.minecraft.client.gui.screen.game.inventory.EnchantingTableScreen {
        private final int pinX, pinY;

        PinnedEnchant(net.minecraft.entity.living.player.PlayerEntity p, net.minecraft.world.World w, int x, int y) {
            super(p.inventory, w, 0, 0, 0, null);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** Vanilla's Options screen with the mouse where the scene says. */
    private static final class PinnedOptions extends net.minecraft.client.gui.screen.menu.options.OptionsScreen {
        private final int pinX, pinY;

        PinnedOptions(net.minecraft.client.options.GameOptions options, int x, int y) {
            super(null, options);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** Vanilla's Controls screen with the mouse where the scene says. */
    private static final class PinnedControls extends net.minecraft.client.gui.screen.menu.options.ControlsOptionsScreen {
        private final int pinX, pinY;

        PinnedControls(net.minecraft.client.options.GameOptions options, int x, int y) {
            super(null, options);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** Vanilla's Video Settings screen with the mouse where the scene says. */
    private static final class PinnedVideo extends net.minecraft.client.gui.screen.menu.options.VideoOptionsScreen {
        private final int pinX, pinY;

        PinnedVideo(net.minecraft.client.options.GameOptions options, int x, int y) {
            super(null, options);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** The resource packs screen with the mouse where the scene says. */
    private static final class PinnedPacks extends net.minecraft.client.gui.screen.menu.resourcepacks.ResourcePacksScreen {
        private final int pinX, pinY;

        PinnedPacks(net.minecraft.client.options.GameOptions options, int x, int y) {
            super(null, options);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** The sign editor with the mouse where the scene says. */
    private static final class PinnedSign extends net.minecraft.client.gui.screen.game.SignEditScreen {
        private final int pinX, pinY;

        PinnedSign(net.minecraft.block.entity.SignBlockEntity sign, int x, int y) {
            super(sign);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** The command block editor with the mouse where the scene says. */
    private static final class PinnedCommand extends net.minecraft.client.gui.screen.game.CommandBlockScreen {
        private final int pinX, pinY;

        PinnedCommand(net.minecraft.block.entity.CommandBlockBlockEntity be, int x, int y) {
            super(be);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** The superflat Customize screen with the mouse where the scene says. */
    private static final class PinnedCustomize extends net.minecraft.client.gui.screen.menu.world.CustomizeFlatWorldScreen {
        private final int pinX, pinY;

        PinnedCustomize(net.minecraft.client.gui.screen.menu.world.CreateWorldScreen parent, String options, int x, int y) {
            super(parent, options);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** The superflat Presets screen with the mouse where the scene says. */
    private static final class PinnedPresets extends net.minecraft.client.gui.screen.menu.world.FlatWorldPresetsScreen {
        private final int pinX, pinY;

        PinnedPresets(net.minecraft.client.gui.screen.menu.world.CustomizeFlatWorldScreen parent, int x, int y) {
            super(parent);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** The creative inventory screen with the mouse where the scene says. */
    private static final class PinnedCreative extends net.minecraft.client.gui.screen.game.inventory.CreativeInventoryScreen {
        private final int pinX, pinY;

        PinnedCreative(net.minecraft.entity.living.player.PlayerEntity p, int x, int y) {
            super(p);
            this.pinX = x;
            this.pinY = y;
        }

        @Override
        public void render(int mouseX, int mouseY, float delta) {
            super.render(pinX, pinY, delta);
        }
    }

    /** The first-person hand that is not drawn (the entities' own item renderer is another instance). */
    private static final class NoHand extends net.minecraft.client.render.ItemInHandRenderer {
        NoHand(Minecraft mc) {
            super(mc);
        }

        @Override
        public void renderHand(float tickDelta) {
        }
    }

    /** The HUD that draws nothing. */
    private static final class NoHud extends net.minecraft.client.gui.GameGui {
        private final Minecraft mc;

        NoHud(Minecraft mc) {
            super(mc);
            this.mc = mc;
        }

        @Override
        public void render(float tickDelta, boolean screenOpen, int mouseX, int mouseY) {
            // (the real GameGui sets up the 2D projection first: an open screen is drawn with it)
            if (screenOpen) {
                this.mc.gameRenderer.setupGuiState();
            }
        }
    }

    /**
     * ToastGui.render with Minecraft.getTime() replaced by TOAST_NOW (the scene's toast=<index>:<age>[:hint]): the body is the
     * original's, only the clock is pinned (the toast slides with the wall clock otherwise).
     */
    private void drawPinnedToast() throws Exception {
        net.minecraft.stat.achievement.AchievementStat a = (net.minecraft.stat.achievement.AchievementStat) net.minecraft.stat.achievement.Achievements.ALL.get(toastIndex);
        Object toast = this.toast;
        Class<?> tc = ToastGui.class;
        Names.field(tc, "achievement").set(toast, a);
        Names.field(tc, "tutorial").setBoolean(toast, toastHint);
        Names.field(tc, "startTime").setLong(toast, TOAST_NOW - toastAge);
        if (toastHint) {
            Names.field(tc, "title").set(toast, net.minecraft.client.resource.language.I18n.translate(a.getKey()));
            Names.field(tc, "description").set(toast, a.getDescription());
        } else {
            Names.field(tc, "title").set(toast, net.minecraft.client.resource.language.I18n.translate("achievement.get"));
            Names.field(tc, "description").set(toast, net.minecraft.client.resource.language.I18n.translate(a.getKey()));
        }
        Names.method(tc, "setupToastsState").invoke(toast);
        int width = Names.field(tc, "width").getInt(toast);
        double var1 = (TOAST_NOW - (TOAST_NOW - toastAge)) / 3000.0;
        if (!(toastHint || !(var1 < 0.0) && !(var1 > 1.0))) {
            return;
        }
        GL11.glDisable(2929);
        GL11.glDepthMask(false);
        double var3 = var1 * 2.0;
        if (var3 > 1.0) {
            var3 = 2.0 - var3;
        }
        var3 *= 4.0;
        double var8 = 1.0 - var3;
        if (var8 < 0.0) {
            var8 = 0.0;
        }
        var3 = var8 * var8;
        var3 *= var3;
        int var5 = width - 160;
        int var6 = 0 - (int) (var3 * 36.0);
        GL11.glColor4f(1.0F, 1.0F, 1.0F, 1.0F);
        GL11.glEnable(3553);
        this.getTextureManager().bind(new net.minecraft.client.resource.Identifier("textures/gui/achievement/achievement_background.png"));
        GL11.glDisable(2896);
        ((net.minecraft.client.gui.GuiElement) toast).drawTexture(var5, var6, 96, 202, 160, 32);
        if (toastHint) {
            this.textRenderer.splitAndDraw(Names.field(tc, "description").get(toast).toString(), var5 + 30, var6 + 7, 120, -1);
        } else {
            this.textRenderer.draw(Names.field(tc, "title").get(toast).toString(), var5 + 30, var6 + 7, -256);
            this.textRenderer.draw(Names.field(tc, "description").get(toast).toString(), var5 + 30, var6 + 18, -1);
        }
        net.minecraft.client.render.platform.Lighting.turnOnGui();
        GL11.glDisable(2896);
        GL11.glEnable(32826);
        GL11.glEnable(2903);
        GL11.glEnable(2896);
        net.minecraft.client.render.entity.ItemRenderer ir = (net.minecraft.client.render.entity.ItemRenderer) Names.field(tc, "itemRenderer").get(toast);
        ir.renderGuiItemWithEnchantmentGlint(this.textRenderer, this.getTextureManager(), a.icon, var5 + 8, var6 + 8);
        GL11.glDisable(2896);
        GL11.glDepthMask(true);
        GL11.glEnable(2929);
    }

    /** Per frame, right after GameRenderer.render: reads the frame once the scene is ready. */
    private final class Hook extends ToastGui {
        Hook(Minecraft mc) {
            super(mc);
        }

        @Override
        public void render() {
            if (simLiveLog && simLive() && !simFrozen) {
                try {
                    Field tf = Names.field(Minecraft.class, "timer");
                    Object timer = tf.get(SceneShot.this);
                    Field pt = Names.field(tf.getType(), "partialTick");
                    pt.setAccessible(true);
                    float partial = pt.getFloat(timer);
                    net.minecraft.entity.living.player.PlayerEntity pl = SceneShot.this.player;
                    double eye = pl.lastY + (pl.y - pl.lastY) * partial;
                    GameRenderer grl = SceneShot.this.gameRenderer;
                    float lastFov = Names.field(GameRenderer.class, "lastFov").getFloat(grl);
                    float nowFov = Names.field(GameRenderer.class, "movementFovMultiplier").getFloat(grl);
                    System.out.println("LIVEBOB tick=" + (ticksInWorld - simBase) + " partial=" + partial + " fovMult=" + (lastFov + (nowFov - lastFov) * partial)
                        + " wd=" + pl.walkDistance + " lwd=" + pl.lastWalkDistance + " bob=" + pl.bob + " lbob=" + pl.lastBob + " tilt=" + pl.tilt + " ltilt=" + pl.lastTilt
                        + " sprint=" + pl.isSprinting() + " sneak=" + SceneShot.this.options.sneakKey.pressed);
                    System.out.println("LIVEFRAME ms=" + (System.nanoTime() / 1000000L) + " tick=" + (ticksInWorld - simBase) + " partial=" + partial + " lastY=" + pl.lastY + " y=" + pl.y
                        + " eye=" + eye + " off=" + pl.eyeHeightSneakOffset + " sneak=" + SceneShot.this.options.sneakKey.pressed);
                } catch (Exception e) {
                    throw new RuntimeException(e);
                }
            }
            // vignette=<any> (A2b): GameGui.vignetteBrightness eases toward the light at the eyes 1% a frame (GameGui.renderVignette), so
            // the frame depends on how many frames ran: pinned to 0 at the start of every frame (the Rust side does the same)
            if (scene.getProperty("vignette") != null) {
                SceneShot.this.gui.vignetteBrightness = 0.0F;
            }
            boolean pinned = pinnedThisFrame;
            pinnedThisFrame = false;
            if (done || !pinned || quietTicks < 1) {
                return;
            }
            done = true;
            System.out.println("SceneShot: capturing with screen " + SceneShot.this.screen);
            try {
                if (toastIndex >= 0) {
                    drawPinnedToast();
                }
                capture();
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
            SceneShot.this.stop();
        }
    }

    /** True when the window of the scene's size does not fit on the desktop (or SCENESHOT_FBO=1): the capture frame is drawn offscreen. */
    private static boolean needsOffscreen(int sw, int sh) {
        if ("1".equals(System.getenv("SCENESHOT_FBO"))) {
            return true;
        }
        if ("0".equals(System.getenv("SCENESHOT_FBO"))) {
            return false;
        }
        DisplayMode desktop = Display.getDesktopDisplayMode();
        return sw > desktop.getWidth() || sh > desktop.getHeight();
    }

    private void bindCaptureFramebuffer(int sw, int sh) {
        if (fbo == 0) {
            if (!needsOffscreen(sw, sh)) {
                return;
            }
            DisplayMode desktop = Display.getDesktopDisplayMode();
            int max = GL11.glGetInteger(EXTFramebufferObject.GL_MAX_RENDERBUFFER_SIZE_EXT);
            if (sw > max || sh > max) {
                throw new IllegalStateException("SceneShot: the scene is " + sw + "x" + sh + " but the desktop is " + desktop.getWidth() + "x"
                    + desktop.getHeight() + " and the GPU's largest renderbuffer is " + max + ": cannot capture at this size on this machine");
            }
            System.out.println("SceneShot: window " + sw + "x" + sh + " vs desktop " + desktop.getWidth() + "x" + desktop.getHeight()
                + (("1".equals(System.getenv("SCENESHOT_FBO"))) ? " (SCENESHOT_FBO=1)" : " does not fit") + ": drawing the capture frame offscreen");
            fbo = EXTFramebufferObject.glGenFramebuffersEXT();
            fboColor = EXTFramebufferObject.glGenRenderbuffersEXT();
            fboDepth = EXTFramebufferObject.glGenRenderbuffersEXT();
            EXTFramebufferObject.glBindRenderbufferEXT(EXTFramebufferObject.GL_RENDERBUFFER_EXT, fboColor);
            EXTFramebufferObject.glRenderbufferStorageEXT(EXTFramebufferObject.GL_RENDERBUFFER_EXT, GL11.GL_RGBA8, sw, sh);
            EXTFramebufferObject.glBindRenderbufferEXT(EXTFramebufferObject.GL_RENDERBUFFER_EXT, fboDepth);
            EXTFramebufferObject.glRenderbufferStorageEXT(EXTFramebufferObject.GL_RENDERBUFFER_EXT, org.lwjgl.opengl.GL14.GL_DEPTH_COMPONENT24, sw, sh);
            EXTFramebufferObject.glBindFramebufferEXT(EXTFramebufferObject.GL_FRAMEBUFFER_EXT, fbo);
            EXTFramebufferObject.glFramebufferRenderbufferEXT(EXTFramebufferObject.GL_FRAMEBUFFER_EXT, EXTFramebufferObject.GL_COLOR_ATTACHMENT0_EXT,
                EXTFramebufferObject.GL_RENDERBUFFER_EXT, fboColor);
            EXTFramebufferObject.glFramebufferRenderbufferEXT(EXTFramebufferObject.GL_FRAMEBUFFER_EXT, EXTFramebufferObject.GL_DEPTH_ATTACHMENT_EXT,
                EXTFramebufferObject.GL_RENDERBUFFER_EXT, fboDepth);
            int status = EXTFramebufferObject.glCheckFramebufferStatusEXT(EXTFramebufferObject.GL_FRAMEBUFFER_EXT);
            if (status != EXTFramebufferObject.GL_FRAMEBUFFER_COMPLETE_EXT) {
                throw new IllegalStateException("SceneShot: the offscreen framebuffer is incomplete (0x" + Integer.toHexString(status) + ")");
            }
        }
        EXTFramebufferObject.glBindFramebufferEXT(EXTFramebufferObject.GL_FRAMEBUFFER_EXT, fbo);
    }

    private void capture() throws Exception {
        int w = this.width, h = this.height;
        GL11.glPixelStorei(GL11.GL_PACK_ALIGNMENT, 1);
        if (fbo != 0) {
            EXTFramebufferObject.glBindFramebufferEXT(EXTFramebufferObject.GL_FRAMEBUFFER_EXT, fbo);
            GL11.glReadBuffer(EXTFramebufferObject.GL_COLOR_ATTACHMENT0_EXT);
        } else {
            GL11.glReadBuffer(GL11.GL_BACK);
        }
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
        ClientChunkCache cache = (ClientChunkCache) Names.field(net.minecraft.world.World.class, "chunkSource").get(this.world);
        // the cache's list is never filled in 1.6.4 (loadChunk only puts into the map): scan around the camera
        int ccx = MathHelper.floor(d("x")) >> 4, ccz = MathHelper.floor(d("z")) >> 4;
        int count = 0;
        List<WorldChunk> lightChunks = new ArrayList<WorldChunk>();
        for (int cx = ccx - 32; cx <= ccx + 32; cx++) {
            for (int cz = ccz - 32; cz <= ccz + 32; cz++) {
                if (!cache.getChunk(cx, cz).isEmpty()) {
                    cw.write(cx + " " + cz + "\n");
                    count++;
                    lightChunks.add(cache.getChunk(cx, cz));
                }
            }
        }
        writeClientLight(new File(out.getParentFile(), "clientlight.nbt"), lightChunks);
        cw.write("# size " + w + "x" + h + " tick " + ticksInWorld + " paused-at " + pausedAt + "\n");
        if (fbo != 0) {
            // the frame was drawn into a framebuffer object: the port's render of this scene is drawn into one too (screens.py)
            cw.write("# offscreen " + w + "x" + h + "\n");
        }
        // the camera as resolved ("spawn+N" keys): the Rust side pins the same eye
        cw.write("# camera " + scene.getProperty("x") + " " + scene.getProperty("y") + " " + scene.getProperty("z") + "\n");
        cw.close();
        writeAtlas(new File(out.getParentFile(), "atlas.txt"), TextureAtlas.BLOCKS_LOCATION);
        writeAtlas(new File(out.getParentFile(), "atlas_items.txt"), TextureAtlas.ITEMS_LOCATION);
        if (specs != null && !specs.isEmpty()) {
            // what the entity renderers read of each scene entity, for comparing with the port
            Writer ew = new OutputStreamWriter(new FileOutputStream(new File(out.getParentFile(), "entities.txt")), "UTF-8");
            for (SceneEntities.Spec sp : specs) {
                ew.write("e" + sp.index + " " + sp.kind + " light " + sp.entity.getLightLevel(0.0F) + " pos " + sp.entity.x + " " + sp.entity.y + " "
                    + sp.entity.z + " ticks " + sp.entity.ticks + "\n");
            }
            ew.close();
        }
        if (particles != null && particles.created()) {
            particles.write(new File(out.getParentFile(), "particles.txt"));
        }
        if (scene.getProperty("dump") != null) {
            dumpLight(new File(out.getParentFile(), "light.txt"));
        }
        if (scene.getProperty("chestdump") != null) {
            // Q3: what the chest renderer read of each chest block entity of the client world (updateShape's neighbours, the cached metadata)
            Writer xw = new OutputStreamWriter(new FileOutputStream(new File(out.getParentFile(), "chests.txt")), "UTF-8");
            List<String> lines = new ArrayList<String>();
            for (Object o : new ArrayList<Object>(this.world.blockEntities)) {
                if (o instanceof net.minecraft.block.entity.ChestBlockEntity) {
                    Class<?> be = net.minecraft.block.entity.BlockEntity.class;
                    Class<?> cb = net.minecraft.block.entity.ChestBlockEntity.class;
                    lines.add(Names.field(be, "x").getInt(o) + " " + Names.field(be, "y").getInt(o) + " " + Names.field(be, "z").getInt(o)
                        + " type " + Names.field(cb, "chestType").getInt(o) + " double " + Names.field(cb, "doubleChest").getBoolean(o)
                        + " north " + (Names.field(cb, "northNeighbor").get(o) != null) + " east " + (Names.field(cb, "eastNeighbor").get(o) != null)
                        + " west " + (Names.field(cb, "westNeighbor").get(o) != null) + " south " + (Names.field(cb, "southNeighbor").get(o) != null)
                        + " meta " + Names.field(be, "metadata").getInt(o) + " progress " + Names.field(cb, "animationProgress").getFloat(o)
                        + " viewers " + Names.field(cb, "viewerCount").getInt(o));
                }
            }
            java.util.Collections.sort(lines);
            for (String l : lines) {
                xw.write(l + "\n");
            }
            xw.close();
        }
        if (scene.getProperty("outlinedump") != null) {
            dumpOutlines(new File(out.getParentFile(), "outline.txt"));
        }
        if (scene.getProperty("flatdump") != null) {
            // F1-FLAT2: the superflat presets as the original builds them (name, icon item, generator string)
            Writer fw = new OutputStreamWriter(new FileOutputStream(new File(out.getParentFile(), "presets.txt")), "UTF-8");
            for (Object pr : (List<?>) Names.field(net.minecraft.client.gui.screen.menu.world.FlatWorldPresetsScreen.class, "PRESETS").get(null)) {
                fw.write(Names.field(pr.getClass(), "presetName").get(pr) + "\t" + Names.field(pr.getClass(), "icon").getInt(pr) + "\t"
                    + Names.field(pr.getClass(), "presetLayers").get(pr) + "\n");
            }
            fw.close();
            // flatdump=<options>|<options>|...: what a Customize screen made of each string says it is (`getGeneratorOptions()` =
            // `FlatWorldGeneratorSettings.of(options).toString()`), tab separated, one per line
            Writer sw = new OutputStreamWriter(new FileOutputStream(new File(out.getParentFile(), "settings.txt")), "UTF-8");
            net.minecraft.client.gui.screen.menu.world.CreateWorldScreen dummy = new net.minecraft.client.gui.screen.menu.world.CreateWorldScreen(null);
            for (String opt : scene.getProperty("flatdump").split("\\|", -1)) {
                sw.write(opt + "\t" + new net.minecraft.client.gui.screen.menu.world.CustomizeFlatWorldScreen(dummy, opt).getGeneratorOptions() + "\n");
            }
            sw.close();
        }
        // the pause queued every chunk for the File IO Thread, which writes one chunk per 10 ms (ChunkIo.runTasks)
        // and dies with the JVM: wait for the queue to drain, or the save lacks most of the chunks of the frame
        Class<?> io = ChunkIo.class;
        Object instance = Names.field(io, "INSTANCE").get(null);
        java.lang.reflect.Method wait = Names.method(io, "waitUntilFinished");
        wait.setAccessible(true);
        long t0 = System.currentTimeMillis();
        wait.invoke(instance);
        System.out.println("SceneShot: saved " + out + " (" + w + "x" + h + ", " + count + " chunks, tick " + ticksInWorld
            + ", chunk writes drained in " + (System.currentTimeMillis() - t0) + " ms)");
    }

    /**
     * outlinedump=x0,y0,z0,x1,y1,z1 (D209): per block in the box, "x y z id meta minX minY minZ maxX maxY maxZ" (the doubles' raw bits as
     * hex) of what {@code renderBlockOutline} draws: after the block's collision query (a player near it) and the ray trace
     * (TorchBlock.rayTrace sets its facing's bounds), {@code updateShape} then {@code getOutlineShape}.
     */
    private void dumpOutlines(File file) throws Exception {
        String[] p = scene.getProperty("outlinedump").split(",");
        int[] b = new int[6];
        for (int i = 0; i < 6; i++) {
            b[i] = Integer.parseInt(p[i].trim());
        }
        Writer w = new OutputStreamWriter(new FileOutputStream(file), "UTF-8");
        for (int y = b[1]; y <= b[4]; y++) {
            for (int z = b[2]; z <= b[5]; z++) {
                for (int x = b[0]; x <= b[3]; x++) {
                    int id = this.world.getBlock(x, y, z);
                    if (id <= 0) {
                        continue;
                    }
                    net.minecraft.block.Block blk = net.minecraft.block.Block.BY_ID[id];
                    if (blk == null) {
                        continue;
                    }
                    blk.addCollisions(this.world, x, y, z, net.minecraft.util.math.Box.of(x - 1, y - 1, z - 1, x + 2, y + 2, z + 2),
                        new ArrayList<net.minecraft.util.math.Box>(), null);
                    blk.rayTrace(this.world, x, y, z, net.minecraft.util.math.Vec3d.of(x - 1.5, y + 0.5, z + 0.5),
                        net.minecraft.util.math.Vec3d.of(x + 0.5, y + 0.5, z + 0.5));
                    blk.updateShape(this.world, x, y, z);
                    net.minecraft.util.math.Box o = blk.getOutlineShape(this.world, x, y, z);
                    w.write(x + " " + y + " " + z + " " + id + " " + this.world.getBlockMetadata(x, y, z) + " "
                        + Long.toHexString(Double.doubleToRawLongBits(o.minX)) + " " + Long.toHexString(Double.doubleToRawLongBits(o.minY)) + " "
                        + Long.toHexString(Double.doubleToRawLongBits(o.minZ)) + " " + Long.toHexString(Double.doubleToRawLongBits(o.maxX)) + " "
                        + Long.toHexString(Double.doubleToRawLongBits(o.maxY)) + " " + Long.toHexString(Double.doubleToRawLongBits(o.maxZ)) + "\n");
                }
            }
        }
        w.close();
    }

    /**
     * The light the client's chunks hold when the frame is drawn (GFXFIX-3). The saved world holds the SERVER's light, which differs from the
     * client's wherever the server relit after it sent the chunk (trees the population added, leaf decay): vanilla draws the stale values, so the
     * port's scene render must read them too. Format (gzip, big endian): a compressed NBT compound, per chunk of chunks.txt "c<x>_<z>" with the
     * byte arrays "sky<i>" (absent without sky light) and "blk<i>" of each section the client chunk has, 2048 bytes each
     * (`ChunkNibbleStorage.data`, index y << 8 | z << 4 | x).
     */
    private void writeClientLight(File file, List<WorldChunk> chunks) throws Exception {
        net.minecraft.nbt.NbtCompound root = new net.minecraft.nbt.NbtCompound();
        for (WorldChunk c : chunks) {
            net.minecraft.nbt.NbtCompound t = new net.minecraft.nbt.NbtCompound();
            net.minecraft.world.chunk.WorldChunkSection[] secs = c.getSections();
            for (int i = 0; i < secs.length; i++) {
                if (secs[i] == null) {
                    continue;
                }
                net.minecraft.world.chunk.ChunkNibbleStorage sky = secs[i].getSkyLightStorage();
                if (sky != null) {
                    t.putByteArray("sky" + i, sky.data);
                }
                t.putByteArray("blk" + i, secs[i].getBlockLightStorage().data);
            }
            root.putCompound("c" + c.chunkX + "_" + c.chunkZ, t);
        }
        FileOutputStream fo = new FileOutputStream(file);
        net.minecraft.nbt.NbtIo.writeCompressed(root, fo);
        fo.close();
    }

    /** Debug: "x y z block meta sky block lightColor" of the client world's chunk light over the box of the scene's "dump" key. */
    private void dumpLight(File file) throws Exception {
        String[] p = scene.getProperty("dump").split(",");
        int[] b = new int[6];
        for (int i = 0; i < 6; i++) {
            b[i] = Integer.parseInt(p[i].trim());
        }
        java.lang.reflect.Method getChunkAt = Names.method(net.minecraft.world.World.class, "getChunkAt", int.class, int.class);
        getChunkAt.setAccessible(true);
        java.lang.reflect.Method getLightAt = Names.method(WorldChunk.class, "getLightAt", net.minecraft.world.LightType.class,
            int.class, int.class, int.class);
        getLightAt.setAccessible(true);
        Writer w = new OutputStreamWriter(new FileOutputStream(file), "UTF-8");
        for (int y = b[1]; y <= b[4]; y++) {
            for (int z = b[2]; z <= b[5]; z++) {
                for (int x = b[0]; x <= b[3]; x++) {
                    Object c = getChunkAt.invoke(this.world, x >> 4, z >> 4);
                    int sky = (Integer) getLightAt.invoke(c, net.minecraft.world.LightType.SKY, x & 15, y, z & 15);
                    int blk = (Integer) getLightAt.invoke(c, net.minecraft.world.LightType.BLOCK, x & 15, y, z & 15);
                    w.write(x + " " + y + " " + z + " " + this.world.getBlock(x, y, z) + " " + this.world.getBlockMetadata(x, y, z)
                        + " " + sky + " " + blk + " " + this.world.getLightColor(x, y, z, 0) + "\n");
                }
            }
        }
        w.close();
    }

    /** The stitched block atlas: "size W H", then "name x y w h frames" per sprite (sorted by name). */
    private void writeAtlas(File file, Object location) throws Exception {
        TextureAtlas atlas = (TextureAtlas) this.getTextureManager().get((net.minecraft.client.resource.Identifier) location);
        GL11.glBindTexture(GL11.GL_TEXTURE_2D, atlas.getGlId());
        int aw = GL11.glGetTexLevelParameteri(GL11.GL_TEXTURE_2D, 0, GL11.GL_TEXTURE_WIDTH);
        int ah = GL11.glGetTexLevelParameteri(GL11.GL_TEXTURE_2D, 0, GL11.GL_TEXTURE_HEIGHT);
        Map<?, ?> stitched = (Map<?, ?>) Names.field(TextureAtlas.class, "stitchedSprites").get(atlas);
        Field frames = Names.field(TextureAtlasSprite.class, "frames");
        Field fw = Names.field(TextureAtlasSprite.class, "width"), fh = Names.field(TextureAtlasSprite.class, "height");
        Field fx = Names.field(TextureAtlasSprite.class, "x"), fy = Names.field(TextureAtlasSprite.class, "y");
        TreeMap<String, Object> sorted = new TreeMap<String, Object>();
        for (Map.Entry<?, ?> e : stitched.entrySet()) {
            sorted.put((String) e.getKey(), e.getValue());
        }
        Writer w = new OutputStreamWriter(new FileOutputStream(file), "UTF-8");
        w.write("size " + aw + " " + ah + "\n");
        for (Map.Entry<String, Object> e : sorted.entrySet()) {
            Object s = e.getValue();
            w.write(e.getKey() + " " + fx.getInt(s) + " " + fy.getInt(s) + " " + fw.getInt(s) + " " + fh.getInt(s) + " "
                + ((List<?>) frames.get(s)).size() + "\n");
        }
        w.close();
    }
}
