package oracle;

import net.minecraft.item.ItemStack;

/**
 * Variant "dyesheep" (D184): dye, shears and name tags used on mobs. At 2 three sheep and a cow stand around the player
 * ({@code placeMobs}) and the hotbar gets: slot 0 two red dyes, 1 two bone meals, 2 one lapis lazuli, 3 shears, 4 three name
 * tags named "Wooly", 5 an unnamed name tag, 6 three green dyes. The player then right-clicks: sheep 0 with red twice
 * (the colour changes once, the second click uses nothing up), the cow with red (nothing), sheep 1 with bone meal (it
 * is white: used on, nothing consumed) and with green, sheep 2 with its only lapis (the stack is emptied), sheep 1 with the
 * shears and then with green again (sheared: nothing changes); then the name tags on sheep 0, the cow and sheep 2, the
 * unnamed one on sheep 1 (nothing). The static {@code Item.random} is pinned (seed 184). 60 ticks, the second player
 * joins at 40 and sees the named mobs.
 */
final class ScenarioDyesheep extends Scenario {
    int[] ids;

    void give(Ctx c, int slot, int id, int count, int meta) {
        c.p.inventory.items[slot] = new ItemStack(id, count, meta);
        c.lines.add("give i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + meta);
    }

    void giveNamed(Ctx c, int slot, int id, int count, String name) {
        ItemStack s = new ItemStack(id, count, 0);
        s.setName(name);
        c.p.inventory.items[slot] = s;
        StringBuilder hex = new StringBuilder();
        for (byte b : name.getBytes(java.nio.charset.StandardCharsets.UTF_8)) hex.append(String.format("%02x", b & 255));
        c.lines.add("givenamed i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " x:" + hex);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 184);
        if (c.i == 2) {
            ids = placeMobs(c, 91, 91, 91, 92);
            give(c, 0, 351, 2, 1);
            give(c, 1, 351, 2, 15);
            give(c, 2, 351, 1, 4);
            give(c, 3, 359, 1, 0);
            giveNamed(c, 4, 421, 3, "Wooly");
            give(c, 5, 421, 1, 0);
            give(c, 6, 351, 3, 2);
        }
        if (ids == null || ids.length < 4) return;
        switch (c.i) {
            case 3: selectSlot(c, 0); break;
            case 4: case 5: interact(c, ids[0], 0); break;
            case 6: interact(c, ids[3], 0); break;
            case 8: selectSlot(c, 1); break;
            case 9: interact(c, ids[1], 0); break;
            case 10: selectSlot(c, 6); break;
            case 11: interact(c, ids[1], 0); break;
            case 13: selectSlot(c, 2); break;
            case 14: interact(c, ids[2], 0); break;
            case 16: selectSlot(c, 3); break;
            case 17: interact(c, ids[1], 0); break;
            case 19: selectSlot(c, 6); break;
            case 20: interact(c, ids[1], 0); break;
            case 22: selectSlot(c, 4); break;
            case 23: interact(c, ids[0], 0); break;
            case 24: interact(c, ids[3], 0); break;
            case 25: interact(c, ids[2], 0); break;
            case 28: selectSlot(c, 5); break;
            case 29: interact(c, ids[1], 0); break;
            default: break;
        }
    }
}
