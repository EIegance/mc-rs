package screens;

import net.minecraft.client.gui.screen.Screen;
import oracle.Names;

/** GUI-AUDIT: the {@code do=} script of a menu scene (see {@link GuiPin}), run on a screen. */
final class Script {
    private Script() {
    }

    /** The script: {@code click:x:y[:button]} (GUI units), {@code type:text} (one key event per char, key code 0), {@code key:code[:char]}, {@code tick:n}. */
    static void run(Screen inner, String script) {
        if (script == null || script.trim().isEmpty()) {
            return;
        }
        for (String op : script.split(";")) {
            String[] f = op.trim().split(":", 2);
            String arg = f.length > 1 ? f[1] : "";
            switch (f[0]) {
                case "click": {
                    String[] a = arg.split(":");
                    mouseClickedOf(inner, Integer.parseInt(a[0].trim()), Integer.parseInt(a[1].trim()), a.length > 2 ? Integer.parseInt(a[2].trim()) : 0);
                    break;
                }
                case "type":
                    for (int i = 0; i < arg.length(); i++) {
                        keyPressedOf(inner, arg.charAt(i), 0);
                    }
                    break;
                case "key": {
                    String[] a = arg.split(":");
                    keyPressedOf(inner, a.length > 1 ? (char) Integer.parseInt(a[1].trim()) : '\0', Integer.parseInt(a[0].trim()));
                    break;
                }
                case "tick":
                    for (int i = Integer.parseInt(arg.trim()); i > 0; i--) {
                        inner.tick();
                    }
                    break;
                default:
                    throw new IllegalArgumentException("Script: unknown step " + op);
            }
        }
    }

    /** The protected {@code mouseClicked} / {@code keyPressed} of the wrapped screen (not callable from this package). */
    private static void mouseClickedOf(Screen inner, int x, int y, int button) {
        try {
            Names.method(Screen.class, "mouseClicked", int.class, int.class, int.class).invoke(inner, x, y, button);
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
    }

    private static void keyPressedOf(Screen inner, char chr, int key) {
        try {
            Names.method(Screen.class, "keyPressed", char.class, int.class).invoke(inner, chr, key);
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
    }
}
