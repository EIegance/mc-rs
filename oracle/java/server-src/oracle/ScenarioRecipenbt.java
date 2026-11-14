package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.util.Random;

import net.minecraft.crafting.CraftingManager;
import net.minecraft.inventory.CraftingInventory;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;

/**
 * Variant "recipenbt" (parity: the special crafting recipes' results, with their tags, for a systematic table of grids; the plain
 * recipe table is the "recipes" suite). At tick 2 {@code CraftingManager.getResult(inventory, world)} is called for:
 * <ul>
 * <li>dyed leather armour: every piece, undyed / red / grey / white / colour 0, with every one dye, every pair and random triples to
 * eight dyes; iron armour, two pieces, a stick (no result);</li>
 * <li>firework stars: gunpowder with every dye alone, and with each modifier (glowstone, diamond, fire charge, feather, gold nugget,
 * skull), random mixes, two shapes (none), no dye (none), two gunpowder (none); faded stars (tagged stars, stars with a fade,
 * without an Explosion tag, with another tag; one to eight dyes; extra modifiers); rockets (paper, one to four gunpowder, zero to
 * eight stars of every kind; too many of anything);</li>
 * <li>map copies (a map with one to eight empty maps, named, two filled maps, other items) and map zoom (the ring of eight paper
 * around a map of damage 0..5, named, seven paper, a paper missing).</li>
 * </ul>
 * Each is {@code rcraft i:w i:h <stack x:hex or -> ... <result x:hex or ->}: the stacks as {@code ItemStack.writeNbt} saves them,
 * the inputs from before the call (map zoom changes the damage of a map without data). The suite needs no packets; the grids are
 * placed in random cells (the colours come out in cell order).
 */
final class ScenarioRecipenbt extends Scenario {
    boolean secondPlayer() {
        return false;
    }

    boolean estates() {
        return false;
    }

    Random g = new Random(20261114L);
    Ctx c;
    int count;

    static String hex(ItemStack s) throws Exception {
        if (s == null) return "-";
        NbtCompound n = new NbtCompound();
        s.copy().writeNbt(n);
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        NbtIo.write(n, new DataOutputStream(bo));
        return ServerProbe.hex(bo.toByteArray());
    }

    /** The items in random cells of a w x h grid, then the call. */
    void craft(int w, int h, ScenarioCraftspecial.S... items) throws Exception {
        if (items.length > w * h) return;
        int[] cells = new int[w * h];
        for (int i = 0; i < cells.length; i++) cells[i] = i;
        for (int i = cells.length - 1; i > 0; i--) {
            int j = g.nextInt(i + 1);
            int t = cells[i];
            cells[i] = cells[j];
            cells[j] = t;
        }
        ItemStack[] grid = new ItemStack[w * h];
        for (int i = 0; i < items.length; i++) grid[cells[i]] = items[i].make();
        craftAt(w, h, grid);
    }

    void craftAt(int w, int h, ItemStack[] grid) throws Exception {
        net.minecraft.inventory.menu.InventoryMenu menu = new net.minecraft.inventory.menu.InventoryMenu() {
            @Override public boolean isValid(net.minecraft.entity.living.player.PlayerEntity p) { return true; }
        };
        CraftingInventory inv = new CraftingInventory(menu, w, h);
        StringBuilder sb = new StringBuilder("rcraft i:" + w + " i:" + h);
        for (int i = 0; i < w * h; i++) {
            if (grid[i] != null) inv.setItem(i, grid[i]);
            sb.append(' ').append(hex(grid[i]));
        }
        ItemStack r = CraftingManager.getInstance().getResult(inv, c.world);
        sb.append(' ').append(hex(r)).append('\n');
        c.lines.add(sb.substring(0, sb.length() - 1));
        count++;
    }

    static ScenarioCraftspecial.S dye(int d) {
        return ScenarioCraftspecial.dye(d);
    }

    static ScenarioCraftspecial.S s(int id) {
        return ScenarioCraftspecial.s(id, 1, 0);
    }

    ScenarioCraftspecial.S rdye() {
        return dye(g.nextInt(16));
    }

    /** One of the modifier items (glowstone, diamond, fire charge, feather, gold nugget, skull). */
    ScenarioCraftspecial.S modifier(int k) {
        int[] ids = {348, 264, 385, 288, 371, 397};
        return ScenarioCraftspecial.s(ids[k], 1, k == 5 ? g.nextInt(5) : 0);
    }

    ScenarioCraftspecial.S someStar() {
        switch (g.nextInt(7)) {
            case 0: return ScenarioCraftspecial.star(0, 0, 0, ScenarioCraftspecial.NONE, 0xFF0000);
            case 1: return ScenarioCraftspecial.star(1, 1, 0, ScenarioCraftspecial.NONE, 0x00FF00, 0x0000FF);
            case 2: return ScenarioCraftspecial.star(4, 0, 1, new int[]{0x123456}, 0xF0F0F0);
            case 3: return ScenarioCraftspecial.star(3, 1, 1, new int[]{1, 2, 3}, 5, 6, 7, 8);
            case 4: return ScenarioCraftspecial.star(2, 0, 0, ScenarioCraftspecial.NONE, g.nextInt(0xFFFFFF));
            case 5: return ScenarioCraftspecial.s(402, 1, 0);
            default: return ScenarioCraftspecial.tagged();
        }
    }

    void before(Ctx ctx) throws Exception {
        standStill(ctx);
        if (ctx.i != 2) return;
        c = ctx;
        // ---- leather armour
        int[] colors = {-1, 0xFF0000, 0x808080, 0xFFFFFF, 0};
        for (int piece = 298; piece <= 301; piece++) {
            for (int col : colors) {
                ScenarioCraftspecial.S a = col < 0 ? s(piece) : ScenarioCraftspecial.colored(piece, col);
                for (int d = 0; d < 16; d++) {
                    craft(3, 3, a, dye(d));
                    craft(2, 2, a, dye(d));
                }
            }
        }
        for (int col : colors) {
            ScenarioCraftspecial.S a = col < 0 ? s(298) : ScenarioCraftspecial.colored(298, col);
            for (int d1 = 0; d1 < 16; d1++) for (int d2 = 0; d2 < 16; d2++) craft(3, 3, a, dye(d1), dye(d2));
        }
        for (int n = 0; n < 500; n++) {
            int col = colors[g.nextInt(colors.length)];
            int piece = 298 + g.nextInt(4);
            ScenarioCraftspecial.S a = col < 0 ? s(piece) : ScenarioCraftspecial.colored(piece, col);
            int dyes = 3 + g.nextInt(6);
            ScenarioCraftspecial.S[] it = new ScenarioCraftspecial.S[dyes + 1];
            it[0] = a;
            for (int k = 1; k <= dyes; k++) it[k] = rdye();
            craft(3, 3, it);
        }
        craft(3, 3, s(306), dye(1));
        craft(3, 3, s(298), s(299), dye(1));
        craft(3, 3, s(298), s(280), dye(1));
        craft(3, 3, s(298), s(298), dye(1));
        craft(3, 3, s(298));
        craft(3, 3, dye(1), dye(2));
        // ---- stars
        for (int d = 0; d < 16; d++) {
            craft(3, 3, s(289), dye(d));
            craft(2, 2, s(289), dye(d));
            for (int m = 0; m < 6; m++) craft(3, 3, s(289), dye(d), modifier(m));
        }
        for (int n = 0; n < 700; n++) {
            int dyes = g.nextInt(10);
            int mods = g.nextInt(4);
            ScenarioCraftspecial.S[] it = new ScenarioCraftspecial.S[1 + dyes + mods];
            it[0] = s(289);
            for (int k = 0; k < dyes; k++) it[1 + k] = rdye();
            for (int k = 0; k < mods; k++) it[1 + dyes + k] = modifier(g.nextInt(6));
            craft(3, 3, it);
        }
        craft(3, 3, s(289), s(289), dye(1));
        craft(3, 3, s(289), s(289), s(289), dye(1));
        craft(3, 3, s(289), modifier(0));
        craft(3, 3, s(289), dye(1), s(339));
        craft(3, 3, s(289), dye(1), someStar());
        // ---- faded stars
        for (int n = 0; n < 500; n++) {
            int dyes = 1 + g.nextInt(8);
            int mods = g.nextInt(3) == 0 ? g.nextInt(3) : 0;
            ScenarioCraftspecial.S[] it = new ScenarioCraftspecial.S[1 + dyes + mods];
            it[0] = someStar();
            for (int k = 0; k < dyes; k++) it[1 + k] = rdye();
            for (int k = 0; k < mods; k++) it[1 + dyes + k] = modifier(g.nextInt(6));
            craft(3, 3, it);
        }
        craft(3, 3, someStar(), someStar(), dye(1), dye(2));
        craft(3, 3, someStar());
        craft(3, 3, someStar(), s(339));
        // ---- rockets
        for (int n = 0; n < 600; n++) {
            int powder = 1 + g.nextInt(4);
            int stars = g.nextInt(9);
            ScenarioCraftspecial.S[] it = new ScenarioCraftspecial.S[1 + powder + stars];
            it[0] = s(339);
            for (int k = 0; k < powder; k++) it[1 + k] = s(289);
            for (int k = 0; k < stars; k++) it[1 + powder + k] = someStar();
            craft(3, 3, it);
        }
        craft(3, 3, s(339), s(339), s(289));
        craft(3, 3, s(339));
        craft(2, 2, s(339), s(289));
        craft(2, 2, s(339), s(289), someStar());
        craft(3, 3, s(339), s(289), dye(1));
        // ---- map copies
        for (int meta = 0; meta < 5; meta++) {
            for (int empty = 0; empty <= 8; empty++) {
                ScenarioCraftspecial.S[] it = new ScenarioCraftspecial.S[1 + empty];
                it[0] = meta == 3 ? ScenarioCraftspecial.named(358, meta, "Atlas") : ScenarioCraftspecial.map(meta);
                for (int k = 0; k < empty; k++) it[1 + k] = ScenarioCraftspecial.empty();
                craft(3, 3, it);
                if (empty <= 3) craft(2, 2, it);
            }
        }
        craft(3, 3, ScenarioCraftspecial.map(1), ScenarioCraftspecial.map(2), ScenarioCraftspecial.empty());
        craft(3, 3, ScenarioCraftspecial.map(1), ScenarioCraftspecial.empty(), s(339));
        craft(3, 3, ScenarioCraftspecial.empty(), ScenarioCraftspecial.empty());
        craft(3, 3, ScenarioCraftspecial.map(0), ScenarioCraftspecial.s(395, 2, 0));
        // ---- map zoom (the ring of eight paper around a map)
        for (int meta = 0; meta < 6; meta++) {
            for (int variant = 0; variant < 5; variant++) {
                ItemStack[] grid = new ItemStack[9];
                for (int k = 0; k < 9; k++) grid[k] = k == 4 ? (variant == 1 ? ScenarioCraftspecial.named(358, meta, "Zoom").make() : ScenarioCraftspecial.map(meta).make()) : new ItemStack(339, 1, 0);
                if (variant == 2) grid[g.nextInt(4) * 2 + 1] = null;
                if (variant == 3) grid[4] = ScenarioCraftspecial.s(395, 1, 0).make();
                if (variant == 4) grid[0] = new ItemStack(340, 1, 0);
                craftAt(3, 3, grid);
            }
        }
        c.lines.add("rcount i:" + count);
    }
}
