package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.ChatMessagePacket;

/**
 * Multiplayer basics: the player drops one coal with Q (action 4), then the whole stack with ctrl+Q (action 3), then
 * presses Q with an empty hand (nothing). Hungry (food 10), it eats a mushroom stew to the end (32 ticks: the bowl comes
 * back into the slot), then drops the bowl with Q. It chats as a non-operator: an unknown command, a command it may not
 * use (/kill), /me, /tell to the second player (joined at 40), /help, /tell with too few arguments, /tell to a player
 * that is not there, and /me with no text. The second player sees the drops and the messages.
 */
final class ScenarioMpbasics extends Scenario {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) c.p.inventory.items[0] = new ItemStack(263, 3, 0);
        // Q: one coal
        if (i == 3) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.hand(4, 0, 0, 0, 0));
        // ctrl+Q: the whole stack (two coal left)
        if (i == 5) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.hand(3, 0, 0, 0, 0));
        // Q with an empty hand
        if (i == 7) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.hand(4, 0, 0, 0, 0));
        // hungry, with a stew: eaten to the end, the bowl comes back
        if (i == 9) {
            java.lang.reflect.Field fl = Names.field(net.minecraft.entity.living.player.HungerManager.class, "foodLevel");
            fl.setAccessible(true);
            java.lang.reflect.Field hm = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
            hm.setAccessible(true);
            fl.setInt(hm.get(c.p), 10);
            c.p.inventory.items[0] = new ItemStack(282, 1, 0);
            c.lines.add("given i:9");
        }
        if (i == 10) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 282, 1, 0, 0.0F, 0.0F, 0.0F));
        // the bowl (a stack of one) dropped with Q
        if (i == 45) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.hand(4, 0, 0, 0, 0));
        chat(c, 50, "/foo");
        chat(c, 52, "/kill");
        chat(c, 54, "/me waves");
        chat(c, 56, "/tell probe2 hi there");
        chat(c, 58, "/help");
        chat(c, 60, "/tell probe2");
        chat(c, 62, "/tell nobody hi");
        chat(c, 64, "/me");
        chat(c, 66, "/help 2");
        chat(c, 68, "/help me");
        chat(c, 70, "/help nothere");
    }

    static void chat(Ctx c, int tick, String line) throws Exception {
        if (c.i == tick) PlayerProbe.queue(c.conn, c.lines, c.i, new ChatMessagePacket(line));
    }
}
