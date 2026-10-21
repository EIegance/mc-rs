package oracle;

import java.io.File;
import java.io.FileInputStream;
import java.util.Arrays;
import java.util.zip.GZIPInputStream;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.BlockPos;
import net.minecraft.world.map.SavedMapData;

/**
 * Variant "cov3e" (COV3e: saved data of maps, markers of a map's holder far from the map, an eye of ender thrown inside a stronghold's
 * start chunk). View distance 3. The operator (console {@code op probe}) is a creative flier.
 * <ul>
 * <li>28 / 30: two empty maps used in the air at the spawn (a scale 0 map of 128 x 128 blocks around it: {@code map_0}, {@code map_1}),
 * the first one held selected and painted.</li>
 * <li>60: {@code SavedDataStorage.save()} (what {@code save-all} does for the data files): the dirty maps are written to
 * {@code world/data/map_N.dat} (gzip, {@code {data: ...}}); the id counter was written to {@code idcounts.dat} when the maps were made.
 * Recorded: {@code mapdirty} before, {@code dfile} (the file, gunzipped for a map) after, {@code dnames} (every file of the folder).</li>
 * <li>70 to 245 (every 35 ticks): the operator teleports (/tp) while holding the map to places 100 to 300 blocks off the map's centre, on
 * one axis and on both (the marker is clamped to the border of the map and drawn as the far marker, type 6: {@code addDecoration}'s
 * second branch, in every corner), 400 blocks east (beyond 320 pixels: the marker is removed) and back to the middle (the marker is
 * back).</li>
 * <li>205 / 290 / 400: more saves (a map painted since is dirty again).</li>
 * <li>292: the nearest stronghold's position ({@code strong}); 295: teleport to it; 331: the nearest stronghold again ({@code strong2});
 * 332 and 360: an eye of ender thrown in the air there: the start of the stronghold is in the chunk the player stands in
 * ({@code findNearestPosition} takes its first piece's centre).</li>
 * </ul>
 * Records: the stage's, {@code console}, {@code viewdist}, {@code mapinfo i:id i:cx i:cz i:scale}, {@code mapdirty i:tick (i:id z:dirty)*},
 * {@code mapdirty2} (after the save), {@code dfile &lt;name&gt; i:tick x:bytes}, {@code dnames i:tick &lt;names&gt;*}, {@code strong i:x i:y i:z}.
 */
final class ScenarioCov3e extends CmdBase {
    static final int TICKS = 440;
    int mapA = -1;
    int[] tx = new int[6], tz = new int[6];
    int cx, cz;
    int sx, sz;

    int slotOfMap(Ctx c, int after) {
        for (int k = after + 1; k < 36; k++) {
            ItemStack s = c.p.inventory.items[k];
            if (s != null && s.id == 358) return k;
        }
        throw new IllegalStateException("no filled map");
    }

    SavedMapData map(Ctx c, int id) throws Exception {
        return (SavedMapData) c.world.loadSavedData(SavedMapData.class, "map_" + id);
    }

    static byte[] readAll(java.io.InputStream in) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        for (int r; (r = in.read(buf)) > 0; ) bo.write(buf, 0, r);
        in.close();
        return bo.toByteArray();
    }

    /** {@code SavedDataStorage.save()} and what it left in the data folder. */
    void saveData(Ctx c) throws Exception {
        StringBuilder sb = new StringBuilder("mapdirty i:" + c.i);
        for (int id = 0; id < 4; id++) {
            SavedMapData d = map(c, id);
            if (d != null) sb.append(" i:").append(id).append(" z:").append(d.isDirty() ? 1 : 0);
        }
        c.lines.add(sb.toString());
        c.world.savedDataStorage.save();
        File dir = new File("world/data");
        String[] names = dir.list();
        Arrays.sort(names);
        StringBuilder nm = new StringBuilder("dnames i:" + c.i);
        for (String n : names) {
            nm.append(' ').append(n);
            if (n.startsWith("map_") && n.endsWith(".dat")) {
                c.lines.add("dfile " + n + " i:" + c.i + " " + ServerProbe.hex(readAll(new GZIPInputStream(new FileInputStream(new File(dir, n))))));
            } else if (n.equals("idcounts.dat")) {
                c.lines.add("dfile " + n + " i:" + c.i + " " + ServerProbe.hex(readAll(new FileInputStream(new File(dir, n)))));
            }
        }
        c.lines.add(nm.toString());
        sb = new StringBuilder("mapdirty2 i:" + c.i);
        for (int id = 0; id < 4; id++) {
            SavedMapData d = map(c, id);
            if (d != null) sb.append(" i:").append(id).append(" z:").append(d.isDirty() ? 1 : 0);
        }
        c.lines.add(sb.toString());
    }

    static final String[] NAMES = {"Mineshaft", "Village", "Stronghold", "Temple"};
    static final String[] FIELDS = {"mineshaft", "village", "stronghold", "temple"};

    /** The features forget their starts and saved data (as ScenarioStructdat does); the next use reads the files: a reloaded stronghold start has no portal room. */
    @SuppressWarnings("unchecked")
    void reloadFeatures(Ctx c) throws Exception {
        Object gen = Names.field(net.minecraft.server.world.chunk.ServerChunkCache.class, "generator").get(c.world.getChunkSource());
        java.util.Map<String, Object> byId = (java.util.Map<String, Object>) Names.field(net.minecraft.world.storage.SavedDataStorage.class, "savedDataById").get(c.world.savedDataStorage);
        java.util.List<Object> all = (java.util.List<Object>) Names.field(net.minecraft.world.storage.SavedDataStorage.class, "savedData").get(c.world.savedDataStorage);
        net.minecraft.world.gen.structure.StructureFeature[] f = new net.minecraft.world.gen.structure.StructureFeature[4];
        for (int k = 0; k < 4; k++) {
            f[k] = (net.minecraft.world.gen.structure.StructureFeature) Names.field(gen.getClass(), FIELDS[k]).get(gen);
            Object d = Names.field(net.minecraft.world.gen.structure.StructureFeature.class, "savedData").get(f[k]);
            if (d != null) all.remove(byId.remove(NAMES[k]));
            Names.field(net.minecraft.world.gen.structure.StructureFeature.class, "savedData").set(f[k], null);
            ((java.util.Map<Long, net.minecraft.world.gen.structure.StructureStart>) Names.field(net.minecraft.world.gen.structure.StructureFeature.class, "structures").get(f[k])).clear();
        }
        for (int k = 0; k < 4; k++) f[k].isInside(0, 0, 0);
    }

    void confirm(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 2) c.lines.add("viewdist i:" + c.server.getPlayerManager().getChunkViewDistance());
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
        if (i == 24) {
            give(c, 0, 395, 3, 0);
            give(c, 1, 381, 4, 0);
        }
        if (i == 26) selectSlot(c, 0);
        if (i == 28) PotionUtil.use(c, 395, 3, 0);
        if (i == 30) PotionUtil.use(c, 395, 2, 0);
        if (i == 32) {
            mapA = slotOfMap(c, 1);
            selectSlot(c, mapA);
        }
        if (i == 34) {
            for (int id = 0; id < 2; id++) {
                SavedMapData d = map(c, id);
                c.lines.add("mapinfo i:" + id + " i:" + d.centerX + " i:" + d.centerZ + " i:" + d.scale);
            }
            SavedMapData d = map(c, 0);
            cx = d.centerX;
            cz = d.centerZ;
            // the map is a scale 0 map (a block a pixel, 128 blocks across): 63 to 320 blocks off its centre the marker is clamped to the
            // frame and drawn as the far marker (type 6; `addDecoration`'s second branch), farther it is removed
            tx[0] = cx + 100;  tz[0] = cz + 50;
            tx[1] = cx - 200;  tz[1] = cz - 250;
            tx[2] = cx + 150;  tz[2] = cz - 300;
            tx[3] = cx - 100;  tz[3] = cz + 200;
            tx[4] = cx + 400;  tz[4] = cz;
            tx[5] = cx + 20;   tz[5] = cz + 20;
        }
        if (i == 60) saveData(c);
        for (int k = 0; k < 6; k++) {
            int at = 70 + 35 * k;
            chat(c, at, "/tp probe " + tx[k] + " 170 " + tz[k]);
            if (i == at + 3) confirm(c);
        }
        if (i == 205 || i == 290 || i == 400) saveData(c);
        if (i == 292) {
            BlockPos p = c.world.findNearestStructure("Stronghold", (int) c.p.x, (int) c.p.y, (int) c.p.z);
            c.lines.add("strong i:" + p.x + " i:" + p.y + " i:" + p.z);
            sx = p.x;
            sz = p.z;
        }
        if (i == 401) reloadFeatures(c);
        if (i == 404) {
            BlockPos p = c.world.findNearestStructure("Stronghold", (int) c.p.x, (int) c.p.y, (int) c.p.z);
            c.lines.add("strong3 i:" + p.x + " i:" + p.y + " i:" + p.z);
        }
        if (i == 405) PotionUtil.use(c, 381, 4, 0);
        if (i == 205 || i == 292 || i == 402) {
            // every start of the stronghold feature, in the map's order, with the centre of its first piece
            Object gen = Names.field(net.minecraft.server.world.chunk.ServerChunkCache.class, "generator").get(c.world.getChunkSource());
            Object sh = Names.field(gen.getClass(), "stronghold").get(gen);
            @SuppressWarnings("unchecked")
            java.util.Map<Long, net.minecraft.world.gen.structure.StructureStart> starts = (java.util.Map<Long, net.minecraft.world.gen.structure.StructureStart>) Names.field(net.minecraft.world.gen.structure.StructureFeature.class, "structures").get(sh);
            for (net.minecraft.world.gen.structure.StructureStart s : starts.values()) {
                BlockPos q = s.getPieces().isEmpty() ? new BlockPos(0, 0, 0) : ((net.minecraft.world.gen.structure.StructurePiece) s.getPieces().get(0)).getCenterPos();
                net.minecraft.world.gen.structure.StructureBox b = s.getPieces().isEmpty() ? null : ((net.minecraft.world.gen.structure.StructurePiece) s.getPieces().get(0)).getBounds();
                c.lines.add("sstart i:" + i + " i:" + s.getChunkX() + " i:" + s.getChunkZ() + " z:" + (s.isValid() ? 1 : 0) + " i:" + q.x + " i:" + q.y + " i:" + q.z
                    + " i:" + s.getPieces().size() + " i:" + (b == null ? 0 : b.minX) + " i:" + (b == null ? 0 : b.minY) + " i:" + (b == null ? 0 : b.minZ)
                    + " i:" + (b == null ? 0 : b.maxX) + " i:" + (b == null ? 0 : b.maxY) + " i:" + (b == null ? 0 : b.maxZ));
                int pk = 0;
                for (Object o : s.getPieces()) {
                    net.minecraft.world.gen.structure.StructurePiece sp = (net.minecraft.world.gen.structure.StructurePiece) o;
                    net.minecraft.world.gen.structure.StructureBox pb = sp.getBounds();
                    c.lines.add("spiece i:" + i + " i:" + s.getChunkX() + " i:" + s.getChunkZ() + " i:" + pk++ + " " + net.minecraft.world.gen.structure.StructureManager.getId(sp)
                        + " i:" + pb.minX + " i:" + pb.minY + " i:" + pb.minZ + " i:" + pb.maxX + " i:" + pb.maxY + " i:" + pb.maxZ);
                }
            }
        }
        chat(c, 295, "/tp probe " + sx + " 170 " + sz);
        if (i == 298) confirm(c);
        if (i == 330) selectSlot(c, 1);
        if (i == 331) {
            BlockPos p = c.world.findNearestStructure("Stronghold", (int) c.p.x, (int) c.p.y, (int) c.p.z);
            c.lines.add("strong2 i:" + p.x + " i:" + p.y + " i:" + p.z);
        }
        if (i == 332) PotionUtil.use(c, 381, 4, 0);
        if (i == 360) PotionUtil.use(c, 381, 4, 0);
    }
}
