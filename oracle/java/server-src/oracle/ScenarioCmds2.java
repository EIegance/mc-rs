package oracle;

import net.minecraft.item.Item;
import net.minecraft.item.ItemStack;

/**
 * Variant "cmds2" (D208): the commands that act on a player - give (the stack is thrown with {@code Item.random} pinned), xp,
 * effect, enchant, clear, spawnpoint, tp and playsound - for the first player (an operator through the console) and the
 * second (joined at 40, made an operator at 44). Also records every item's English display name for the {@code give}
 * message ({@code iname i:id i:meta u:<UTF-16 hex>}, metadata 0 to 15 for the items with subtypes).
 */
final class ScenarioCmds2 extends CmdBase {
    static String hexu(String s) {
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < s.length(); k++) u.append(String.format("%04x", (int) s.charAt(k)));
        return u.toString();
    }

    void names(Ctx c) {
        for (int id = 0; id < Item.BY_ID.length; id++) {
            Item it = Item.BY_ID[id];
            if (it == null) continue;
            int top = it.hasCustomData() ? 16 : 1;
            for (int meta = 0; meta < top; meta++) {
                try {
                    c.lines.add("iname i:" + id + " i:" + meta + " " + hexu(it.getDisplayName(new ItemStack(id, 1, meta))));
                } catch (Throwable t) {
                    c.lines.add("inamex i:" + id + " i:" + meta + " " + hexu(t.getClass().getName()));
                }
            }
        }
        // a few metadata beyond the subtype range
        int[][] extra = {{35, 16}, {35, 100}, {373, 8193}, {373, 16385}, {373, 8261}, {373, 0}, {373, 1}, {383, 90}, {383, 52}, {383, 120}, {397, 0}, {397, 3}, {397, 4}, {351, 15}, {351, 16}, {98, 3}, {98, 4}, {43, 8}, {44, 15}};
        for (int[] e : extra) {
            Item it = Item.BY_ID[e[0]];
            if (it == null) continue;
            try {
                c.lines.add("iname i:" + e[0] + " i:" + e[1] + " " + hexu(it.getDisplayName(new ItemStack(e[0], 1, e[1]))));
            } catch (Throwable t) {
                c.lines.add("inamex i:" + e[0] + " i:" + e[1] + " " + hexu(t.getClass().getName()));
            }
        }
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 1) names(c);
        if (i == 2) {
            c.p.inventory.items[0] = new ItemStack(276, 1, 0);
            c.lines.add("give i:2 i:0 i:276 i:1 i:0 i:0");
            c.p.inventory.items[1] = new ItemStack(4, 20, 0);
            c.lines.add("give i:2 i:1 i:4 i:20 i:0 i:0");
            c.p.inventory.items[2] = new ItemStack(5, 7, 1);
            c.lines.add("give i:2 i:2 i:5 i:7 i:1 i:0");
            c.p.inventory.items[3] = new ItemStack(310, 1, 0);
            c.lines.add("give i:2 i:3 i:310 i:1 i:0 i:0");
        }
        console(c, 3, "op probe");
        // ---- give
        chat(c, 4, "/give probe 264");
        chat(c, 5, "/give probe 264 5");
        chat(c, 6, "/give probe 276 1 5");
        chat(c, 7, "/give probe 35 3 14");
        chat(c, 8, "/give probe 9999");
        chat(c, 9, "/give probe 0");
        chat(c, 10, "/give probe 264 99");
        chat(c, 11, "/give probe 264 abc");
        chat(c, 12, "/give nobody 1");
        chat(c, 13, "/give probe");
        chat(c, 14, "/give probe 32000");
        chat(c, 15, "/give probe 383 1 90");
        chat(c, 16, "/give probe 373");
        // ---- xp
        chat(c, 17, "/xp 10");
        chat(c, 18, "/xp 5L");
        chat(c, 19, "/xp -2L");
        chat(c, 20, "/xp -5");
        chat(c, 21, "/xp 100000 probe");
        chat(c, 22, "/xp");
        chat(c, 23, "/xp abc");
        chat(c, 24, "/xp 3 nobody");
        chat(c, 25, "/xp -100L");
        chat(c, 26, "/xp 2147483647");
        // ---- effect
        chat(c, 27, "/effect probe 1 30 1");
        chat(c, 28, "/effect probe 1 0");
        chat(c, 29, "/effect probe 1 0");
        chat(c, 30, "/effect probe 6");
        chat(c, 31, "/effect probe 10 5 2");
        chat(c, 32, "/effect probe 99");
        chat(c, 33, "/effect probe 1 1000001");
        chat(c, 34, "/effect probe 1 5 256");
        chat(c, 35, "/effect probe clear");
        chat(c, 36, "/effect probe clear");
        chat(c, 37, "/effect probe 11 3");
        chat(c, 38, "/effect probe");
        chat(c, 39, "/effect probe 12 100 0");
        // ---- the second player joins at 40; an operator at 44
        chat2(c, 42, "/give probe2 1");
        console(c, 44, "op probe2");
        chat2(c, 46, "/give probe2 264 3");
        chat2(c, 47, "/xp 7 probe2");
        chat2(c, 48, "/effect probe 1 20");
        chat2(c, 49, "/effect probe2 3 20 1");
        // ---- enchant (the sword is in the selected slot 0)
        chat(c, 50, "/enchant probe 16 3");
        chat(c, 51, "/enchant probe 16 9");
        chat(c, 52, "/enchant probe 17");
        chat(c, 53, "/enchant probe 34");
        chat(c, 54, "/enchant probe 0");
        chat(c, 55, "/enchant probe 8");
        chat(c, 56, "/enchant probe 300");
        chat(c, 57, "/enchant probe 16 3");
        chat(c, 58, "/enchant probe 19 2");
        chat(c, 59, "/enchant nobody 1");
        chat(c, 60, "/enchant probe");
        chat(c, 61, "/enchant probe 33");
        chat(c, 62, "/enchant probe 21 2");
        if (i == 63) selectSlot(c, 5);
        chat(c, 64, "/enchant probe 16");
        if (i == 65) selectSlot(c, 3);
        chat(c, 66, "/enchant probe 0 4");
        chat(c, 67, "/enchant probe 7 2");
        chat(c, 68, "/enchant probe 2 1");
        if (i == 69) selectSlot(c, 0);
        // ---- clear
        chat(c, 70, "/clear probe 4");
        chat(c, 71, "/clear probe 5 1");
        chat(c, 72, "/clear probe 5 1");
        chat(c, 73, "/clear probe 99999");
        chat(c, 74, "/clear probe 276 -1");
        chat(c, 75, "/clear probe 276 0");
        chat(c, 76, "/clear nobody");
        chat(c, 77, "/clear");
        chat(c, 78, "/clear probe2");
        // ---- spawnpoint
        chat(c, 80, "/spawnpoint");
        chat(c, 81, "/spawnpoint probe 10 64 -20");
        chat(c, 82, "/spawnpoint probe 1 2");
        chat(c, 83, "/spawnpoint probe 1 300 1");
        chat(c, 84, "/spawnpoint probe2");
        chat(c, 85, "/spawnpoint nobody");
        // ---- tp
        chat(c, 86, "/tp probe2 probe");
        chat(c, 87, "/tp probe probe2");
        chat(c, 88, "/tp ~3 ~ ~-3");
        chat(c, 89, "/tp probe ~ ~10 ~");
        chat(c, 90, "/tp probe2 270 80 200");
        chat(c, 91, "/tp probe2 270.5 80.25 200.5");
        chat(c, 92, "/tp probe2 nobody");
        chat(c, 93, "/tp");
        chat(c, 94, "/tp a b c d e");
        chat(c, 95, "/tp 1 2");
        chat(c, 96, "/tp probe ~ ~ ~x");
        chat(c, 97, "/tp probe2 probe");
        // ---- playsound
        chat(c, 98, "/playsound random.pop probe");
        chat(c, 99, "/playsound random.pop probe ~ ~ ~ 2 0.5");
    }
}
