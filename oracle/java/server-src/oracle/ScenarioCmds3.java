package oracle;

/**
 * Variant "cmds3" (D208): the target selectors (@p, @a, @r with their arguments, the count, the negative count, a selector
 * in say / me / tell / give / xp / gamemode / tp / clear / effect / testfor / playsound), tab completion (packet 203), gamerule,
 * defaultgamemode, the white list, the ban lists, save-off / save-on, setidletimeout and kick. The second player (joined at
 * 40 creative, because of /defaultgamemode) is moved 8 blocks east of the first with /tp at 46, so the selectors have
 * distances to tell apart.
 */
final class ScenarioCmds3 extends CmdBase {
    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        console(c, 3, "op probe");
        // ---- gamerule, defaultgamemode, testfor
        chat(c, 4, "/gamerule");
        chat(c, 5, "/gamerule keepInventory");
        chat(c, 6, "/gamerule keepInventory true");
        chat(c, 7, "/gamerule keepInventory");
        chat(c, 8, "/gamerule foo");
        chat(c, 9, "/gamerule foo bar");
        chat(c, 10, "/gamerule a b c");
        chat(c, 11, "/defaultgamemode creative");
        chat(c, 12, "/defaultgamemode");
        chat(c, 13, "/defaultgamemode x");
        chat(c, 14, "/testfor probe");
        chat(c, 15, "/testfor");
        chat(c, 16, "/testfor @a");
        // ---- selectors with one player
        chat(c, 17, "/say @p");
        chat(c, 18, "/say @a");
        chat(c, 19, "/say @r");
        chat(c, 20, "/say @e");
        chat(c, 21, "/say @a[r=5]");
        chat(c, 22, "/say @p[name=probe]");
        chat(c, 23, "/say @a[name=nobody]");
        chat(c, 24, "/say @a[m=1]");
        chat(c, 25, "/say @a[m=0]");
        chat(c, 26, "/say hi @p and @a");
        chat(c, 27, "/me @p");
        chat(c, 28, "/tell @p hi");
        chat(c, 29, "/give @p 4 2");
        chat(c, 30, "/give @a 4 1");
        chat(c, 31, "/xp 1 @a");
        chat(c, 32, "/gamemode 1 @a[m=0]");
        chat(c, 33, "/gamemode 0 @p");
        chat(c, 34, "/clear @a 4");
        chat(c, 35, "/effect @p 1 3");
        chat(c, 36, "/playsound random.pop @a");
        chat(c, 37, "/say @a[x=1,y=2,z=3]");
        chat(c, 38, "/say @a[1,2,3,100]");
        chat(c, 39, "/say @a[c=5]");
        // ---- the second player (creative: the default game mode)
        console(c, 42, "op probe2");
        chat(c, 44, "/tp probe2 probe");
        chat(c, 46, "/tp probe2 ~8 ~ ~");
        chat(c, 48, "/say @a");
        chat(c, 49, "/say @p");
        chat(c, 50, "/say @r");
        chat(c, 51, "/say @r");
        chat(c, 52, "/say @r[c=2]");
        chat(c, 53, "/say @a[r=5]");
        chat(c, 54, "/say @a[r=20]");
        chat(c, 55, "/say @a[rm=5]");
        chat(c, 56, "/say @a[c=1]");
        chat(c, 57, "/say @a[c=-1]");
        chat(c, 58, "/say @p[c=2]");
        chat(c, 59, "/say @p[c=-2]");
        chat(c, 60, "/say @a[m=1]");
        chat(c, 61, "/say @a[m=0]");
        chat(c, 62, "/say @a[name=probe2]");
        chat(c, 63, "/say @a[name=!probe2]");
        chat(c, 64, "/say @a[l=3]");
        chat(c, 65, "/xp 10L probe2");
        chat(c, 66, "/say @a[lm=5]");
        chat(c, 67, "/say @a[lm=5,l=20]");
        chat(c, 68, "/say @a[team=red]");
        chat(c, 69, "/say @a[score_kills=1]");
        chat(c, 70, "/tell @a hi");
        chat(c, 71, "/give @a 4 1");
        chat(c, 72, "/tell @p[name=probe2] psst");
        chat(c, 73, "/gamemode 0 @a");
        chat(c, 74, "/tp @a[name=probe2] ~ ~1 ~");
        chat(c, 75, "/clear @a");
        chat(c, 76, "/effect @a[r=20] 3 5");
        chat(c, 77, "/playsound random.pop @a");
        chat(c, 78, "/testfor @a[m=1]");
        chat(c, 79, "/say @a[x=0,r=3]");
        chat(c, 80, "/say @f");
        chat(c, 81, "/say @a[");
        chat(c, 82, "/gamemode 1 @r");
        chat(c, 83, "/me @a[name=probe]");
        // ---- tab completion
        suggest(c, 84, "/");
        suggest(c, 85, "/g");
        suggest(c, 86, "/gamemode ");
        suggest(c, 87, "/gamemode c");
        suggest(c, 88, "/gamemode creative ");
        suggest(c, 89, "/gamemode creative pr");
        suggest(c, 90, "/time ");
        suggest(c, 91, "/time set ");
        suggest(c, 92, "/time set d");
        suggest(c, 93, "/tp ");
        suggest(c, 94, "/tp probe ");
        suggest(c, 95, "/give pro");
        suggest(c, 96, "/give probe2 ");
        suggest(c, 97, "/weather ");
        suggest(c, 98, "/difficulty h");
        suggest(c, 99, "/gamerule ");
        suggest(c, 100, "/gamerule keep");
        suggest(c, 101, "/gamerule keepInventory ");
        suggest(c, 102, "/deop ");
        suggest(c, 103, "/op ");
        suggest(c, 104, "/me pr");
        suggest(c, 105, "/tell ");
        suggest(c, 106, "/say a b pro");
        suggest(c, 107, "/foo ");
        suggest(c, 108, "pro");
        suggest(c, 109, "hello pro");
        suggest(c, 110, "x ");
        suggest(c, 111, "");
        suggest(c, 112, "/WEA");
        suggest(c, 113, "/whitelist a");
        suggest(c, 114, "/banlist ");
        suggest(c, 115, "/kick ");
        suggest2(c, 116, "/te");
        suggest2(c, 117, "/gamemode ");
        // ---- lists
        chat(c, 118, "/whitelist add friend");
        chat(c, 119, "/whitelist add pal");
        chat(c, 120, "/whitelist list");
        chat(c, 121, "/whitelist remove friend");
        chat(c, 122, "/whitelist");
        chat(c, 123, "/whitelist add");
        chat(c, 124, "/whitelist on");
        chat(c, 125, "/whitelist off");
        chat(c, 126, "/whitelist reload");
        chat(c, 127, "/ban griefer");
        chat(c, 128, "/ban griefer2 took my stuff");
        chat(c, 129, "/banlist");
        chat(c, 130, "/pardon griefer");
        chat(c, 131, "/banlist");
        chat(c, 132, "/pardon");
        chat(c, 133, "/ban-ip 1.2.3.4");
        chat(c, 134, "/ban-ip 1.2.3.4 spam");
        chat(c, 135, "/banlist ips");
        chat(c, 136, "/pardon-ip 1.2.3.4");
        chat(c, 137, "/pardon-ip 1.2.3");
        chat(c, 138, "/pardon-ip");
        chat(c, 139, "/ban-ip nobody");
        chat(c, 140, "/save-off");
        chat(c, 141, "/save-off");
        chat(c, 142, "/save-on");
        chat(c, 143, "/save-on");
        chat(c, 144, "/setidletimeout 0");
        chat(c, 145, "/setidletimeout");
        chat(c, 146, "/setidletimeout -1");
        // ---- kick
        chat(c, 147, "/kick");
        chat(c, 148, "/kick nobody");
        chat(c, 149, "/kick probe2 bye now");
        chat(c, 150, "/kick probe2");
        chat(c, 151, "/say after");
    }
}
