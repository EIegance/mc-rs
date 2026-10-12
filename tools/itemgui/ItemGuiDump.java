package itemgui;

import java.io.FileOutputStream;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

import net.minecraft.block.Block;
import net.minecraft.client.render.block.BlockRenderer;
import net.minecraft.client.render.texture.Sprite;
import net.minecraft.client.render.texture.SpriteRegistry;
import net.minecraft.client.world.color.FoliageColors;
import net.minecraft.client.world.color.GrassColors;
import net.minecraft.enchantment.Enchantment;
import net.minecraft.item.CreativeModeTab;
import net.minecraft.item.Item;
import net.minecraft.item.ItemStack;
import net.minecraft.locale.Language;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;

/**
 * Dumps what the creative and survival inventory screens of the ORIGINAL client need about items (run by
 * tools/scripts/gen_item_gui_table.py: compiled against the named jar, remapped to official names, run against
 * Mojang's client.jar, like the oracle probes - DECISIONS D30):
 *
 * tab    id name iconItem texture scrollbar tooltips                      CreativeModeTab.ALL
 * list   tab|search id meta ench                                          tab.addItems / CreativeInventoryScreen.search
 * item   id meta ench rarity glint atlas is3d layered sprite0 tint0 sprite1 tint1 maxSize maxDamage tooltip
 * block  id meta renderType color minX minY minZ maxX maxY maxZ sprites(face, meta)x6 sprites(face)x6
 * forced name sprite                                                      the beacon's forced sprites
 *
 * Fields are tab-separated; tooltip lines are joined with U+0001 and hold translation markers instead of text (see
 * markers()). Sprites are the names given to SpriteRegistry.registerSprite (a recording registry: no textures are
 * loaded), "-" for none. The grass and foliage colour maps are loaded from the jar as the client's reload listeners do.
 */
public final class ItemGuiDump {

    private static final Map<Object, String> NAMES = new java.util.IdentityHashMap<Object, String>();

    private static Sprite sprite(final String name) {
        Object p = Proxy.newProxyInstance(Sprite.class.getClassLoader(), new Class<?>[] {Sprite.class}, new InvocationHandler() {
            public Object invoke(Object proxy, Method m, Object[] args) {
                String n = m.getName();
                Class<?> r = m.getReturnType();
                if (r == String.class) return name;
                if (r == int.class) return 16;
                if (r == float.class) return 0.0F;
                if (r == boolean.class) return proxy == args[0];
                if (n.equals("hashCode")) return System.identityHashCode(proxy);
                return null;
            }
        });
        NAMES.put(p, name);
        return (Sprite) p;
    }

    private static String name(Sprite s) {
        if (s == null) return "-";
        String n = NAMES.get(s);
        return n == null ? "?" : n;
    }

    private static String ench(ItemStack s) {
        if (s.id != Item.ENCHANTED_BOOK.id) return "-";
        NbtList l = Item.ENCHANTED_BOOK.getStoredEnchantments(s);
        if (l == null || l.size() != 1) return "-";
        NbtCompound c = (NbtCompound) l.get(0);
        return c.getShort("id") + ":" + c.getShort("lvl");
    }

    /**
     * The translations replaced by markers, so that no text of the language file ends up in the table: every key
     * translates to U+E000 key U+E001, then one U+E002 %n$s U+E003 per format argument of the real value (the
     * arguments are captured, possibly holding markers themselves), then U+E004. The client resolves the markers
     * with the user's own language files. Private-use characters survive String.trim().
     */
    private static Map<String, String> markers() throws java.io.IOException {
        java.io.BufferedReader r = new java.io.BufferedReader(new java.io.InputStreamReader(
                ItemGuiDump.class.getResourceAsStream("/assets/minecraft/lang/en_US.lang"), "UTF-8"));
        java.util.regex.Pattern illegal = java.util.regex.Pattern.compile("%(\\d+\\$)?[\\d\\.]*[df]");
        java.util.regex.Pattern arg = java.util.regex.Pattern.compile("%(?:(\\d+)\\$)?s");
        Map<String, String> out = new java.util.HashMap<String, String>();
        for (String line; (line = r.readLine()) != null; ) {
            if (line.isEmpty() || line.charAt(0) == '#') continue;
            int eq = line.indexOf('=');
            if (eq < 0) continue;
            String key = line.substring(0, eq);
            String value = illegal.matcher(line.substring(eq + 1)).replaceAll("%$1s");
            java.util.regex.Matcher m = arg.matcher(value);
            int seq = 0, max = 0;
            while (m.find()) {
                if (m.group(1) != null) max = Math.max(max, Integer.parseInt(m.group(1)));
                else max = Math.max(max, ++seq);
            }
            StringBuilder sb = new StringBuilder("").append(key).append('');
            for (int i = 1; i <= max; i++) sb.append('').append('%').append(i).append("$s").append('');
            out.put(key, sb.append('').toString());
        }
        return out;
    }

    /** {@code TextureUtil.getPixels}: the image's ARGB pixels. */
    private static int[] pixels(String path) throws java.io.IOException {
        java.awt.image.BufferedImage img = javax.imageio.ImageIO.read(ItemGuiDump.class.getResourceAsStream(path));
        int w = img.getWidth(), h = img.getHeight();
        int[] px = new int[w * h];
        img.getRGB(0, 0, w, h, px, 0, w);
        return px;
    }

    private static String key(ItemStack s) {
        return s.id + "\t" + s.getMetadata() + "\t" + ench(s);
    }

    public static void main(String[] args) throws Exception {
        Writer out = new OutputStreamWriter(new FileOutputStream(args[0]), "UTF-8");
        // what GrassColorReloader / FoliageColorReloader do at resource load: the colour maps from the jar
        GrassColors.set(pixels("/assets/minecraft/textures/colormap/grass.png"));
        FoliageColors.set(pixels("/assets/minecraft/textures/colormap/foliage.png"));
        Language.setTranslations(markers());
        Block.class.getName();
        Item.class.getName();
        SpriteRegistry reg = (SpriteRegistry) Proxy.newProxyInstance(SpriteRegistry.class.getClassLoader(),
                new Class<?>[] {SpriteRegistry.class}, new InvocationHandler() {
            public Object invoke(Object proxy, Method m, Object[] a) {
                if (m.getName().equals("hashCode")) return 0;
                if (m.getName().equals("equals")) return proxy == a[0];
                if (m.getName().equals("toString")) return "registry";
                return sprite((String) a[0]);
            }
        });
        for (Block b : Block.BY_ID) if (b != null) b.registerSprites(reg);
        for (Item i : Item.BY_ID) if (i != null) i.registerSprites(reg);

        Map<String, ItemStack> stacks = new LinkedHashMap<String, ItemStack>();
        for (CreativeModeTab t : CreativeModeTab.ALL) {
            out.write("tab\t" + t.getId() + "\t" + t.getName() + "\t" + t.getIconItem() + "\t" + t.getTexture() + "\t"
                    + (t.hasScrollbar() ? 1 : 0) + "\t" + (t.hasTooltips() ? 1 : 0) + "\n");
            ItemStack icon = new ItemStack(t.getIcon());
            stacks.put(key(icon), icon);
            List<ItemStack> l = new ArrayList<ItemStack>();
            t.addItems(l);
            for (ItemStack s : l) {
                out.write("list\t" + t.getId() + "\t" + key(s) + "\n");
                stacks.put(key(s), s);
            }
        }
        // CreativeInventoryScreen.search(): every item with a tab (addToCreativeMenu with a null tab), then every
        // enchantment's books
        List<ItemStack> all = new ArrayList<ItemStack>();
        for (Item i : Item.BY_ID) {
            if (i != null && i.getCreativeModeTab() != null) i.addToCreativeMenu(i.id, null, all);
        }
        for (Enchantment e : Enchantment.BY_ID) {
            if (e != null && e.category != null) Item.ENCHANTED_BOOK.addToCreativeMenu(e, all);
        }
        for (ItemStack s : all) {
            out.write("list\tsearch\t" + key(s) + "\n");
            stacks.put(key(s), s);
        }
        // every item at metadata 0 too (crafting results and the like)
        for (Item i : Item.BY_ID) {
            if (i == null) continue;
            if (i.id < 256 && Block.BY_ID[i.id] == null) continue;
            ItemStack s = new ItemStack(i, 1, 0);
            if (!stacks.containsKey(key(s))) stacks.put(key(s), s);
        }

        for (ItemStack s : stacks.values()) {
            Item it = s.getItem();
            boolean is3d = s.getAtlasType() == 0 && BlockRenderer.isItem3d(Block.BY_ID[s.id].getRenderType());
            String s0, s1 = "-";
            int t0, t1 = 0;
            if (it.isLayered()) {
                s0 = name(it.getSprite(s.getMetadata(), 0));
                s1 = name(it.getSprite(s.getMetadata(), 1));
                t0 = it.getColorTint(s, 0);
                t1 = it.getColorTint(s, 1);
            } else {
                s0 = name(s.getSprite());
                t0 = it.getColorTint(s, 0);
            }
            List<String> tip;
            try {
                tip = s.getTooltip(null, false);
            } catch (RuntimeException e) {
                tip = new ArrayList<String>();
                tip.add(s.getHoverName());
            }
            StringBuilder sb = new StringBuilder();
            for (int k = 0; k < tip.size(); k++) {
                if (k > 0) sb.append('\u0001');
                sb.append(tip.get(k));
            }
            out.write("item\t" + key(s) + "\t" + s.getRarity().formatting + "\t" + (s.hasEnchantmentGlint() ? 1 : 0) + "\t"
                    + s.getAtlasType() + "\t" + (is3d ? 1 : 0) + "\t" + (it.isLayered() ? 1 : 0) + "\t" + s0 + "\t"
                    + Integer.toHexString(t0) + "\t" + s1 + "\t" + Integer.toHexString(t1) + "\t" + s.getMaxSize() + "\t"
                    + s.getMaxDamage() + "\t" + sb + "\n");
            if (is3d) {
                Block b = Block.BY_ID[s.id];
                int meta = s.getMetadata();
                if (b == Block.DISPENSER || b == Block.DROPPER || b == Block.FURNACE) meta = 3;
                if (b.getRenderType() == 16) meta = 1;
                b.resetShape();
                StringBuilder line = new StringBuilder("block\t" + s.id + "\t" + s.getMetadata() + "\t" + b.getRenderType() + "\t"
                        + Integer.toHexString(b.getColor(meta)) + "\t" + b.getMinX() + "\t" + b.getMinY() + "\t" + b.getMinZ()
                        + "\t" + b.getMaxX() + "\t" + b.getMaxY() + "\t" + b.getMaxZ());
                for (int f = 0; f < 6; f++) line.append('\t').append(name(b.getSprite(f, meta)));
                for (int f = 0; f < 6; f++) line.append('\t').append(name(b.getSprite(f)));
                out.write(line + "\n");
            }
        }
        out.write("forced\tobsidian\t" + name(Block.OBSIDIAN.getSprite(1)) + "\n");
        out.write("forced\tbeacon\t" + name(Block.BEACON.getSprite(1)) + "\n");
        out.write("forced\tglass\t" + name(Block.GLASS.getSprite(1)) + "\n");
        out.close();
    }
}
