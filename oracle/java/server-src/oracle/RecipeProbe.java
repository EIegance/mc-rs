package oracle;

import java.io.Writer;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;

import net.minecraft.crafting.CraftingManager;
import net.minecraft.crafting.recipe.Recipe;
import net.minecraft.crafting.recipe.ShapedRecipe;
import net.minecraft.crafting.recipe.ShapelessRecipe;
import net.minecraft.inventory.CraftingInventory;
import net.minecraft.item.ItemStack;

/**
 * Mode "recipes" (suite recipes): CraftingManager's recipe list in its (sorted) order, then the results of getResult for
 * generated crafting grids:
 *   recipe i:<index> s:<class> i:<width> i:<height> <ingredients id:meta or -> <result id:count:meta>
 *   craft i:<width> i:<height> <items id:count:meta or -> <result id:count:meta or ->
 */
final class RecipeProbe {
    private final Writer out;
    private final net.minecraft.world.World world;

    RecipeProbe(Writer out, net.minecraft.world.World world) {
        this.out = out;
        this.world = world;
    }

    private static String st(ItemStack s) {
        return s == null ? "-" : s.id + ":" + s.size + ":" + s.getMetadata();
    }

    private static String ing(ItemStack s) {
        return s == null ? "-" : s.id + ":" + s.getMetadata();
    }

    @SuppressWarnings("unchecked")
    private static <T> T field(Object o, String name) throws Exception {
        java.lang.reflect.Field f = Names.field(o.getClass(), name);
        f.setAccessible(true);
        return (T) f.get(o);
    }

    private static ItemStack[] shapedItems(ShapedRecipe r) throws Exception {
        java.lang.reflect.Field f = Names.field(ShapedRecipe.class, "ingredients");
        f.setAccessible(true);
        return (ItemStack[]) f.get(r);
    }

    private static int shapedDim(ShapedRecipe r, String name) throws Exception {
        java.lang.reflect.Field f = Names.field(ShapedRecipe.class, name);
        f.setAccessible(true);
        return f.getInt(r);
    }

    @SuppressWarnings("unchecked")
    private static List<ItemStack> shapelessItems(ShapelessRecipe r) throws Exception {
        java.lang.reflect.Field f = Names.field(ShapelessRecipe.class, "ingredients");
        f.setAccessible(true);
        return (List<ItemStack>) f.get(r);
    }

    private void craft(int w, int h, ItemStack[] grid) throws Exception {
        net.minecraft.inventory.menu.InventoryMenu menu = new net.minecraft.inventory.menu.InventoryMenu() {
            @Override public boolean isValid(net.minecraft.entity.living.player.PlayerEntity p) { return true; }
        };
        CraftingInventory inv = new CraftingInventory(menu, w, h);
        StringBuilder sb = new StringBuilder("craft i:" + w + " i:" + h);
        for (int i = 0; i < w * h; i++) {
            if (grid[i] != null) inv.setItem(i, grid[i]);
            sb.append(' ').append(st(grid[i]));
        }
        ItemStack r = CraftingManager.getInstance().getResult(inv, world);
        sb.append(' ').append(st(r)).append('\n');
        out.write(sb.toString());
    }

    private static ItemStack concrete(ItemStack s, Random rnd) {
        if (s == null) return null;
        int meta = s.getMetadata() == 32767 ? rnd.nextInt(4) : s.getMetadata();
        return new ItemStack(s.id, 1, meta);
    }

    /** The recipe's class as named in the deobfuscated sources (the original jar's names are obfuscated). */
    private static String kind(Recipe r) {
        if (r instanceof net.minecraft.crafting.recipe.UpscaleMapRecipe) return "UpscaleMapRecipe";
        if (r instanceof ShapedRecipe) return "ShapedRecipe";
        if (r instanceof ShapelessRecipe) return "ShapelessRecipe";
        if (r instanceof net.minecraft.crafting.recipe.DyeArmorRecipe) return "DyeArmorRecipe";
        if (r instanceof net.minecraft.crafting.recipe.CloneBookRecipe) return "CloneBookRecipe";
        if (r instanceof net.minecraft.crafting.recipe.FireworksRecipe) return "FireworksRecipe";
        return "unknown";
    }

    void run() throws Exception {
        List<Recipe> recipes = CraftingManager.getInstance().getRecipes();
        List<ItemStack> pool = new ArrayList<ItemStack>();
        for (int i = 0; i < recipes.size(); i++) {
            Recipe r = recipes.get(i);
            ItemStack res = r.getResult();
            if (r instanceof ShapedRecipe) {
                ShapedRecipe s = (ShapedRecipe) r;
                int w = shapedDim(s, "width"), h = shapedDim(s, "height");
                StringBuilder sb = new StringBuilder("recipe i:" + i + " s:" + kind(r) + " i:" + w + " i:" + h);
                for (ItemStack it : shapedItems(s)) {
                    sb.append(' ').append(ing(it));
                    if (it != null) pool.add(it);
                }
                out.write(sb.append(' ').append(st(res)).append('\n').toString());
            } else if (r instanceof ShapelessRecipe) {
                List<ItemStack> items = shapelessItems((ShapelessRecipe) r);
                StringBuilder sb = new StringBuilder("recipe i:" + i + " s:ShapelessRecipe i:" + items.size() + " i:0");
                for (ItemStack it : items) {
                    sb.append(' ').append(ing(it));
                    pool.add(it);
                }
                out.write(sb.append(' ').append(st(res)).append('\n').toString());
            } else {
                out.write("recipe i:" + i + " s:" + kind(r) + " i:0 i:0 -\n");
            }
        }
        // every item's mining speed and canMineBlock for every block, where they are not the defaults (1, false)
        for (int it = 256; it < 32000; it++) {
            net.minecraft.item.Item item = net.minecraft.item.Item.BY_ID[it];
            if (item == null) continue;
            ItemStack st = new ItemStack(item, 1, 0);
            for (int b = 1; b < 4096; b++) {
                net.minecraft.block.Block block = net.minecraft.block.Block.BY_ID[b];
                if (block == null) continue;
                float sp = item.getMiningSpeed(st, block);
                boolean can = item.canMineBlock(block);
                if (sp != 1.0F || can) {
                    out.write("tool i:" + it + " i:" + b + " f:" + Integer.toHexString(Float.floatToRawIntBits(sp)) + " z:" + (can ? 1 : 0) + "\n");
                }
            }
            if (item.getMaxDamage() > 0) out.write("durability i:" + it + " i:" + item.getMaxDamage() + "\n");
            if (item instanceof net.minecraft.item.FoodItem) {
                net.minecraft.item.FoodItem f = (net.minecraft.item.FoodItem) item;
                java.lang.reflect.Field hp = Names.field(net.minecraft.item.FoodItem.class, "hungerPoints"), sat = Names.field(net.minecraft.item.FoodItem.class, "saturation");
                java.lang.reflect.Field eff = Names.field(net.minecraft.item.FoodItem.class, "effect"), ch = Names.field(net.minecraft.item.FoodItem.class, "effectChance");
                java.lang.reflect.Field al = Names.field(net.minecraft.item.FoodItem.class, "alwaysEdible");
                for (java.lang.reflect.Field fl : new java.lang.reflect.Field[]{hp, sat, eff, ch, al}) fl.setAccessible(true);
                out.write("food i:" + it + " i:" + hp.getInt(f) + " f:" + Integer.toHexString(Float.floatToRawIntBits(sat.getFloat(f))) + " i:" + eff.getInt(f)
                        + " f:" + Integer.toHexString(Float.floatToRawIntBits(ch.getFloat(f))) + " z:" + (al.getBoolean(f) ? 1 : 0) + " i:" + (f.getClass() == net.minecraft.item.FoodItem.class ? 0 : 1) + "\n");
            }
        }
        // the crafted-item stats (recipe and smelting results, after mergeBlockStats) and the smelting xp
        StringBuilder sc = new StringBuilder("statcrafted");
        for (int b = 0; b < 32000; b++) {
            net.minecraft.stat.Stat x = net.minecraft.stat.Stats.ITEMS_CRAFTED[b];
            if (x != null) sc.append(" i:").append(b).append(" i:").append(x.id);
        }
        out.write(sc.append('\n').toString());
        for (int b = 0; b < 32000; b++) {
            float xp = net.minecraft.crafting.SmeltingManager.getInstance().getXp(b);
            if (xp != 0.0F) out.write("smeltxp i:" + b + " f:" + Integer.toHexString(Float.floatToRawIntBits(xp)) + "\n");
        }
        Random rnd = new Random(1234);
        // every shaped / shapeless recipe laid out in a 3x3 grid (and a 2x2 one when it fits), shifted, mirrored, perturbed
        for (Recipe r : recipes) {
            ItemStack[] base = new ItemStack[9];
            int w = 3, h = 3;
            if (r instanceof ShapedRecipe) {
                ShapedRecipe s = (ShapedRecipe) r;
                w = shapedDim(s, "width");
                h = shapedDim(s, "height");
                ItemStack[] ing = shapedItems(s);
                for (int y = 0; y < h; y++)
                    for (int x = 0; x < w; x++) base[x + y * 3] = concrete(ing[x + y * w], rnd);
            } else if (r instanceof ShapelessRecipe) {
                List<ItemStack> items = shapelessItems((ShapelessRecipe) r);
                for (int k = 0; k < items.size(); k++) base[(k * 4) % 9] = concrete(items.get(k), rnd);
            } else {
                continue;
            }
            craft(3, 3, base);
            // shifted by (1, 1) when there is room
            if (w <= 2 && h <= 2) {
                ItemStack[] sh = new ItemStack[9];
                for (int y = 0; y < 2; y++) for (int x = 0; x < 2; x++) sh[(x + 1) + (y + 1) * 3] = base[x + y * 3];
                craft(3, 3, sh);
                ItemStack[] small = new ItemStack[4];
                for (int y = 0; y < 2; y++) for (int x = 0; x < 2; x++) small[x + y * 2] = base[x + y * 3];
                craft(2, 2, small);
            }
            // mirrored
            ItemStack[] mi = new ItemStack[9];
            for (int y = 0; y < 3; y++) for (int x = 0; x < 3; x++) mi[(2 - x) + y * 3] = base[x + y * 3];
            craft(3, 3, mi);
            // one slot replaced, one slot cleared, one stack bigger
            ItemStack[] pe = base.clone();
            pe[rnd.nextInt(9)] = concrete(pool.get(rnd.nextInt(pool.size())), rnd);
            craft(3, 3, pe);
            ItemStack[] cl = base.clone();
            cl[rnd.nextInt(9)] = null;
            craft(3, 3, cl);
            ItemStack[] big = new ItemStack[9];
            for (int k = 0; k < 9; k++) if (base[k] != null) big[k] = new ItemStack(base[k].id, 1 + rnd.nextInt(3), base[k].getMetadata());
            craft(3, 3, big);
        }
        // tool repairs (two damaged tools of a kind), and odd pairs
        int[] tools = {256, 257, 258, 259, 261, 267, 268, 269, 270, 271, 272, 273, 274, 275, 276, 277, 278, 279, 283, 284, 285, 286, 290, 291, 292, 293, 294, 298, 299, 300, 301, 302, 306, 310, 314, 346, 359, 398};
        for (int t : tools) {
            ItemStack[] g = new ItemStack[9];
            g[rnd.nextInt(9)] = new ItemStack(t, 1, rnd.nextInt(60));
            int k = rnd.nextInt(9);
            while (g[k] != null) k = rnd.nextInt(9);
            g[k] = new ItemStack(t, 1, rnd.nextInt(60));
            craft(3, 3, g);
            ItemStack[] s2 = new ItemStack[4];
            s2[0] = new ItemStack(t, 1, 0);
            s2[3] = new ItemStack(t, 1 + rnd.nextInt(2), rnd.nextInt(5));
            craft(2, 2, s2);
        }
        // the special recipes' matchers: grids that match and grids that just miss
        int[][][] special = {
            {{298, 1, 0}, {351, 1, 1}}, {{298, 1, 0}, {351, 1, 1}, {351, 1, 4}}, {{299, 1, 0}, {351, 1, 2}}, {{301, 1, 0}, {351, 1, 3}},
            {{302, 1, 0}, {351, 1, 1}}, {{298, 1, 0}, {299, 1, 0}, {351, 1, 1}}, {{298, 1, 0}}, {{298, 1, 0}, {339, 1, 0}}, {{317, 1, 0}, {351, 1, 1}},
            {{318, 1, 0}, {351, 1, 1}}, {{351, 1, 1}, {351, 1, 2}},
            {{358, 1, 0}, {395, 1, 0}}, {{358, 1, 0}, {395, 1, 0}, {395, 1, 0}}, {{358, 1, 0}, {358, 1, 1}, {395, 1, 0}}, {{358, 1, 0}},
            {{358, 1, 0}, {339, 1, 0}}, {{395, 1, 0}, {395, 1, 0}}, {{359, 1, 0}, {395, 1, 0}}, {{358, 1, 0}, {396, 1, 0}},
            {{339, 1, 0}, {289, 1, 0}}, {{339, 1, 0}, {289, 1, 0}, {289, 1, 0}, {289, 1, 0}}, {{339, 1, 0}, {289, 1, 0}, {289, 1, 0}, {289, 1, 0}, {289, 1, 0}},
            {{339, 1, 0}, {339, 1, 0}, {289, 1, 0}}, {{339, 1, 0}}, {{289, 1, 0}}, {{340, 1, 0}, {289, 1, 0}},
            {{289, 1, 0}, {351, 1, 1}}, {{289, 1, 0}, {351, 1, 1}, {385, 1, 0}}, {{289, 1, 0}, {351, 1, 1}, {288, 1, 0}}, {{289, 1, 0}, {351, 1, 1}, {371, 1, 0}},
            {{289, 1, 0}, {351, 1, 1}, {397, 1, 0}}, {{289, 1, 0}, {351, 1, 1}, {385, 1, 0}, {288, 1, 0}}, {{289, 1, 0}, {351, 1, 1}, {348, 1, 0}},
            {{289, 1, 0}, {351, 1, 1}, {264, 1, 0}}, {{289, 1, 0}, {289, 1, 0}, {351, 1, 1}}, {{289, 1, 0}, {348, 1, 0}}, {{339, 1, 0}, {289, 1, 0}, {351, 1, 1}},
            {{339, 1, 0}, {289, 1, 0}, {348, 1, 0}}, {{339, 1, 0}, {289, 1, 0}, {385, 1, 0}}, {{402, 1, 0}, {351, 1, 1}}, {{402, 1, 0}, {351, 1, 1}, {348, 1, 0}},
            {{402, 1, 0}, {339, 1, 0}, {289, 1, 0}}, {{402, 1, 0}, {402, 1, 0}, {351, 1, 1}}, {{289, 1, 0}, {386, 1, 0}}, {{289, 1, 0}, {351, 1, 1}, {372, 1, 0}},
            {{289, 1, 0}, {351, 1, 1}, {349, 1, 0}}, {{289, 1, 0}, {351, 1, 1}, {398, 1, 0}}};
        for (int[][] g : special) {
            for (int w = 2; w <= 3; w++) {
                if (g.length > w * w) continue;
                ItemStack[] grid = new ItemStack[w * w];
                for (int k = 0; k < g.length; k++) grid[(k * (w == 3 ? 4 : 1)) % (w * w)] = new ItemStack(g[k][0], g[k][1], g[k][2]);
                if (w == 2 && g.length == 4) {
                    for (int k = 0; k < 4; k++) grid[k] = new ItemStack(g[k][0], g[k][1], g[k][2]);
                }
                craft(w, w, grid);
            }
        }
        // a shapeless recipe whose ingredient takes any metadata, with odd metadata
        for (Recipe r : recipes) {
            if (!(r instanceof ShapelessRecipe)) continue;
            List<ItemStack> items = shapelessItems((ShapelessRecipe) r);
            boolean wild = false;
            for (ItemStack it : items) wild |= it.getMetadata() == 32767;
            if (!wild) continue;
            ItemStack[] grid = new ItemStack[9];
            for (int k = 0; k < items.size(); k++) grid[k] = new ItemStack(items.get(k).id, 1, items.get(k).getMetadata() == 32767 ? 7 : items.get(k).getMetadata());
            craft(3, 3, grid);
        }
        // random grids from the ingredient pool
        for (int n = 0; n < 4000; n++) {
            boolean small = rnd.nextInt(4) == 0;
            int w = small ? 2 : 3;
            ItemStack[] g = new ItemStack[w * w];
            for (int k = 0; k < w * w; k++) if (rnd.nextInt(10) < 4) g[k] = concrete(pool.get(rnd.nextInt(pool.size())), rnd);
            craft(w, w, g);
        }
    }
}
