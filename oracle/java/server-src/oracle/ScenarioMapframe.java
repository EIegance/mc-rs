package oracle;

import net.minecraft.entity.decoration.DecorationEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "mapframe" (S1 of the coverage gaps): a map wall that survives a chunk unload. The operator (console {@code op probe}),
 * a creative flier, teleports 500 blocks east to ungenerated terrain, builds a stone slab with a wall high in the air, makes two
 * maps (empty maps used in the air; the first one held selected for a while is painted), hangs two item frames on the wall and puts a
 * map in each (the first turned twice, the second three times). {@code save-all} on the console; the frames' save data is recorded
 * ({@code entnbt i:141 ..}). At 150 the operator teleports back to the spawn: the 21 x 21 chunks round the wall are unloaded and
 * saved (the frames hold their maps); at 260 he teleports back: the chunks are read from the files again (the frames are read
 * back: {@code ItemFrameEntity.readCustomNbt} with a map) and the frames resume sending their maps; the frames are recorded again
 * at 300. At the end the save data of the maps ({@code mapnbt i:id x:bytes}). A second player (joined at 40) stays at the spawn.
 */
final class ScenarioMapframe extends CmdBase {
    static final int TICKS = 340;
    int X, Z, spx, spz;
    int mapA = -1, mapB = -1, f1 = -1, f2 = -1;

    void putLate(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:2");
    }

    int find(Ctx c, int x, int y, int z) {
        for (Object o : c.world.entities) {
            if (o instanceof DecorationEntity) {
                DecorationEntity d = (DecorationEntity) o;
                if (d.blockX == x && d.blockY == y && d.blockZ == z && !d.removed) return d.networkId;
            }
        }
        return -1;
    }

    void useOn(Ctx c, int slot, int x, int y, int z, int face) throws Exception {
        ItemStack s = c.p.inventory.items[slot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, s == null ? -1 : s.id, s == null ? 0 : s.size, s == null ? 0 : s.getMetadata(), 0.5F, 0.5F, 0.5F));
    }

    int slotOfMap(Ctx c, int after) {
        for (int k = after + 1; k < 36; k++) {
            ItemStack s = c.p.inventory.items[k];
            if (s != null && s.id == 358) return k;
        }
        throw new IllegalStateException("no filled map");
    }

    void dumpMaps(Ctx c) throws Exception {
        for (int id = 0; id < 8; id++) {
            net.minecraft.world.map.SavedMapData d = (net.minecraft.world.map.SavedMapData) c.world.loadSavedData(net.minecraft.world.map.SavedMapData.class, "map_" + id);
            if (d == null) continue;
            net.minecraft.nbt.NbtCompound n = new net.minecraft.nbt.NbtCompound();
            d.writeNbt(n);
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
            c.lines.add("mapnbt i:" + id + " " + ServerProbe.hex(bo.toByteArray()));
        }
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 2) {
            spx = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            spz = MathHelper.floor(c.p.z);
            X = spx + 500;
            Z = spz;
        }
        console(c, 3, "op probe");
        chat(c, 4, "/gamemode 1");
        if (i == 6) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream out = new java.io.DataOutputStream(bo);
            out.writeByte(1 | 2 | 4 | 8);
            out.writeFloat(0.05F);
            out.writeFloat(0.1F);
            net.minecraft.network.packet.Packet ab = new net.minecraft.network.packet.PlayerAbilitiesPacket();
            ab.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, ab);
        }
        chat(c, 8, "/tp probe " + X + " 170 " + Z);
        // the client confirms each teleport with its position (the server ignores clicks until the player has moved)
        if (i == 11 || i == 152 || i == 262) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        if (i == 20) {
            for (int x = X - 3; x <= X + 7; x++) for (int z = Z - 1; z <= Z + 7; z++) putLate(c, x, 169, z, 1, 0);
            for (int y = 170; y <= 172; y++) {
                putLate(c, X + 2, y, Z + 3, 1, 0);
                putLate(c, X + 4, y, Z + 3, 1, 0);
            }
        }
        if (i == 24) {
            give(c, 0, 395, 2, 0);
            give(c, 1, 389, 2, 0);
        }
        if (i == 26) selectSlot(c, 0);
        if (i == 28) PotionUtil.use(c, 395, 2, 0);
        if (i == 30) PotionUtil.use(c, 395, 2, 0);
        if (i == 32) {
            mapA = slotOfMap(c, 1);
            mapB = slotOfMap(c, mapA);
            selectSlot(c, mapA);
        }
        // the frames on the wall's north face
        if (i == 100) selectSlot(c, 1);
        if (i == 102) useOn(c, 1, X + 2, 171, Z + 3, 2);
        if (i == 104) useOn(c, 1, X + 4, 171, Z + 3, 2);
        if (i == 108) {
            f1 = find(c, X + 2, 171, Z + 3);
            f2 = find(c, X + 4, 171, Z + 3);
            if (f1 < 0 || f2 < 0) throw new IllegalStateException("no frame " + f1 + " " + f2);
            selectSlot(c, mapA);
        }
        if (i == 110 || i == 112 || i == 114) interact(c, f1, 0);
        if (i == 116) selectSlot(c, mapB);
        if (i == 118 || i == 120 || i == 122 || i == 124) interact(c, f2, 0);
        console(c, 140, "save-all");
        if (i == 141) D157.dumpNbt(c, 141, net.minecraft.entity.decoration.ItemFrameEntity.class);
        chat(c, 150, "/tp probe " + spx + " 170 " + spz);
        chat(c, 260, "/tp probe " + X + " 170 " + Z);
        if (i == 300) D157.dumpNbt(c, 300, net.minecraft.entity.decoration.ItemFrameEntity.class);
        if (i == TICKS - 1) dumpMaps(c);
    }
}
