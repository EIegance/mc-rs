package oracle;

import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "sboard2" (D226, the scoreboard): the criteria and the teams in play. Objectives of every criterion are shown
 * (sidebar: totalKillCount, list: deathCount, below the name: health). Both players are in the red team, which does not
 * allow friendly fire: probe kills a pig (totalKillCount), is given Absorption (the health criterion counts health plus
 * absorption), is hurt to 8 and heals back, dies by {@code /kill} (deathCount; the death message and the chat carry the
 * team's prefix and suffix) and respawns (its health score is set again). Then probe hits probe2: refused (the victim's
 * team does not allow friendly fire), allowed once it does (probe2 is left with 1 health), until probe2 dies (probe's playerKillCount and totalKillCount,
 * probe2's deathCount, "death.attack.player" with display names); probe2 respawns, joins the blue team (friendly fire off
 * there too) and is hit by probe again: a player of another team is no friend, the blows land until it dies again.
 * {@code scoreboard.dat} is recorded at the end.
 */
final class ScenarioSboard2 extends SboardBase {
    int px, py, pz;
    net.minecraft.entity.living.mob.MobEntity pig;
    double[] beside;

    static void clientStatus(Ctx c, int tick, boolean second) throws Exception {
        if (c.i != tick) return;
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeByte(1);
        net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
        cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        if (second) PlayerProbe.queue2(c.conn2, c.lines, c.i, cs);
        else PlayerProbe.queue(c.conn, c.lines, c.i, cs);
    }

    /** The living entity of a player by name (the one in the world's list; a respawned player is a new entity). */
    static PlayerEntity live(Ctx c, String name) {
        PlayerEntity found = null;
        for (Object o : c.world.players) {
            PlayerEntity p = (PlayerEntity) o;
            if (p.getName().equals(name) && (found == null || p.getHealth() > 0.0F)) found = p;
        }
        return found;
    }

    /** {@code /tp probe2 <beside probe>} from the console (probe2 1.5 blocks east of probe, the coordinates with a point). */
    void bring(Ctx c, int tick) throws Exception {
        if (c.i == tick) {
            PlayerEntity p = live(c, "probe");
            beside = new double[]{p.x + 1.5, p.y, p.z};
            console(c, tick, "tp probe2 " + beside[0] + " " + beside[1] + " " + beside[2]);
        }
        if (c.i == tick + 1) {
            // probe2's client answers the teleport with the position (until then the server ignores its moves)
            PlayerEntity b = live(c, "probe2");
            PlayerProbe.queue2(c.conn2, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(beside[0], beside[1], beside[1] + 1.62, beside[2], b.yaw, b.pitch, true));
        }
    }

    /** A stack in a hotbar slot of the living probe (recorded as {@code give}). */
    void giveLive(Ctx c, int tick, int slot, int id, int count) {
        if (c.i != tick) return;
        live(c, "probe").inventory.items[slot] = new net.minecraft.item.ItemStack(id, count, 0);
        c.lines.add("give i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:0 i:0");
    }

    /** probe2 is left with one health point (recorded as {@code p2health}): the next blow kills it. */
    void weaken(Ctx c, int tick) {
        if (c.i != tick) return;
        live(c, "probe2").setHealth(1.0F);
        c.lines.add("p2health i:" + c.i + " f:" + Integer.toHexString(Float.floatToRawIntBits(1.0F)));
    }

    /** probe hits probe2 (the swing, then the attack packet). */
    void hit(Ctx c, int tick) throws Exception {
        if (c.i == tick) interact(c, live(c, "probe2").networkId, 1);
    }

    void before(Ctx c) throws Exception {
        start(c);
        scan(c);
        if (c.i >= 4) dirty(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 6, py - 1, pz - 6, px + 6, py - 1, pz + 6, 1);
            fill(c, px - 6, py, pz - 6, px + 6, py + 3, pz + 6, 0);
            give(c, 0, 276, 1, 0);
        }
        console(c, 3, "op probe");
        // ---- the objectives and the teams (probe2 is in red before it has joined)
        many(c, 5, "/scoreboard objectives add deaths deathCount Deaths", "/scoreboard objectives add kills totalKillCount Kills", "/scoreboard objectives add pk playerKillCount",
                "/scoreboard objectives add hp health Health", "/scoreboard objectives add dm dummy", "/scoreboard objectives setdisplay sidebar kills", "/scoreboard objectives setdisplay list deaths",
                "/scoreboard objectives setdisplay belowName hp");
        many(c, 6, "/scoreboard teams add red", "/scoreboard teams add blue", "/scoreboard teams option red color red", "/scoreboard teams option red friendlyfire false",
                "/scoreboard teams join red probe probe2", "/scoreboard teams option blue color blue");
        many(c, 7, "/scoreboard players set probe dm 5");
        // ---- a pig killed by probe: totalKillCount
        if (i == 10) pig = D157.place(c, 90, c.p.x + 0.5, c.p.y, c.p.z + 1.5, 0.0F);
        if (i == 14 || i == 26) interact(c, pig.networkId, 1);
        chat(c, 35, "hello");
        chat2(c, 44, "hi there");
        bring(c, 42);
        // ---- the health criterion: absorption, damage, healing
        many(c, 48, "/effect probe 22 100 1");
        many(c, 55, "/effect probe clear");
        if (i == 60) {
            c.p.setHealth(8.0F);
            c.lines.add("health i:" + i + " f:" + Integer.toHexString(Float.floatToRawIntBits(8.0F)));
        }
        // ---- deathCount: /kill, then the respawn (the health score is set again)
        many(c, 70, "/kill");
        clientStatus(c, 80, false);
        bring(c, 84);
        giveLive(c, 86, 1, 276, 1);
        if (i == 87) selectSlot(c, 1);
        // ---- friendly fire off: refused; on: the blows land until probe2 dies; its client respawns it
        hit(c, 104);
        hit(c, 116);
        many(c, 120, "/scoreboard teams option red friendlyfire true");
        weaken(c, 123);
        hit(c, 124);
        hit(c, 136);
        chat(c, 150, "got him");
        clientStatus(c, 160, true);
        // ---- another team: friendly fire does not matter
        many(c, 165, "/scoreboard teams join blue probe2", "/scoreboard teams option blue friendlyfire false");
        bring(c, 166);
        weaken(c, 223);
        hit(c, 225);
        hit(c, 237);
        many(c, 255, "/scoreboard players list probe", "/scoreboard players list probe2", "/scoreboard players list");
        many(c, 270, "/say @a[score_pk_min=1]", "/say @a[score_deaths_min=2]", "/say @a[score_kills_min=1,team=red]");
        dump(c, 290);
        // probe2's connection is lost at the last tick ("multiplayer.player.left" with its display name)
        if (i == 300) {
            c.lines.add("p2quit i:" + i);
            ((net.minecraft.server.network.handler.ServerPlayNetworkHandler) c.conn2.listener).onDisconnect("disconnect.endOfStream", new Object[0]);
        }
        // both players' health, position and invulnerability timers before each tick
        if (i >= 100 && i <= 260) {
            PlayerEntity a = live(c, "probe"), b = live(c, "probe2");
            c.lines.add("hp2 i:" + i + " f:" + Integer.toHexString(Float.floatToRawIntBits(a.getHealth())) + " f:" + Integer.toHexString(Float.floatToRawIntBits(b.getHealth()))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(a.x)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(b.x)) + " i:" + a.invulnerableTimer + " i:" + b.invulnerableTimer
                    + " i:" + (a.inventory.items[a.inventory.selectedSlot] == null ? -1 : a.inventory.items[a.inventory.selectedSlot].id));
        }
    }
}
