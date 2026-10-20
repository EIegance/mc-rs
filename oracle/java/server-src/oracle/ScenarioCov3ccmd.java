package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "cov3ccmd" (COV3c): the command arms no probe had reached. The first player is an operator through the console (3), the second (joined
 * at 40) is made one at 52.
 * <ul>
 * <li>5 to 26, {@code /enchant}: the enchantment ids whose names were never asked for (3, 4, 5, 6 on a diamond helmet; 48 to 51 on a bow; 35 on
 * a pickaxe) and the refusals that name two enchantments ({@code cantCombine}: Blast then Projectile Protection, Fire Protection, the same
 * id twice, Silk Touch over Fortune).</li>
 * <li>30 to 34, {@code /clear} with a stack on the cursor (picked up with a menu click on hotbar slot 0): another item, another damage value,
 * the item itself.</li>
 * <li>40 to 45, {@code /playsound} from afar: the {@code playerTooFar} refusal (minimum volume 0), the sound moved to two blocks from the
 * player (minimum volume above 0, with and without an explicit volume), a volume that widens the range (10: 160 blocks).</li>
 * <li>50 to 64, the tab completion of {@code /whitelist add}, {@code /whitelist remove}, {@code /deop} and {@code /op} (the saved players'
 * names after {@code save-all}, the white list, the operators).</li>
 * <li>66 to 68, {@code /ban-ip <name>} for a player whose connection has no address.</li>
 * </ul>
 */
final class ScenarioCov3ccmd extends CmdBase {
    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        console(c, 3, "op probe");
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
        }
        // ---- enchant
        stack(c, 5, 0, 310, 1, 0);
        chat(c, 6, "/enchant probe 5");
        chat(c, 7, "/enchant probe 6");
        chat(c, 8, "/enchant probe 3 2");
        chat(c, 9, "/enchant probe 4");
        chat(c, 10, "/enchant probe 1");
        chat(c, 11, "/enchant probe 0");
        stack(c, 12, 0, 261, 1, 0);
        chat(c, 13, "/enchant probe 48 3");
        chat(c, 14, "/enchant probe 49");
        chat(c, 15, "/enchant probe 50");
        chat(c, 16, "/enchant probe 51");
        chat(c, 17, "/enchant probe 48");
        stack(c, 20, 0, 278, 1, 0);
        chat(c, 21, "/enchant probe 35 2");
        chat(c, 22, "/enchant probe 33");
        chat(c, 23, "/enchant probe 32 1");
        stack(c, 25, 0, 276, 1, 0);
        chat(c, 26, "/enchant probe 17 1");
        chat(c, 27, "/enchant probe 18");
        // ---- clear with a stack on the cursor
        stack(c, 29, 0, 280, 5, 0);
        if (i == 30) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.clickPacket(0, 36, 0, ++PlayerProbe.interaction, 0, c.p.inventory.items[0]));
        chat(c, 32, "/clear probe 281");
        chat(c, 33, "/clear probe 280 3");
        chat(c, 34, "/clear probe 280");
        chat(c, 35, "/clear probe 280");
        // ---- playsound from afar
        chat(c, 40, "/playsound random.click probe " + (px + 100) + " " + py + " " + pz);
        chat(c, 41, "/playsound random.click probe " + (px + 100) + " " + py + " " + pz + " 1 1 0.5");
        chat(c, 42, "/playsound random.click probe " + (px + 100) + " " + py + " " + pz + " 10");
        chat(c, 43, "/playsound random.click probe " + px + " " + (py + 90) + " " + (pz - 70) + " 0.1 2 0.25");
        chat(c, 44, "/playsound random.click probe");
        chat(c, 45, "/playsound random.click probe " + px + " " + py + " " + pz + " 1 1 1.5");
        // ---- tab completion
        console(c, 50, "save-all");
        console(c, 51, "whitelist add Bob");
        console(c, 51, "whitelist add Alice");
        console(c, 52, "op probe2");
        suggest(c, 53, "/whitelist add ");
        suggest(c, 54, "/whitelist add pro");
        suggest(c, 55, "/whitelist add x");
        suggest(c, 56, "/whitelist remove ");
        suggest(c, 57, "/whitelist remove a");
        suggest(c, 58, "/whitelist add");
        suggest(c, 59, "/deop ");
        suggest(c, 60, "/deop PRO");
        suggest(c, 61, "/op ");
        suggest(c, 62, "/whitelist remove Bob x");
        suggest(c, 63, "/whitelist reload ");
        suggest2(c, 64, "/whitelist add ");
        // ---- ban-ip with a player's name
        chat(c, 66, "/ban-ip probe2");
        console(c, 67, "ban-ip probe2");
        console(c, 68, "banlist ips");
    }
}
