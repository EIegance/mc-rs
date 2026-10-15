package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "creativevoid" (D230, play-test 2 item 5): a creative player (abilities.invulnerable) is still killed by
 * {@code DamageSource.OUT_OF_WORLD}: {@code /kill} at tick 10 (respawn at 25), then {@code /tp} to y -70 (the void, 4 damage
 * whenever the invulnerability window allows) at 34 until the death, respawn at 130, creative again at 134, the void again
 * at 138 (the second death is not respawned). The first player is an operator through the console; a second watches from 40.
 */
final class ScenarioCreativevoid extends CmdBase {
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
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
        }
        console(c, 3, "op probe");
        chat(c, 5, "/gamemode 1");
        chat(c, 10, "/kill");
        respawn(c, 25);
        chat(c, 30, "/gamemode 1");
        chat(c, 34, "/tp probe " + px + " -70 " + pz);
        respawn(c, 130);
        chat(c, 134, "/gamemode 1");
        chat(c, 138, "/tp probe " + px + " -70 " + pz);
    }
}
