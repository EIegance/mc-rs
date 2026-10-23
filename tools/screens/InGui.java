package screens;

import java.lang.reflect.Field;
import java.util.Properties;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screen.Screen;
import net.minecraft.client.gui.screen.game.BookEditScreen;
import net.minecraft.client.gui.screen.game.ChatScreen;
import net.minecraft.client.gui.screen.game.DeathScreen;
import net.minecraft.client.gui.screen.game.SleepingChatScreen;
import net.minecraft.client.gui.screen.menu.GameMenuScreen;
import net.minecraft.client.gui.screen.menu.world.OpenToLanScreen;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;
import net.minecraft.nbt.NbtString;
import oracle.Names;

/**
 * GUI-AUDIT: the screens of a world scene (SceneShot's {@code ingui=<name>}), held still ({@link GuiPin}; the chat screens by subclass, because
 * {@code ChatGui.isChatFocused} asks {@code screen instanceof ChatScreen}). Keys: {@code ingui}, {@code mouse=x:y}, {@code do=script},
 * {@code text=} (the chat screen's initial text), {@code chatlines=a|b|c} (lines added to the chat before it opens), {@code score=N},
 * {@code hardcore=1} (death screen), {@code book=unsigned|signed|read}, {@code pages=a|b|c}, {@code title=}. The Rust client reads the same keys
 * in {@code menu_scene.rs} (MenuSpec) and {@code main.rs} (open_ingui).
 */
final class InGui {
    private InGui() {
    }

    /** Called once when the screen opens (tick 100): the chat lines go in, the player's score is set. */
    static Screen open(Minecraft mc, Properties spec) throws Exception {
        String name = spec.getProperty("ingui");
        String lines = spec.getProperty("chatlines");
        if (lines != null) {
            mc.gui.getChat().clear();
            for (String l : lines.split("\\|", -1)) {
                mc.gui.getChat().addMessage(l);
            }
        }
        String[] m = spec.getProperty("mouse", "-1:-1").split(":");
        int mx = Integer.parseInt(m[0].trim());
        int my = Integer.parseInt(m[1].trim());
        String script = spec.getProperty("do");
        switch (name) {
            case "gamemenu":
                return new GuiPin(new GameMenuScreen(), mx, my, script);
            case "death": {
                if (spec.getProperty("hardcore") != null) {
                    Object data = mc.world.getData();
                    Field f = Names.field(data.getClass(), "hardcore");
                    f.setAccessible(true);
                    f.setBoolean(data, true);
                }
                mc.player.setScore(Integer.parseInt(spec.getProperty("score", "0").trim()));
                return new GuiPin(new DeathScreen(), mx, my, script);
            }
            case "chat":
                return new ChatScreen(spec.getProperty("text", "")) {
                    private boolean ran;

                    @Override
                    public void init() {
                        super.init();
                        if (!this.ran) {
                            this.ran = true;
                            Script.run(this, script);
                        }
                    }

                    @Override
                    public void tick() {
                        // held still
                    }
                };
            case "sleep":
                return new SleepingChatScreen() {
                    private boolean ran;

                    @Override
                    public void init() {
                        super.init();
                        if (!this.ran) {
                            this.ran = true;
                            Script.run(this, script);
                        }
                    }

                    @Override
                    public void tick() {
                        // held still
                    }
                };
            case "lan":
                return new GuiPin(new OpenToLanScreen(null), mx, my, script);
            case "book": {
                String kind = spec.getProperty("book", "unsigned");
                ItemStack book = new ItemStack(kind.equals("unsigned") ? 386 : 387, 1, 0);
                NbtCompound tag = new NbtCompound();
                NbtList pages = new NbtList("pages");
                int i = 1;
                for (String p : spec.getProperty("pages", "").split("\\|", -1)) {
                    pages.addElement(new NbtString(String.valueOf(i++), p));
                }
                tag.put("pages", pages);
                if (!kind.equals("unsigned")) {
                    tag.putString("author", "Oracle");
                    tag.putString("title", spec.getProperty("title", "A Book"));
                }
                book.setNbt(tag);
                return new GuiPin(new BookEditScreen(mc.player, book, kind.equals("unsigned")), mx, my, script);
            }
            default:
                throw new IllegalArgumentException("InGui: unknown screen " + name);
        }
    }
}
