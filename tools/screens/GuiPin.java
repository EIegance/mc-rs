package screens;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screen.Screen;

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

    private void run() {
        Script.run(this.inner, this.script);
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
