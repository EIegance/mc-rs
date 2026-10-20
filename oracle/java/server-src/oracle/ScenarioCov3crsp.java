package oracle;

import net.minecraft.network.packet.Packet;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "cov3crsp" (COV3c): {@code PlayerManager.respawn} / {@code PlayerEntity.loadSpawnPoint} with a spawn point. One survival player in
 * a stone arena (25 x 25, a floor of stone, air above) lies down in a bed at night (the real {@code wakeUp}: a spawn point that is not
 * forced), then dies ({@code /kill}) and respawns (the client's status 1) in ten rounds of 50 ticks:
 * <ol start="0">
 * <li>the bed it slept in is still there: it respawns beside the bed ({@code BedBlock.getSpawnPoint});</li>
 * <li>the bed is gone (both halves set to air) and the spawn point is not forced: game event 0 (no bed), the player is at the world's spawn,
 * the spawn point is not kept;</li>
 * <li>{@code /spawnpoint probe x y z} (forced) on a free cell: it respawns on the cell;</li>
 * <li>... on a solid cell (the floor): game event 0;</li>
 * <li>... on a cell of water: game event 0;</li>
 * <li>... on a free cell with a block over it: game event 0;</li>
 * <li>... on a bed enclosed by stone (no cell beside it to stand on): game event 0;</li>
 * <li>... on a bed facing west in the open: it respawns beside it;</li>
 * <li>... on the free cell of round 2 again;</li>
 * <li>no command: the forced spawn point of round 8 is still the player's.</li>
 * </ol>
 * Records: the stage's ({@code fill}, {@code put}, {@code putlate}, {@code settime}, {@code console}), the client's packets. No second player;
 * the player's save data ({@code pnbt}: SpawnX/Y/Z, SpawnForced) is compared every tick.
 */
final class ScenarioCov3crsp extends CmdBase {
    static final int BASE = 130;
    static final int ROUND = 50;

    boolean secondPlayer() {
        return false;
    }

    boolean pnbt() {
        return true;
    }

    ServerPlayerEntity me(Ctx c) {
        return ((ServerPlayNetworkHandler) c.conn.listener).player;
    }

    boolean teleported(Ctx c) throws Exception {
        java.lang.reflect.Field f = Names.field(ServerPlayNetworkHandler.class, "teleported");
        f.setAccessible(true);
        return f.getBoolean(c.conn.listener);
    }

    void late(Ctx c, int x, int y, int z, int id, int meta) {
        D197.putLate(c, x, y, z, id, meta);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 208);
        console(c, 3, "op probe");
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 12, py - 1, pz - 12, px + 12, py - 1, pz + 12, 1);
            fill(c, px - 12, py, pz - 12, px + 12, py + 6, pz + 12, 0);
            // the bed it sleeps in (foot, head to the south)
            put(c, px + 1, py, pz, 26, 0);
            put(c, px + 1, py, pz + 1, 26, 8);
            // a bed enclosed by stone: no cell beside it to stand on
            fill(c, px - 10, py, pz - 3, px - 6, py + 1, pz + 4, 1);
            put(c, px - 8, py, pz, 26, 0);
            put(c, px - 8, py, pz + 1, 26, 8);
            // a bed facing west (metadata 1: the head is the foot's western neighbour) in the open
            put(c, px + 9, py, pz + 3, 26, 1);
            put(c, px + 8, py, pz + 3, 26, 9);
            // a cell of water, a cell under a block
            put(c, px + 6, py, pz + 6, 9, 0);
            put(c, px - 6, py + 1, pz - 6, 1, 0);
        }
        if (i == 8) {
            c.world.getData().setTimeOfDay(14000L);
            c.lines.add("settime i:" + i + " l:14000");
        }
        if (i == 10) {
            net.minecraft.item.ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px + 1, py, pz, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.5F));
        }
        // the client echoes each teleport of the server (the sleep position, the wake position, the respawn) at once
        if (i >= 12 && !teleported(c)) {
            ServerPlayerEntity m = me(c);
            PlayerProbe.queue(c.conn, c.lines, i, new PlayerMovePacket.PositionAndAngles(m.x, m.y, m.y + 1.62, m.z, m.yaw, m.pitch, true));
        }
        if (i < BASE) return;
        int k = (i - BASE) / ROUND;
        int t = (i - BASE) % ROUND;
        if (k > 9) return;
        if (t == 0) {
            switch (k) {
                case 1:
                    late(c, px + 1, py, pz, 0, 0);
                    late(c, px + 1, py, pz + 1, 0, 0);
                    break;
                case 2: console(c, i, "spawnpoint probe " + (px + 6) + " " + py + " " + (pz - 6)); break;
                case 3: console(c, i, "spawnpoint probe " + (px + 6) + " " + (py - 1) + " " + (pz - 6)); break;
                case 4: console(c, i, "spawnpoint probe " + (px + 6) + " " + py + " " + (pz + 6)); break;
                case 5: console(c, i, "spawnpoint probe " + (px - 6) + " " + py + " " + (pz - 6)); break;
                case 6: console(c, i, "spawnpoint probe " + (px - 8) + " " + py + " " + pz); break;
                case 7: console(c, i, "spawnpoint probe " + (px + 9) + " " + py + " " + (pz + 3)); break;
                case 8: console(c, i, "spawnpoint probe " + (px + 6) + " " + py + " " + (pz - 6)); break;
                default: break;
            }
        }
        if (t == 3) chat(c, i, "/kill");
        if (t == 8) respawnPacket(c);
    }

    void respawnPacket(Ctx c) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeByte(1);
        Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
        cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, cs);
    }
}
