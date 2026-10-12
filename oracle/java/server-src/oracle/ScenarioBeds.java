package oracle;

import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.Packet;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.PlayerMovementActionPacket;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "beds" (D125): the first player places a bed with the item (an invalid face first), right-clicks it by day
 * ("tile.bed.noSleep"), the second player (from 40) does the same on a bed set by the probe; at 44 it becomes night; both
 * sleep (the client echoes the server's teleport), a bed is clicked while it is occupied, the second player's bed
 * is removed under him (he wakes), he leaves a second bed with the leave-bed packet and lies down again, the first leaves his
 * bed and lies down again; when both have slept 100 ticks the night is skipped (everyone wakes, the time is the
 * next morning); then the first bed is clicked by day and removed (the foot drops its item).
 *
 * <p>Every block set by the probe is recorded as {@code bset i:tick i:x i:y i:z i:id i:meta i:flags}; the time of day as
 * {@code settime i:tick l:value}.
 */
final class ScenarioBeds extends Scenario {
    int px, py, pz;
    int bx, by, bz;
    int[] headA;

    void bset(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("bset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void stage(Ctx c, int x, int y, int z) {
        for (int xx = x - 3; xx <= x + 3; xx++) {
            for (int zz = z - 3; zz <= z + 3; zz++) {
                bset(c, xx, y - 1, zz, 1, 0, 2);
                for (int yy = y; yy <= y + 3; yy++) bset(c, xx, yy, zz, 0, 0, 2);
            }
        }
    }

    ServerPlayerEntity second(Ctx c) {
        return ((ServerPlayNetworkHandler) c.conn2.listener).player;
    }

    boolean teleported(Object handler) throws Exception {
        java.lang.reflect.Field f = Names.field(ServerPlayNetworkHandler.class, "teleported");
        f.setAccessible(true);
        return f.getBoolean(handler);
    }

    /** What the standing client sends: its position when the server's teleport is not answered yet, and a plain move. */
    void moves(Ctx c, boolean two) throws Exception {
        Object handler = two ? c.conn2.listener : c.conn.listener;
        ServerPlayerEntity p = ((ServerPlayNetworkHandler) handler).player;
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeBoolean(true);
        Packet mv = new PlayerMovePacket();
        mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        if (!teleported(handler)) {
            Packet echo = new PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true);
            if (two) PlayerProbe.queue2(c.conn2, c.lines, c.i, echo);
            else PlayerProbe.queue(c.conn, c.lines, c.i, echo);
        }
        if (two) PlayerProbe.queue2(c.conn2, c.lines, c.i, mv);
        else if (c.i > 1) {
            // (standStill already sent this player's plain move)
        }
    }

    Packet click(PlayerEntity p, int x, int y, int z, int face) throws Exception {
        ItemStack held = p.inventory.items[p.inventory.selectedSlot];
        return PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.5F);
    }

    Packet action(PlayerEntity p, int action) {
        PlayerMovementActionPacket pk = new PlayerMovementActionPacket();
        pk.id = p.networkId;
        pk.action = action;
        pk.data = 0;
        return pk;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            c.p.inventory.items[0] = new ItemStack(355, 3, 0);
            stage(c, px, py, pz);
        }
        if (c.i < 2) return;
        // the first player: a bed on the floor east of him (the other face does nothing), clicked by day
        if (c.i == 5) PlayerProbe.queue(c.conn, c.lines, c.i, click(c.p, px + 1, py - 1, pz, 2));
        if (c.i == 7) PlayerProbe.queue(c.conn, c.lines, c.i, click(c.p, px + 1, py - 1, pz, 1));
        if (c.i == 9) {
            int meta = c.world.getBlockMetadata(px + 1, py, pz) & 3;
            int[][] off = {{0, 1}, {-1, 0}, {0, -1}, {1, 0}};
            headA = new int[]{px + 1 + off[meta][0], py, pz + off[meta][1]};
            c.lines.add("bedinfo i:" + meta + " i:" + c.world.getBlock(px + 1, py, pz) + " i:" + c.world.getBlock(headA[0], headA[1], headA[2]));
        }
        if (c.i == 20) PlayerProbe.queue(c.conn, c.lines, c.i, click(c.p, px + 1, py, pz, 1));
        if (c.i == 30) PlayerProbe.queue(c.conn, c.lines, c.i, click(c.p, headA[0], headA[1], headA[2], 1));
        // the second player, from 40: two beds beside him, one clicked by day
        if (c.i >= 41) moves(c, true);
        if (c.i >= 48) moves(c, false);
        if (c.i == 42) {
            ServerPlayerEntity b = second(c);
            bx = MathHelper.floor(b.x);
            by = MathHelper.floor(b.y);
            bz = MathHelper.floor(b.z);
            stage(c, bx, by, bz);
            bset(c, bx + 1, by, bz, 26, 0, 2);
            bset(c, bx + 1, by, bz + 1, 26, 8, 2);
            bset(c, bx - 1, by, bz, 26, 2, 2);
            bset(c, bx - 1, by, bz - 1, 26, 10, 2);
        }
        if (c.i == 43) PlayerProbe.queue2(c.conn2, c.lines, c.i, click(second(c), bx + 1, by, bz + 1, 1));
        if (c.i == 44) {
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("settime i:" + c.i + " l:15000");
        }
        // night: the first player lies down (the echo of the teleport follows), then the second
        if (c.i == 47) PlayerProbe.queue(c.conn, c.lines, c.i, click(c.p, px + 1, py, pz, 1));
        if (c.i == 51) PlayerProbe.queue2(c.conn2, c.lines, c.i, click(second(c), bx + 1, by, bz + 1, 1));
        // the occupied beds
        if (c.i == 60) PlayerProbe.queue(c.conn, c.lines, c.i, click(c.p, headA[0], headA[1], headA[2], 1));
        if (c.i == 62) PlayerProbe.queue2(c.conn2, c.lines, c.i, click(second(c), bx + 1, by, bz, 1));
        // the second player's bed goes away under him
        if (c.i == 64) bset(c, bx + 1, by, bz + 1, 0, 0, 3);
        // he lies down on the other bed, gets up with the leave-bed packet, lies down again
        if (c.i == 68) PlayerProbe.queue2(c.conn2, c.lines, c.i, click(second(c), bx - 1, by, bz - 1, 1));
        if (c.i == 80) PlayerProbe.queue2(c.conn2, c.lines, c.i, action(second(c), 3));
        if (c.i == 84) PlayerProbe.queue2(c.conn2, c.lines, c.i, click(second(c), bx - 1, by, bz, 1));
        // the first player gets up and lies down again
        if (c.i == 90) PlayerProbe.queue(c.conn, c.lines, c.i, action(c.p, 3));
        if (c.i == 95) PlayerProbe.queue(c.conn, c.lines, c.i, click(c.p, px + 1, py, pz, 1));
        // (both have slept 100 ticks at about 196: the night is skipped); by day the bed does not take him, then it goes
        if (c.i == 215) PlayerProbe.queue(c.conn, c.lines, c.i, click(c.p, headA[0], headA[1], headA[2], 1));
        // the first player dies and asks to respawn: at the bed (the skip set his spawn point); then the bed goes, he
        // dies again and the spawn point is not valid any more
        if (c.i == 230 || c.i == 250) {
            ServerPlayerEntity cur = ((ServerPlayNetworkHandler) c.conn.listener).player;
            boolean took = cur.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
            c.lines.add("damaged i:" + c.i + " z:" + (took ? 1 : 0));
        }
        if (c.i == 232 || c.i == 252) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeByte(1);
            Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
            cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, cs);
        }
        if (c.i == 240) bset(c, headA[0], headA[1], headA[2], 0, 0, 3);
    }
}
