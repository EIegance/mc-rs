package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CreativeMenuSlotPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "creativeslot" (D199): the client's creative-menu packet (107, {@code handleCreativeMenuSlot}) and the console's
 * {@code gamemode} command. The player becomes creative through the console ({@code console i:tick u:<UTF-16 hex>}: the line is
 * queued and runs after the tick's worlds, as {@code DedicatedServer.tickWorlds} does). Then:
 * <ul>
 * <li>5-14: slot 36 gets an enchanted, named diamond sword (the tag travels: a sword is damageable), 37 a stack of 64
 * cobblestone, slots 1 and 3 planks (the crafting result follows), slot 5 a helmet, slot 38 is cleared by a null stack;
 * slots 0 and 45 and a stack of 65 are refused; slot 0 with a stack is not a throw; a named, enchanted sword is thrown (slot -1).</li>
 * <li>Drop cooldown (+20 per throw while under 200, minus 1 per tick): one throw at 10, a burst of 11 at 40 (ten are
 * accepted), then a throw every tick from 41 to 90.</li>
 * <li>The second player (survival, joined at 40) sends a set and a throw at 48 (ignored); at 52 the console makes it
 * creative (the word form {@code c}), its set and throw at 54 are accepted; at 70 it is survival again (ignored at 72).</li>
 * <li>Synced flag: at 100 a click with a wrong expected stack is refused (the menu is unsynced, later clicks are ignored); a set at 102
 * synchronises it (the click at 104 is accepted). At 110 another refused click, the chest at (px, py, pz+2) is opened at 112, a set at
 * 114 while it is open, the window closed at 116, and the click at 118 is accepted again.</li>
 * <li>Console lines with no effect: a mode out of range, an unknown player, no arguments (120 to 124).</li>
 * </ul>
 * The static {@code Item.random} is pinned at tick 1.
 */
final class ScenarioCreativeslot extends StageMode {
    void console(Ctx c, int tick, String line) {
        if (c.i != tick) return;
        ((net.minecraft.server.dedicated.DedicatedServer) c.server).queueCommand(line, c.server);
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < line.length(); k++) u.append(String.format("%04x", (int) line.charAt(k)));
        c.lines.add("console i:" + c.i + " " + u);
    }

    /** The client's packet (the server jar has no constructor: fields). */
    static CreativeMenuSlotPacket pk107(int slot, ItemStack s) {
        CreativeMenuSlotPacket pk = new CreativeMenuSlotPacket();
        pk.slot = slot;
        pk.item = s == null ? null : s.copy();
        return pk;
    }

    void set(Ctx c, int tick, int slot, ItemStack s) throws Exception {
        if (c.i == tick) PlayerProbe.queue(c.conn, c.lines, c.i, pk107(slot, s));
    }

    void set2(Ctx c, int tick, int slot, ItemStack s) throws Exception {
        if (c.i == tick) PlayerProbe.queue2(c.conn2, c.lines, c.i, pk107(slot, s));
    }

    ItemStack blade() {
        ItemStack s = new ItemStack(276, 1, 5);
        s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[16], 3);
        s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[34], 2);
        s.setName("Blade");
        return s;
    }

    /** A click in window 0 (button 0, mode 0) that the client expects to return {@code expect}. */
    void click(Ctx c, int tick, int menu, int slot, ItemStack expect) throws Exception {
        if (c.i == tick) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.clickPacket(menu, slot, 0, ++PlayerProbe.interaction, 0, expect));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 199);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            put(c, px, py, pz + 2, 54, 2);
        }
        console(c, 3, "gamemode 1 probe");
        // slots
        set(c, 5, 36, blade());
        set(c, 6, 37, new ItemStack(4, 64, 0));
        set(c, 7, 1, new ItemStack(5, 1, 0));
        set(c, 8, 3, new ItemStack(5, 1, 0));
        set(c, 9, 5, new ItemStack(310, 1, 0));
        set(c, 10, 38, new ItemStack(3, 5, 0));
        set(c, 10, 39, new ItemStack(1, 7, 0));
        set(c, 11, 38, null);
        // refused: slot 0 and 45 with stacks, a stack of 65, a stack of 0
        set(c, 12, 0, new ItemStack(3, 1, 0));
        set(c, 12, 45, new ItemStack(3, 1, 0));
        set(c, 13, 40, new ItemStack(3, 65, 0));
        set(c, 13, 41, new ItemStack(3, 0, 0));
        // a throw of the named sword, and one with a stack in slot 0 (not a throw)
        if (i == 10) PlayerProbe.queue(c.conn, c.lines, c.i, pk107(-1, blade()));
        // burst
        if (i == 40) {
            for (int k = 0; k < 11; k++) PlayerProbe.queue(c.conn, c.lines, c.i, pk107(-1, new ItemStack(3, 64, 0)));
        }
        if (i >= 41 && i <= 90) PlayerProbe.queue(c.conn, c.lines, c.i, pk107(-1, new ItemStack(4, 1, 0)));
        // the second player
        set2(c, 48, 36, new ItemStack(4, 3, 0));
        set2(c, 48, -1, new ItemStack(4, 3, 0));
        console(c, 52, "gamemode c probe2");
        set2(c, 54, 36, new ItemStack(4, 3, 0));
        set2(c, 54, -1, new ItemStack(4, 2, 0));
        console(c, 70, "gamemode 0 probe2");
        set2(c, 72, 37, new ItemStack(4, 3, 0));
        set2(c, 72, -1, new ItemStack(4, 2, 0));
        // synced flag, plain
        click(c, 100, 0, 43, new ItemStack(1, 1, 0));
        set(c, 102, 43, new ItemStack(4, 9, 0));
        click(c, 104, 0, 43, new ItemStack(4, 9, 0));
        click(c, 106, 0, 43, null);
        // synced flag with a window open
        click(c, 110, 0, 44, new ItemStack(1, 1, 0));
        if (i == 112) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px, py, pz + 2, 1, 276, 1, 5, 0.5F, 0.5F, 0.5F));
        set(c, 114, 42, new ItemStack(3, 3, 0));
        if (i == 116) PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.CloseInventoryMenuPacket(c.p.menu.networkId));
        click(c, 118, 0, 42, new ItemStack(3, 3, 0));
        console(c, 120, "gamemode 7 probe");
        console(c, 121, "gamemode 1 nobody");
        console(c, 122, "gamemode");
        console(c, 123, "gamemode s probe");
        console(c, 124, "gamemode adventure probe2");
    }
}
