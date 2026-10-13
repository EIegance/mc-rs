package oracle;

import net.minecraft.entity.decoration.DecorationEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "maps" (D167): maps. A flat stone strip is cut into the terrain east of the player (blocks set with flags 2,
 * recorded as {@code wfill}), a wall at its side. The player right-clicks an empty map in the air (a new map_0 centred on a
 * multiple of 128 around him: the filled map goes to the first free slot, one empty map is left), holds it selected for 140
 * ticks (the map is painted a few columns each tick from the loaded chunks around him, the changed columns stream to him
 * one a tick: the scale, the decorations - his marker, the colours), hangs an item frame on the wall and puts the map in it
 * (the frame sends the map's update to every player each 10 ticks, with its own marker), makes a second map from the other
 * empty map, and walks along the strip holding it (his marker moves, the colours change where the terrain differs). A second
 * player joins at 40 and is a holder of the framed map. Both maps' save data ({@code mapnbt i:id x:bytes}) are recorded at the
 * end. Gives are recorded as {@code give}, blocks as {@code wfill}.
 */
final class ScenarioMaps extends Scenario {
    int px, py, pz;
    double wx, wz;
    int frame = -1;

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

    void dump(Ctx c, int id) throws Exception {
        net.minecraft.world.map.SavedMapData d = net.minecraft.item.Item.FILLED_MAP.getSavedMapData(new ItemStack(net.minecraft.item.Item.FILLED_MAP, 1, id), c.world);
        net.minecraft.nbt.NbtCompound n = new net.minecraft.nbt.NbtCompound();
        d.writeNbt(n);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        c.lines.add("mapnbt i:" + id + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i >= 170 && i < 270) {
            // the walk: 0.2 blocks a tick along the strip
            wx += 0.2;
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(wx, c.p.y, c.p.y + 1.62, wz, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            wx = c.p.x;
            wz = c.p.z;
            PotionUtil.fill(c, px - 2, py, pz - 1, px + 30, py + 3, pz + 3, 0, 0);
            PotionUtil.fill(c, px - 2, py - 1, pz - 1, px + 30, py - 1, pz + 3, 1, 0);
            PotionUtil.fill(c, px + 2, py, pz + 3, px + 2, py + 2, pz + 3, 1, 0);
        }
        if (i == 4) {
            PotionUtil.give(c, 0, 395, 2, 0);
            PotionUtil.give(c, 2, 389, 1, 0);
        }
        if (i == 6) selectSlot(c, 0);
        if (i == 8) PotionUtil.use(c, 395, 2, 0);
        if (i == 12) selectSlot(c, 1);
        // the item frame on the wall's north face, the map into it
        if (i == 148) selectSlot(c, 2);
        if (i == 150) useOn(c, 2, px + 2, py + 1, pz + 3, 2);
        if (i == 152) selectSlot(c, 1);
        if (i == 154) {
            frame = find(c, px + 2, py + 1, pz + 3);
            if (frame < 0) throw new IllegalStateException("no frame");
            interact(c, frame, 0);
        }
        // the second map from the other empty map
        if (i == 158) selectSlot(c, 0);
        if (i == 160) PotionUtil.use(c, 395, 1, 0);
        if (i == 299) {
            dump(c, 0);
            dump(c, 1);
        }
    }
}
