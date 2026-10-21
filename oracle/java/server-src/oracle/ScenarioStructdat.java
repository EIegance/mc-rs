package oracle;

import java.io.File;
import java.io.FileInputStream;
import java.util.Arrays;

import net.minecraft.world.gen.structure.StructureFeature;
import net.minecraft.world.gen.structure.StructureStart;

/**
 * Variant "structdat" (STRUCTDAT: the structure features' saved data, {@code data/<Name>.dat}, written by
 * {@code StructureFeature.saveStructure} and read back by {@code loadSavedData}). View distance 3. The operator (console
 * {@code op probe}) is a creative flier on seed 3 (the nearest villages and mineshafts are made and populated while the spawn
 * area is prepared; a stronghold start is 35 and 52 chunks away, a temple 30 chunks west).
 * <ul>
 * <li>28 / 30: two empty maps used in the air; {@code idc} (29, 33) is idcounts.dat at that moment, before any save.</li>
 * <li>60: {@code SavedDataStorage.save()}: the features of the spawn area are written (mineshaft, village).</li>
 * <li>70: /tp 11 chunks south of a temple start (the start is made, 8 chunks from the generated ring, not populated); 125: the same
 * for a stronghold start.</li>
 * <li>180: save; then the features forget what they hold (the {@code structures} map is cleared, {@code savedData} and the storage's
 * cache entry are dropped) and read their files at once ({@code isInside}): the original has to rebuild every start, with its
 * pieces, from the file. {@code sstarts} lists the starts of each feature in the map's order.</li>
 * <li>190: /tp to the temple start, 250 to the stronghold start: they are populated from the pieces that were read back.</li>
 * <li>310: save and the same reload; 360: the last save.</li>
 * </ul>
 * Records: the stage's, {@code console}, {@code viewdist}, {@code sdirty i:tick z:mineshaft z:village z:stronghold z:temple} (the
 * features' {@code savedData.isDirty()} before a save), {@code sfile i:tick <Name> x:<the file's bytes (gzip)>}, {@code snames
 * i:tick <names>*} (the data folder), {@code idc i:tick x:<idcounts.dat>}, {@code sstarts i:tick <Name> (i:chunkX i:chunkZ)*} (after a reload).
 */
final class ScenarioStructdat extends CmdBase {
    static final int TICKS = 380;
    static final String[] NAMES = {"Mineshaft", "Village", "Stronghold", "Temple"};
    static final String[] FIELDS = {"mineshaft", "village", "stronghold", "temple"};

    // the spawn is at the origin; chunk (-30, 9) holds a temple start, (52, 27) a stronghold start
    static final int[][] TP = {
        {70, -472, 328},   // 11 chunks south of the temple start
        {125, 840, 264},   // 11 chunks north of the stronghold start
        {190, -472, 152},  // on the temple start
        {250, 834, 434},   // on the stronghold start
    };

    StructureFeature[] features(Ctx c) throws Exception {
        Object gen = Names.field(net.minecraft.server.world.chunk.ServerChunkCache.class, "generator").get(c.world.getChunkSource());
        StructureFeature[] f = new StructureFeature[4];
        for (int k = 0; k < 4; k++) f[k] = (StructureFeature) Names.field(gen.getClass(), FIELDS[k]).get(gen);
        return f;
    }

    @SuppressWarnings("unchecked")
    static java.util.Map<Long, StructureStart> structures(StructureFeature f) throws Exception {
        return (java.util.Map<Long, StructureStart>) Names.field(StructureFeature.class, "structures").get(f);
    }

    static byte[] readAll(File file) throws Exception {
        FileInputStream in = new FileInputStream(file);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        for (int r; (r = in.read(buf)) > 0; ) bo.write(buf, 0, r);
        in.close();
        return bo.toByteArray();
    }

    void saveData(Ctx c) throws Exception {
        StructureFeature[] f = features(c);
        StringBuilder sb = new StringBuilder("sdirty i:" + c.i);
        for (int k = 0; k < 4; k++) {
            Object d = Names.field(StructureFeature.class, "savedData").get(f[k]);
            sb.append(" z:").append(d != null && ((net.minecraft.world.saveddata.SavedData) d).isDirty() ? 1 : 0);
        }
        c.lines.add(sb.toString());
        c.world.savedDataStorage.save();
        File dir = new File("world/data");
        String[] names = dir.list();
        Arrays.sort(names);
        StringBuilder nm = new StringBuilder("snames i:" + c.i);
        for (String n : names) nm.append(' ').append(n);
        c.lines.add(nm.toString());
        for (String n : NAMES) {
            File file = new File(dir, n + ".dat");
            if (file.exists()) c.lines.add("sfile i:" + c.i + " " + n + " " + ServerProbe.hex(readAll(file)));
        }
    }

    /** The features forget their starts and saved data; the next use reads the files. */
    @SuppressWarnings("unchecked")
    void reload(Ctx c) throws Exception {
        StructureFeature[] f = features(c);
        java.util.Map<String, Object> byId = (java.util.Map<String, Object>) Names.field(net.minecraft.world.storage.SavedDataStorage.class, "savedDataById").get(c.world.savedDataStorage);
        java.util.List<Object> all = (java.util.List<Object>) Names.field(net.minecraft.world.storage.SavedDataStorage.class, "savedData").get(c.world.savedDataStorage);
        for (int k = 0; k < 4; k++) {
            Object d = Names.field(StructureFeature.class, "savedData").get(f[k]);
            if (d != null) {
                all.remove(byId.remove(NAMES[k]));
            }
            Names.field(StructureFeature.class, "savedData").set(f[k], null);
            structures(f[k]).clear();
        }
        for (int k = 0; k < 4; k++) {
            f[k].isInside(0, 0, 0);
            StringBuilder sb = new StringBuilder("sstarts i:" + c.i + " " + NAMES[k]);
            for (StructureStart s : structures(f[k]).values()) sb.append(" i:").append(s.getChunkX()).append(" i:").append(s.getChunkZ());
            c.lines.add(sb.toString());
        }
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
        // two empty maps used in the air: `SavedDataStorage.getNextCount("map")` writes idcounts.dat at once (not at the next save)
        if (i == 24) give(c, 0, 395, 3, 0);
        if (i == 26) selectSlot(c, 0);
        if (i == 28) PotionUtil.use(c, 395, 3, 0);
        if (i == 30) PotionUtil.use(c, 395, 2, 0);
        if (i == 29 || i == 33) {
            File idc = new File("world/data/idcounts.dat");
            c.lines.add("idc i:" + i + " " + (idc.exists() ? ServerProbe.hex(readAll(idc)) : "x:"));
        }
        for (int[] t : TP) {
            chat(c, t[0], "/tp probe " + t[1] + " 170 " + t[2]);
            if (i == t[0] + 3) confirm(c);
        }
        if (i == 60 || i == 180 || i == 310 || i == 360) saveData(c);
        if (i == 180 || i == 310) reload(c);
    }
}
