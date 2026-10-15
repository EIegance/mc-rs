package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtInt;
import net.minecraft.nbt.NbtList;
import net.minecraft.nbt.NbtString;
import net.minecraft.network.packet.CustomPayloadPacket;

/**
 * Variant "book" (D22x): a book and quill used (a right-click in the air: nothing happens on the server), edited with
 * {@code MC|BEdit} (its pages put in the held stack's tag) and signed with {@code MC|BSign} (author, title, pages; the
 * stack becomes a written book), plus every payload vanilla rejects (a page of 257 characters, no pages, a list of
 * ints, a stick, no tag, a title of 17 characters, no author or title, a written book held, an empty hand).
 */
final class ScenarioBook extends Scenario {
    static ItemStack book(int id, String[] pages, String title, String author, boolean intPages) {
        ItemStack s = new ItemStack(id, 1, 0);
        NbtCompound tag = new NbtCompound();
        if (pages != null) {
            NbtList l = new NbtList("pages");
            for (String p : pages) l.addElement(intPages ? new NbtInt("", p.length()) : new NbtString("", p));
            tag.put("pages", l);
        } else {
            tag.putString("other", "x");
        }
        if (title != null) tag.putString("title", title);
        if (author != null) tag.putString("author", author);
        s.nbt = tag;
        return s;
    }

    static void send(Ctx c, String channel, ItemStack s) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.network.packet.Packet.writeItem(s, new java.io.DataOutputStream(bo));
        PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket(channel, bo.toByteArray()));
    }

    static String rep(char ch, int n) {
        StringBuilder b = new StringBuilder();
        for (int k = 0; k < n; k++) b.append(ch);
        return b.toString();
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        String[] two = {"Hello", "Wörld"};
        switch (c.i) {
            case 5: PotionUtil.give(c, 0, 386, 1, 0); break;
            case 8: PotionUtil.use(c, 386, 1, 0); break;
            case 10: send(c, "MC|BEdit", book(386, two, null, null, false)); break;
            case 12: send(c, "MC|BEdit", book(386, new String[]{"Third"}, null, null, false)); break;
            case 14: send(c, "MC|BEdit", book(386, new String[]{rep('a', 257)}, null, null, false)); break;
            case 15: send(c, "MC|BEdit", book(386, null, null, null, false)); break;
            case 16: send(c, "MC|BEdit", book(386, two, null, null, true)); break;
            case 17: send(c, "MC|BEdit", book(280, two, null, null, false)); break;
            case 18: send(c, "MC|BEdit", new ItemStack(386, 1, 0)); break;
            case 19: send(c, "MC|BEdit", book(386, new String[]{rep('b', 256), "", "last"}, null, null, false)); break;
            case 20: send(c, "MC|BEdit", book(386, new String[0], null, null, false)); break;
            case 21: send(c, "MC|BSign", book(387, new String[]{"signed page", "two"}, "My Book", "Someone Else", false)); break;
            case 23: send(c, "MC|BSign", book(387, new String[]{"again"}, "Again", "x", false)); break;
            case 24: send(c, "MC|BEdit", book(386, new String[]{"edit a written book"}, null, null, false)); break;
            case 26: PotionUtil.give(c, 0, 386, 1, 0); break;
            case 27: send(c, "MC|BSign", book(387, new String[]{"p"}, rep('t', 17), "a", false)); break;
            case 28: send(c, "MC|BSign", book(387, new String[]{"p"}, "No Author", null, false)); break;
            case 29: send(c, "MC|BSign", book(387, new String[]{"p"}, null, "a", false)); break;
            case 30: send(c, "MC|BSign", book(386, new String[]{"p"}, "Wrong Id", "a", false)); break;
            case 31: send(c, "MC|BSign", book(387, new String[]{rep('c', 257)}, "T", "a", false)); break;
            case 32: send(c, "MC|BSign", book(387, new String[]{"sixteen chars ok"}, rep('t', 16), "a", false)); break;
            case 34: PotionUtil.clear(c, 0); break;
            case 35: send(c, "MC|BEdit", book(386, two, null, null, false)); break;
            case 36: send(c, "MC|BSign", book(387, two, "T", "a", false)); break;
            case 38: PotionUtil.give(c, 0, 386, 1, 0); break;
            case 39: send(c, "MC|BSign", book(387, new String[]{"x"}, "Plain", "a", false)); break;
            case 41: PotionUtil.use(c, 387, 1, 0); break;
            default: break;
        }
    }
}
