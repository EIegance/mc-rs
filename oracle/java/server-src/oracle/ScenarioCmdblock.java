package oracle;

import net.minecraft.network.packet.CustomPayloadPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "cmdblock" (S6, COVERAGE_GAPS): command blocks that run. A server with {@code enable-command-block=true} and
 * {@code op-permission-level=2}. A stage with five command blocks: L1 (the lab: a redstone block above it powers it), LV
 * (a lever on the wall behind it), BT (a stone button), N (placed by the player from a stack named "Cmdy", so its
 * {@code CustomName} is "Cmdy") and CBc (a comparator beside it reads its success count, a lamp beyond the comparator).
 * The operator (creative) sets each command with {@code MC|AdvCdm}; the blocks are powered at chosen ticks. Also: a stone
 * placed and removed beside a block that is on (a neighbour update without a rising edge), the same beside an unpowered
 * one (the old "neighborChanged of block 137" panic), a piston facing a command block (it cannot be pushed), pulses that
 * end before the block's tick (the tick runs anyway). The lab then runs a list of commands one after the other, each
 * with a pulse of the redstone block: say / tp / give / testfor / gamerule commandBlockOutput / invalid / empty / time /
 * kill / effect / gamemode / selectors with their arguments / scoreboard / commands above permission level 2 / ... The second
 * player (operator from 42) is the witness for the messages to operators. The saved chunks ({@code bechunk}) carry the
 * block entities ({@code Command}, {@code SuccessCount}, {@code CustomName}).
 */
class ScenarioCmdblock extends CmdBase {
    int lx, ly, lz;
    int vx, vz, bx, bz, nx, nz, cx;

    static final String[] LAB = {
        "say hello world",
        "tp @p ~ ~5 ~",
        "give @p 1 3",
        "testfor @p",
        "testfor @a[r=1]",
        "gamerule commandBlockOutput false",
        "give @a 4 2",
        "tell @p quiet",
        "gamerule commandBlockOutput true",
        "xp 5 @a",
        "foobar 1 2",
        "",
        "time set 1000",
        "kill",
        "effect @p 1 5 1",
        "gamemode 1 @a[m=0]",
        "gamemode 0 @a[name=probe2]",
        "say @a",
        "say @r",
        "say @p[r=30]",
        "say @a[x=0,y=0,z=0,r=10]",
        "say @a[c=1]",
        "say @a[m=1,c=-1]",
        "scoreboard objectives add k dummy",
        "scoreboard players set @p k 5",
        "say @a[score_k_min=3]",
        "say @a[score_k=3]",
        "scoreboard players add probe2 k 2",
        "scoreboard teams add red",
        "scoreboard teams join red",
        "kick probe2",
        "deop probe2",
        "stop",
        "me waves",
        "help",
        "seed",
        "difficulty 2",
        "toggledownfall",
        "defaultgamemode 1",
        "spawnpoint @p",
        "clear @p",
        "enchant @p 16 1",
        "playsound random.pop @a",
        "time add 20",
        "weather clear 100",
        "say ~ ~ ~ @p[name=!probe]",
        "tp probe2 @p",
        "tp @a[name=probe2] ~1 ~ ~1",
    };
    static final int LAB_START = 50;
    static final int LAB_STEP = 6;

    void payload(Ctx c, int x, int y, int z, String s) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
        o.writeInt(x);
        o.writeInt(y);
        o.writeInt(z);
        o.writeShort(s.length());
        o.writeChars(s);
        PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket("MC|AdvCdm", bo.toByteArray()));
    }

    void late(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 3);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:3");
    }

    void saveBoth(Ctx c) throws Exception {
        int[] xs = {(lx - 5) >> 4, (lx + 8) >> 4};
        int[] zs = {(lz - 1) >> 4, (lz + 4) >> 4};
        for (int a = 0; a < 2; a++) {
            for (int b = 0; b < 2; b++) {
                if (a == 1 && xs[1] == xs[0]) continue;
                if (b == 1 && zs[1] == zs[0]) continue;
                saveChunk(c, xs[a], zs[b]);
            }
        }
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 1) {
            giveAt(4, 0, 69, 1, 0);
            giveAt(4, 1, 77, 1, 0);
            giveNamedAt(4, 2, 137, 1, 0, "Cmdy");
        }
        runGives(c);
        runNamedGives(c);
        runPlan(c);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            lx = px - 3;
            ly = py;
            lz = pz + 2;
            vx = px - 1;
            vz = pz + 3;
            bx = px + 1;
            bz = pz + 3;
            nx = px + 4;
            nz = pz + 3;
            cx = px + 3;
            fill(c, px - 5, py, pz + 1, px + 5, py + 4, pz + 6, 0);
            fill(c, px - 5, py - 1, pz + 1, px + 5, py - 1, pz + 6, 1);
            fill(c, px - 5, py, pz + 5, px + 5, py + 3, pz + 5, 1);
            put(c, lx, py, lz, 137, 0);
            put(c, vx, py, vz, 137, 0);
            put(c, bx, py, bz, 137, 0);
            put(c, cx, py, lz, 137, 0);
            put(c, cx - 1, py, lz, 149, 3);
            put(c, cx - 2, py, lz, 123, 0);
            // the player places lever (against the wall), button, and the named command block (on the floor)
            select(6, 0);
            click(7, vx, py, pz + 5, 2);
            select(8, 1);
            click(9, bx, py, pz + 5, 2);
            select(10, 2);
            click(11, nx, py - 1, nz, 1);
            select(12, 8);
            click(26, vx, py, pz + 4, 1);
            click(31, vx, py, pz + 4, 1);
            click(33, bx, py, pz + 4, 1);
            // the operator (creative) breaks the comparator's command block at the end: no drop, the comparator and the lamp follow
            mine(LAB_START + LAB_STEP * LAB.length + 24, 0, cx, py, lz);
        }
        if (i < 5) {
            console(c, 3, "op probe");
        }
        if (i == 5) gameMode(c, 1);
        if (i < 14) return;
        // ---- the commands of the five blocks
        if (i == 14) payload(c, lx, ly, lz, "say hi");
        if (i == 15) payload(c, vx, py, vz, "say lever");
        if (i == 16) payload(c, bx, py, bz, "say button");
        if (i == 17) payload(c, nx, py, nz, "say named");
        if (i == 18) payload(c, cx, py, lz, "say comparator");
        if (i == 20) saveBoth(c);
        // ---- L1: a redstone block above it, on and off
        if (i == 21) late(c, lx, ly + 1, lz, 152, 0);
        if (i == 24) late(c, lx, ly + 1, lz, 0, 0);
        // ---- LV: the lever on; stone beside the block while it is on (no rising edge); the lever off
        if (i == 28) late(c, vx - 1, py, vz, 1, 0);
        if (i == 29) late(c, vx - 1, py, vz, 0, 0);
        // ---- BT: the button (it lets go after 20 ticks)
        // ---- N: a redstone block above the named block
        if (i == 35) late(c, nx, py + 1, nz, 152, 0);
        if (i == 38) late(c, nx, py + 1, nz, 0, 0);
        // ---- CBc: success count 1 into the comparator, the lamp lights
        if (i == 36) late(c, cx, py + 1, lz, 152, 0);
        if (i == 39) late(c, cx, py + 1, lz, 0, 0);
        // ---- a neighbour update at an unpowered block (the old panic), and a piston facing a command block
        if (i == 41) late(c, lx - 1, ly, lz, 1, 0);
        if (i == 42) late(c, lx - 1, ly, lz, 0, 0);
        if (i == 43) late(c, lx - 1, ly, lz, 33, 5);
        if (i == 44) late(c, lx - 1, ly + 1, lz, 152, 0);
        if (i == 45) late(c, lx - 1, ly + 1, lz, 0, 0);
        if (i == 46) late(c, lx - 1, ly, lz, 0, 0);
        // ---- the second player: an operator, 8 blocks east of the first
        console(c, 42, "op probe2");
        chat(c, 44, "/tp probe2 probe");
        chat(c, 47, "/tp probe2 ~8 ~ ~");
        chat(c, 48, "/testfor probe");
        // ---- the lab
        for (int k = 0; k < LAB.length; k++) {
            int t = LAB_START + LAB_STEP * k;
            if (i == t) payload(c, lx, ly, lz, LAB[k]);
            if (i == t + 2) late(c, lx, ly + 1, lz, 152, 0);
            if (i == t + 4) late(c, lx, ly + 1, lz, 0, 0);
        }
        int end = LAB_START + LAB_STEP * LAB.length;
        if (i == end - 1) saveBoth(c);
        // ---- pulses that end before the block's tick: the tick runs anyway
        if (i == end) payload(c, nx, py, nz, "say pulse");
        for (int k = 0; k < 4; k++) {
            if (i == end + 2 + 2 * k) late(c, nx, py + 1, nz, 152, 0);
            if (i == end + 3 + 2 * k) late(c, nx, py + 1, nz, 0, 0);
        }
        // the comparator after the lab changes the command of CBc to nothing and pulses it: its count goes to 0
        if (i == end + 12) payload(c, cx, py, lz, "foo");
        if (i == end + 14) late(c, cx, py + 1, lz, 152, 0);
        if (i == end + 17) late(c, cx, py + 1, lz, 0, 0);
        if (i == end + 22) saveBoth(c);
        if (i == end + 27) saveBoth(c);
    }
}
