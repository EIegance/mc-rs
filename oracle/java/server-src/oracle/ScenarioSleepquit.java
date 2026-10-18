package oracle;

import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtDouble;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "sleepquit" (S1 of the coverage gaps): a player who quit while asleep comes back. At 40, before the second player joins,
 * the probe writes {@code players/probe2.dat} from the first player's own save data with {@code Sleeping} 1, {@code SleepTimer} 60
 * and {@code Pos} in the head of a bed it has built (occupied, as it is when somebody lies in it): {@code PlayerEntity.readCustomNbt}
 * sets {@code sleepingPos} to the block and calls {@code wakeUp(true, true, false)} (the bed becomes free, the player is put on the
 * free block beside it, the timer is 0). Recorded as {@code playerdat i:tick <gzip hex>}. Stage blocks are {@code put}s at 2. The
 * variant {@code sleepquit2} removes the bed before the login (the player stays where the file put him).
 */
class ScenarioSleepquit extends StageBase {
    boolean bedPresent() {
        return true;
    }

    static NbtList dlist(double... v) {
        NbtList l = new NbtList();
        for (double d : v) l.addElement(new NbtDouble(null, d));
        return l;
    }

    double tx, ty, tz;
    float tyaw, tpitch;

    void writeFile(Ctx c) throws Exception {
        NbtCompound tag = new NbtCompound();
        c.p.writeNbtWithoutId(tag);
        // the head of the bed, one block ahead of the player (+z) and one to the side
        tx = px + 2 + 0.5;
        ty = py + 0.9375;
        tz = pz + 1 + 0.5;
        tyaw = c.p.yaw;
        tpitch = c.p.pitch;
        tag.put("Pos", dlist(tx, ty, tz));
        tag.putBoolean("Sleeping", true);
        tag.putShort("SleepTimer", (short) 60);
        EntityNbtProbe.zeroUuids(tag);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.writeCompressed(tag, bo);
        byte[] bytes = bo.toByteArray();
        java.lang.reflect.Field sf = Names.field(net.minecraft.server.PlayerManager.class, "dataStorage");
        sf.setAccessible(true);
        Object st = sf.get(c.server.getPlayerManager());
        java.lang.reflect.Field df = Names.field(net.minecraft.world.storage.AlphaWorldStorage.class, "playerDataDir");
        df.setAccessible(true);
        java.io.File dir = (java.io.File) df.get(st);
        dir.mkdirs();
        java.io.FileOutputStream fo = new java.io.FileOutputStream(new java.io.File(dir, "probe2.dat"));
        fo.write(bytes);
        fo.close();
        c.lines.add("playerdat i:" + c.i + " " + ServerProbe.hex(bytes));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 4, py - 1, pz - 4, px + 8, py - 1, pz + 6, 1);
            fill(c, px - 4, py, pz - 4, px + 8, py + 3, pz + 6, 0);
            // a bed along z: the foot at (px + 2, pz), the head one block on (occupied: bit 2); facing 0 = +z
            put(c, px + 2, py, pz, 26, 0);
            put(c, px + 2, py, pz + 1, 26, 8 | 4);
        }
        if (i == 30 && !bedPresent()) {
            c.world.setBlockWithMetadata(px + 2, py, pz, 0, 0, 2);
            c.world.setBlockWithMetadata(px + 2, py, pz + 1, 0, 0, 2);
            c.lines.add("putlate i:" + i + " i:" + (px + 2) + " i:" + py + " i:" + pz + " i:0 i:0 i:2");
            c.lines.add("putlate i:" + i + " i:" + (px + 2) + " i:" + py + " i:" + (pz + 1) + " i:0 i:0 i:2");
        }
        if (i == 40) writeFile(c);
        if (i == 41) {
            // the second client confirms its login teleport (the position the server sent)
            net.minecraft.entity.living.player.PlayerEntity p2 = null;
            for (Object o : c.world.players) {
                if (((net.minecraft.entity.living.player.PlayerEntity) o).getCommandSourceName().equals("probe2")) p2 = (net.minecraft.entity.living.player.PlayerEntity) o;
            }
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i >= 42) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
        }
    }
}
