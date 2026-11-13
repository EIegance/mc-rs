package oracle;

import java.io.DataOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.util.zip.GZIPOutputStream;

/**
 * Main class of the suites whose server STARTS while it rains (variant "weatherboot"): writes {@code world/level.dat} of a fresh
 * seed-3 default world with {@code raining = 1} (rain time 100000, no thunder) before {@link ServerProbe} creates the server, which
 * then builds the Nether and the End (their {@code World.initWeather} reads the overworld's data) with the rain on. Plain Java: nothing
 * of the game is touched before {@link ServerProbe#main} (its static-initialisation order is part of the goldens).
 */
public final class WeatherBoot {
    private WeatherBoot() {}

    static void tag(DataOutputStream o, int type, String name) throws Exception {
        o.writeByte(type);
        o.writeUTF(name);
    }

    static void putLong(DataOutputStream o, String n, long v) throws Exception {
        tag(o, 4, n);
        o.writeLong(v);
    }

    static void putInt(DataOutputStream o, String n, int v) throws Exception {
        tag(o, 3, n);
        o.writeInt(v);
    }

    static void putByte(DataOutputStream o, String n, int v) throws Exception {
        tag(o, 1, n);
        o.writeByte(v);
    }

    static void putString(DataOutputStream o, String n, String v) throws Exception {
        tag(o, 8, n);
        o.writeUTF(v);
    }

    public static void main(String[] args) throws Exception {
        File dir = new File("world");
        dir.mkdirs();
        try (DataOutputStream o = new DataOutputStream(new GZIPOutputStream(new FileOutputStream(new File(dir, "level.dat"))))) {
            tag(o, 10, "");
            tag(o, 10, "Data");
            putLong(o, "RandomSeed", 3L);
            putString(o, "generatorName", "default");
            putInt(o, "generatorVersion", 1);
            putString(o, "generatorOptions", "");
            putInt(o, "GameType", 0);
            putByte(o, "MapFeatures", 1);
            putInt(o, "SpawnX", 0);
            putInt(o, "SpawnY", 64);
            putInt(o, "SpawnZ", 0);
            putLong(o, "Time", 0L);
            putLong(o, "DayTime", 0L);
            putLong(o, "SizeOnDisk", 0L);
            putLong(o, "LastPlayed", 0L);
            putString(o, "LevelName", "world");
            putInt(o, "version", 19133);
            putInt(o, "rainTime", 100000);
            putByte(o, "raining", 1);
            putInt(o, "thunderTime", 100000);
            putByte(o, "thundering", 0);
            putByte(o, "hardcore", 0);
            putByte(o, "allowCommands", 0);
            putByte(o, "initialized", 0);
            o.writeByte(0); // end of Data
            o.writeByte(0); // end of root
        }
        // writing the file took two identity hashes off the main thread's stream (ServerProbe's D220 alignment check); the Rust side does
        // not need the alignment: the identity orders the goldens record (ticking chunks, spawner maps) are what it replays
        System.setProperty("oracle.noalign", "1");
        ServerProbe.main(args);
    }
}
