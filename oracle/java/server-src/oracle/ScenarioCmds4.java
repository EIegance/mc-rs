package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "cmds4" (D208): Health Boost, Absorption and Saturation through {@code /effect}, and the game rules doing what they
 * say: doDaylightCycle (the time stops, the time packets are negated), doTileDrops (a mined stone drops nothing),
 * doMobLoot (a pig killed by the player drops and gives nothing), keepInventory (a player killed by {@code /kill} keeps its
 * inventory and experience across the respawn), doFireTick (a fire next to planks stays as it is) and naturalRegeneration
 * (a hurt peaceful player does not heal). The first player is an operator through the console; a second watches from 40.
 */
final class ScenarioCmds4 extends CmdBase {
    private net.minecraft.entity.living.mob.MobEntity pig1, pig2;

    void respawn(Ctx c, int tick) throws Exception {
        if (c.i != tick) return;
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeByte(1);
        net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
        cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, cs);
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i >= 4) runPlan(c);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            give(c, 0, 276, 1, 0);
            give(c, 1, 257, 1, 0);
            give(c, 2, 4, 33, 0);
            give(c, 3, 5, 12, 0);
            // stone to mine, and planks beside a fire
            put(c, px - 1, py, pz + 3, 1, 0);
            put(c, px, py, pz + 3, 1, 0);
            put(c, px + 1, py, pz + 3, 1, 0);
            put(c, px + 3, py, pz + 3, 5, 0);
            put(c, px + 3, py, pz + 4, 5, 0);
            put(c, px + 3, py + 1, pz + 3, 5, 0);
            // the plan: mining the first stone (45-58) and the second (64-76) with the iron pickaxe in slot 1
            mine(46, 58, px - 1, py, pz + 3);
            mine(64, 76, px, py, pz + 3);
        }
        console(c, 3, "op probe");
        if (i == 4) setFood(c, 8);
        // ---- effects
        chat(c, 5, "/effect probe 21 100 1");
        chat(c, 8, "/effect probe 22 100 0");
        chat(c, 10, "/effect probe 23");
        chat(c, 12, "/effect probe 21 0");
        chat(c, 13, "/effect probe 21 5 0");
        chat(c, 14, "/effect probe 22 0");
        chat(c, 15, "/effect probe clear");
        // ---- doDaylightCycle: the time packets at 20 and 40 are negated, the day does not move
        chat(c, 16, "/gamerule doDaylightCycle false");
        chat(c, 17, "/time set 1000");
        chat(c, 42, "/gamerule doDaylightCycle true");
        // ---- doTileDrops: the first stone drops nothing, the second does
        chat(c, 44, "/gamerule doTileDrops false");
        if (i == 45) selectSlot(c, 1);
        chat(c, 62, "/gamerule doTileDrops true");
        // ---- doMobLoot: the first pig drops nothing and gives no experience, the second does
        chat(c, 80, "/gamerule doMobLoot false");
        if (i == 81) {
            pig1 = D157.place(c, 90, c.p.x + 0.5, c.p.y, c.p.z + 1.5, 0.0F);
            selectSlot(c, 0);
        }
        if (i == 84 || i == 96) interact(c, pig1.networkId, 1);
        chat(c, 110, "/gamerule doMobLoot true");
        if (i == 112) pig2 = D157.place(c, 90, c.p.x + 0.5, c.p.y, c.p.z + 1.5, 0.0F);
        if (i == 115 || i == 127) interact(c, pig2.networkId, 1);
        // ---- keepInventory: killed twice, the inventory is kept the first time
        chat(c, 140, "/xp 5L");
        chat(c, 141, "/gamerule keepInventory true");
        chat(c, 142, "/kill");
        respawn(c, 150);
        chat(c, 155, "/gamerule keepInventory false");
        chat(c, 156, "/kill");
        respawn(c, 180);
        // ---- doFireTick: a fire next to planks stays; with the rule on it spreads
        chat(c, 185, "/gamerule doFireTick false");
        chat(c, 186, "/give probe 259 1");
        if (i == 188) D197.putLate(c, px + 2, py, pz + 3, 51, 0);
        chat(c, 240, "/gamerule doFireTick true");
        // ---- naturalRegeneration: a peaceful player, hurt, does not heal
        chat(c, 241, "/difficulty peaceful");
        chat(c, 242, "/gamerule naturalRegeneration false");
        if (i == 243) {
            // (c.p is the player that died: the live one is the respawned entity)
            for (Object o : c.world.players) {
                net.minecraft.entity.living.player.PlayerEntity pl = (net.minecraft.entity.living.player.PlayerEntity) o;
                if (pl.getName().equals("probe")) {
                    pl.setHealth(8.0F);
                    c.lines.add("health i:" + i + " f:" + Integer.toHexString(Float.floatToRawIntBits(8.0F)));
                }
            }
        }
        chat(c, 280, "/gamerule naturalRegeneration true");
    }
}
