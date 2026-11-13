package oracle;

/**
 * Variant "cmds8" (parity read of the commands, rows 2 to 9 of docs/decisions/pending/parity-read-commands.md): the selector error paths
 * ({@code @r[c=-1]}: {@code subList} of a negative count; {@code @f[c=2]}: {@code select} returns null into the loop), the Unicode digits of
 * {@code Integer.parseInt}, the hex floating literals of {@code Double.parseDouble}, a single supplementary character where the kick and
 * ban commands count UTF-16 units, an {@code @a[x=2147483647,...]} whose int distance wraps, and numbers {@code Double.toString} prints
 * (the too-big and too-small texts). probe is an operator from tick 3, probe2 joins at 40.
 */
final class ScenarioCmds8 extends CmdBase {
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    void before(Ctx c) throws Exception {
        start(c);
        // (chunk population makes horses: the identity hashes of their jump strength attributes)
        D167.hashes(c, hashed);
        console(c, 3, "op probe");
        // row 2: selector error paths (probe alone online)
        chat(c, 5, "/say @r[c=-1]");
        chat(c, 6, "/tell @r[c=-1] hi");
        chat(c, 7, "/tell @f[c=2] hi");
        chat(c, 8, "/gamemode 1 @r[c=-1]");
        chat(c, 9, "/gamemode 1 @f[c=2]");
        chat(c, 10, "/say @f[c=2]");
        chat(c, 11, "/say @r");
        chat(c, 12, "/say @r[c=0]");
        chat(c, 13, "/say @p[c=-1]");
        chat(c, 14, "/say @a[c=-1]");
        // row 4: Integer.parseInt takes any Unicode digit
        chat(c, 15, "/time set １０００");
        chat(c, 16, "/xp ５ probe");
        chat(c, 17, "/give probe ２６４");
        chat(c, 18, "/effect probe １ ５");
        chat(c, 19, "/gamemode ١ probe");
        chat(c, 20, "/difficulty १");
        // row 5: Double.parseDouble takes hex floating literals
        chat(c, 21, "/tp probe 0x1p4 64 0");
        chat(c, 22, "/tp probe 0x1.8p1 64 0");
        chat(c, 23, "/tp probe 0x1p4 0x1p6 0x1p4");
        // (no /spreadplayers: its Random is unseeded)
        chat(c, 24, "/tp probe -0x1.fp4 64 0X1P3");
        // row 8: a single supplementary character is two UTF-16 units
        chat(c, 25, "/kick 😀");
        chat(c, 26, "/ban-ip 😀");
        chat(c, 27, "/pardon-ip 😀");
        chat(c, 28, "/kick x");
        chat(c, 29, "/ban-ip x");
        chat(c, 30, "/pardon-ip x");
        // row 9: the squared distance wraps (int subtraction)
        chat(c, 31, "/say @a[x=2147483647,y=0,z=0,r=1]");
        chat(c, 32, "/say @a[x=-2147483648,y=2147483647,z=2147483647,r=1]");
        chat(c, 33, "/say @a[x=2147483647,y=-2147483648,z=0,r=1000000]");
        // row 3: Double.toString of the numbers in the error texts
        chat(c, 34, "/tp probe 2.82879384806159E17 64 0");
        chat(c, 35, "/tp probe 8.41E21 64 0");
        chat(c, 36, "/tp probe 1.0E23 64 0");
        chat(c, 37, "/tp probe 0.5 4.9E-324 0.5");
        chat(c, 38, "/playsound random.pop probe 0 0 0 3.4028235E39");
        chat(c, 39, "/tp probe -3.0000001E7 64 0");
        // after the second player joined (40): the same selector paths with two players
        console(c, 45, "op probe2");
        chat(c, 46, "/say @r[c=-1]");
        chat(c, 47, "/tell @f[c=2] hi");
        chat(c, 48, "/gamemode 1 @f[c=2]");
        chat(c, 49, "/say @a[x=2147483647,y=0,z=0,r=1]");
        chat2(c, 50, "/say @r[c=-1]");
        chat2(c, 51, "/say @f[c=2]");
        console(c, 52, "say @r[c=-1]");
        console(c, 53, "tell probe @f[c=2] hi");
        console(c, 54, "gamemode 1 @r[c=-1]");
        console(c, 55, "xp ５ probe2");
        console(c, 56, "tp probe2 0x1p3 64 0x1p3");
    }
}
