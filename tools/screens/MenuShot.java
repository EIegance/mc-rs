package screens;

import java.awt.image.BufferedImage;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStreamReader;
import java.lang.reflect.Field;
import java.net.Proxy;
import java.nio.ByteBuffer;
import java.util.Properties;

import javax.imageio.ImageIO;

import net.minecraft.client.Minecraft;
import net.minecraft.client.Session;
import net.minecraft.client.gui.ToastGui;
import net.minecraft.client.gui.screen.ConfirmScreen;
import net.minecraft.client.gui.screen.CreditsScreen;
import net.minecraft.client.gui.screen.FatalErrorScreen;
import net.minecraft.client.gui.screen.OutOfMemoryScreen;
import net.minecraft.client.gui.screen.Screen;
import net.minecraft.client.gui.ChatMessageUri;
import net.minecraft.client.gui.screen.game.ChatScreen;
import net.minecraft.client.gui.screen.game.ConfirmChatLinkScreen;
import net.minecraft.client.gui.screen.menu.TitleScreen;
import net.minecraft.client.gui.screen.menu.multiplayer.AddServerScreen;
import net.minecraft.client.gui.screen.menu.multiplayer.DirectConnectScreen;
import net.minecraft.client.gui.screen.menu.multiplayer.DisconnectedScreen;
import net.minecraft.client.gui.screen.menu.multiplayer.MultiplayerScreen;
import net.minecraft.client.gui.screen.menu.options.ChatOptionsScreen;
import net.minecraft.client.gui.screen.menu.options.ControlsOptionsScreen;
import net.minecraft.client.gui.screen.menu.options.LanguageOptionsScreen;
import net.minecraft.client.gui.screen.menu.options.OptionsScreen;
import net.minecraft.client.gui.screen.menu.options.SnooperScreen;
import net.minecraft.client.gui.screen.menu.options.VideoOptionsScreen;
import net.minecraft.client.gui.screen.menu.resourcepacks.ResourcePacksScreen;
import net.minecraft.client.gui.screen.menu.world.CreateWorldScreen;
import net.minecraft.client.gui.screen.menu.world.EditWorldScreen;
import net.minecraft.client.gui.screen.menu.world.SelectWorldScreen;
import net.minecraft.client.options.ServerListEntry;
import oracle.Names;

import org.lwjgl.BufferUtils;
import org.lwjgl.opengl.GL11;

/**
 * GUI-AUDIT: the visual oracle for the menu screens that need no world (the title screen, the world list, Create World, the server list,
 * the option screens, the credits ...). Runs Mojang's ORIGINAL 1.6.4 client like {@link SceneShot} (same compile and remap), but starts no
 * world: the boot screen is replaced by the scene's {@code menu=<name>} held still by {@link GuiPin}, and the frame is read after a few
 * frames. tools/scripts/screens.py runs it for a scene with a {@code menu=} key; the Rust client takes the same file with {@code --menu}.
 *
 * Keys: menu, width, height, mouse=x:y (GUI units, default -1:-1), ticks=N, do=script (see GuiPin), seed (the title screen's splash Random),
 * name (a world folder, for edit_world), text (fatal / disconnected / confirm_link strings: title|description or title|reason).
 */
public final class MenuShot extends Minecraft {
    private final Properties spec;
    private final File out;
    private int phase;
    private boolean opened;
    private boolean pinnedThisFrame;
    private int framesAfterOpen;
    private boolean done;

    private MenuShot(Session s, File gameDir, File assets, Properties spec, File out) {
        super(s, Integer.parseInt(spec.getProperty("width", "854")), Integer.parseInt(spec.getProperty("height", "480")),
              false, false, gameDir, assets, new File(gameDir, "resourcepacks"), Proxy.NO_PROXY, "1.6.4");
        this.spec = spec;
        this.out = out;
    }

    public static void main(String[] args) throws Exception {
        File specFile = new File(args[0]);
        File gameDir = new File(args[1]);
        File assets = new File(args[2]);
        File out = new File(args[3]);
        Properties p = new Properties();
        InputStreamReader r = new InputStreamReader(new FileInputStream(specFile), "UTF-8");
        p.load(r);
        r.close();
        System.setProperty("java.net.preferIPv4Stack", "true");
        MenuShot mc = new MenuShot(new Session(p.getProperty("username", "Oracle"), "-"), gameDir, assets, p, out);
        Thread.currentThread().setName("Minecraft main thread");
        mc.run();
    }

    @Override
    public void openScreen(Screen screen) {
        if (phase == 0 && screen instanceof TitleScreen) {
            phase = 1;
            this.toast = new Hook(this);
            super.openScreen(new Screen());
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
        if (phase != 1) {
            return;
        }
        try {
            if (!opened) {
                opened = true;
                String mouse = spec.getProperty("mouse", "-1:-1");
                String[] m = mouse.split(":");
                Screen target = make();
                if (target instanceof ChatScreen) {
                    // (the chat screen is not wrapped: ChatGui.isChatFocused asks `screen instanceof ChatScreen`)
                    this.openScreen(target);
                } else {
                    this.openScreen(new GuiPin(target, Integer.parseInt(m[0].trim()), Integer.parseInt(m[1].trim()), spec.getProperty("do")));
                }
            }
            if (this.screen instanceof ChatScreen && "chatlinks".equals(spec.getProperty("menu"))) {
                probeLinks();
                this.stop();
                return;
            }
            Field tf = Names.field(Minecraft.class, "timer");
            Object timer = tf.get(this);
            Field pt = Names.field(tf.getType(), "partialTick");
            pt.setAccessible(true);
            pt.setFloat(timer, 0.0F);
            if (this.screen instanceof GuiPin) {
                framesAfterOpen++;
            }
            pinnedThisFrame = true;
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    /** LINKPROBE lines: what {@code getUriAt} answers for every third pixel of the window (the rawUri and the URI, or the exception). */
    private void probeLinks() {
        for (int y = 0; y < this.height; y += 3) {
            for (int x = 0; x < this.width; x += 3) {
                try {
                    ChatMessageUri u = this.gui.getChat().getUriAt(x, y);
                    if (u != null) {
                        java.net.URI uri = u.getUri();
                        System.out.println("LINKPROBE " + x + " " + y + " [" + u.getRawUri() + "] " + uri);
                    }
                } catch (RuntimeException e) {
                    System.out.println("LINKPROBE " + x + " " + y + " EXC " + e.getClass().getSimpleName());
                }
            }
        }
        System.out.println("LINKPROBE done");
    }

    private Screen make() throws Exception {
        String menu = spec.getProperty("menu");
        String[] text = spec.getProperty("text", "").split("\\|", -1);
        Screen parent = null;
        switch (menu) {
            case "title": {
                // the splash is drawn from the screen class's static unseeded Random: seeded like the Rust client's title Random
                Field rf = Names.field(TitleScreen.class, "RANDOM");
                rf.setAccessible(true);
                ((java.util.Random) rf.get(null)).setSeed(Long.parseLong(spec.getProperty("seed", "1").trim()));
                return new TitleScreen();
            }
            case "select_world":
                return new SelectWorldScreen(parent);
            case "create_world":
                return new CreateWorldScreen(parent);
            case "edit_world":
                return new EditWorldScreen(parent, spec.getProperty("name", "World1"));
            case "delete_confirm":
                return SelectWorldScreen.createDeleteWorldConfirmationScreen(parent, spec.getProperty("name", "New World"), 0);
            case "multiplayer":
                return new MultiplayerScreen(parent);
            case "add_server": {
                ServerListEntry e = new ServerListEntry(spec.getProperty("name", "Minecraft Server"), spec.getProperty("ip", ""));
                return new AddServerScreen(parent, e);
            }
            case "direct_connect":
                return new DirectConnectScreen(parent, new ServerListEntry("Minecraft Server", ""));
            case "disconnected":
                return new DisconnectedScreen(parent, text.length > 0 && !text[0].isEmpty() ? text[0] : "disconnect.lost",
                    text.length > 1 && !text[1].isEmpty() ? text[1] : "disconnect.genericReason", new Object[] {text.length > 2 ? text[2] : "Connection reset"});
            case "options":
                return new OptionsScreen(parent, this.options);
            case "video":
                return new VideoOptionsScreen(parent, this.options);
            case "controls":
                return new ControlsOptionsScreen(parent, this.options);
            case "language":
                return new LanguageOptionsScreen(parent, this.options, this.getLanguageManager());
            case "chat_options":
                return new ChatOptionsScreen(parent, this.options);
            case "snooper":
                return new SnooperScreen(parent, this.options);
            case "respacks":
                return new ResourcePacksScreen(parent, this.options);
            case "credits":
                return new CreditsScreen();
            case "fatal":
                return new FatalErrorScreen(text.length > 0 && !text[0].isEmpty() ? text[0] : "Unable to load words", text.length > 1 ? text[1] : "boom");
            case "oom":
                return new OutOfMemoryScreen();
            case "confirm":
                return new ConfirmScreen(parent, text.length > 0 ? text[0] : "Title", text.length > 1 ? text[1] : "Description", 0);
            case "chatlinks": {
                // the links of the chat (ChatGui.getUriAt / ChatMessageUri): chatlines=a|b|c are added, probed with probe= (GUI-AUDIT)
                this.gui.getChat().clear();
                for (String l : spec.getProperty("chatlines", "").split("\\|", -1)) {
                    this.gui.getChat().addMessage(l);
                }
                return new ChatScreen("") {
                    @Override
                    public void tick() {
                        // held still
                    }
                };
            }
            case "confirm_link":
                return new ConfirmChatLinkScreen(parent, text.length > 0 && !text[0].isEmpty() ? text[0] : "http://example.com/a", 0, spec.getProperty("trusted") != null);
            default:
                throw new IllegalArgumentException("MenuShot: unknown menu " + menu);
        }
    }

    private final class Hook extends ToastGui {
        Hook(Minecraft mc) {
            super(mc);
        }

        @Override
        public void render() {
            boolean pinned = pinnedThisFrame;
            pinnedThisFrame = false;
            if (done || !pinned || framesAfterOpen < Integer.parseInt(spec.getProperty("frames", "4").trim())) {
                return;
            }
            done = true;
            System.out.println("MenuShot: capturing " + spec.getProperty("menu") + " with screen " + MenuShot.this.screen);
            try {
                capture();
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
            MenuShot.this.stop();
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
    }
}
