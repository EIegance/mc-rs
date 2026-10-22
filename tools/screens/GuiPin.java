package screens;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screen.Screen;
import oracle.Names;

/**
 * GUI-AUDIT: a screen held still for the visual oracle. The wrapped screen is drawn with the mouse where the scene says, its ticks do not
 * run (the scene's {@code ticks=N} are run once, in {@code init}: a blinking cursor, a title screen's panorama, a death screen's buttons
 * are then the same in both clients), and a small script ({@code do=click:x:y;type:abc;key:200;tick:3}) runs after the first init.
 * The Rust client reads the same two keys ({@code mouse=}, {@code do=}) in {@code menu_scene.rs}.
 */
final class GuiPin extends Screen {
    private final Screen inner;
    private final int mx;
    private final int my;
    private final String script;
    private boolean ran;

    GuiPin(Screen inner, int mx, int my, String script) {
        this.inner = inner;
        this.mx = mx;
        this.my = my;
        this.script = script;
    }

    @Override
    public void init(Minecraft minecraft, int width, int height) {
        super.init(minecraft, width, height);
        this.inner.init(minecraft, width, height);
        if (!this.ran) {
            this.ran = true;
            this.run();
        }
    }

    /** The script: {@code click:x:y[:button]} (GUI units), {@code type:text} (one key event per char, key code 0), {@code key:code[:char]}, {@code tick:n}. */
    private void run() {
        if (this.script == null || this.script.trim().isEmpty()) {
            return;
        }
        for (String op : this.script.split(";")) {
            String[] f = op.trim().split(":", 2);
            String arg = f.length > 1 ? f[1] : "";
            switch (f[0]) {
                case "click": {
                    String[] a = arg.split(":");
                    this.mouseClickedOf(Integer.parseInt(a[0].trim()), Integer.parseInt(a[1].trim()), a.length > 2 ? Integer.parseInt(a[2].trim()) : 0);
                    break;
                }
                case "type":
                    for (int i = 0; i < arg.length(); i++) {
                        this.keyPressedOf(arg.charAt(i), 0);
                    }
                    break;
                case "key": {
                    String[] a = arg.split(":");
                    this.keyPressedOf(a.length > 1 ? (char) Integer.parseInt(a[1].trim()) : '\0', Integer.parseInt(a[0].trim()));
                    break;
                }
                case "tick":
                    for (int i = Integer.parseInt(arg.trim()); i > 0; i--) {
                        this.inner.tick();
                    }
                    break;
                default:
                    throw new IllegalArgumentException("GuiPin: unknown step " + op);
            }
        }
    }

    /** The protected {@code mouseClicked} / {@code keyPressed} of the wrapped screen (not callable from this package). */
    private void mouseClickedOf(int x, int y, int button) {
        try {
            Names.method(Screen.class, "mouseClicked", int.class, int.class, int.class).invoke(this.inner, x, y, button);
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
    }

    private void keyPressedOf(char chr, int key) {
        try {
            Names.method(Screen.class, "keyPressed", char.class, int.class).invoke(this.inner, chr, key);
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
    }

    @Override
    public void render(int mouseX, int mouseY, float tickDelta) {
        this.inner.render(this.mx, this.my, tickDelta);
    }

    @Override
    public void tick() {
        // held still
    }

    @Override
    public void keyPressed(char chr, int key) {
    }

    @Override
    public void mouseClicked(int mouseX, int mouseY, int button) {
    }

    @Override
    public void removed() {
        this.inner.removed();
    }

    @Override
    public boolean shouldPauseGame() {
        return this.inner.shouldPauseGame();
    }
}
