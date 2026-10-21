package oracle;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.Writer;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.math.BigInteger;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

import net.minecraft.stat.Stat;
import net.minecraft.stat.Stats;

/**
 * Suite "statsfile" (COV3e; client jar: {@code PlayerStats} is a client class, reached by reflection so that the server-jar probe build
 * still compiles this file). The statistics file the client keeps ({@code stats_<user>_unsent.dat}): {@code PlayerStats.deserialize}
 * over a table of file texts (the lines joined, as {@code StatsSyncer.loadStats} reads them) and {@code PlayerStats.serialize} of a few
 * maps. Records:
 * <pre>
 * sfuuid x:&lt;achievement/map.txt&gt;                               the uuid text of the checksum
 * sfcase i:n x:&lt;file text, UTF-8&gt;                            then one of
 *   sfmap i:n i:count (i:id i:value){count}                       the map (sorted by id) deserialize returned
 *   sfnull i:n                                                    null
 *   sfthrow i:n                                                   an exception left deserialize
 *   sfreg i:n (i:id z:registered){4}                              whether Stats.byKey(id) exists afterwards (UnknownStat.register)
 * sfser i:n i:player(0|1) x:name x:session i:count (i:id i:value){count} x:text      serialize
 * </pre>
 */
public final class StatsfileProbe {
    static Class<?> playerStats;
    static Method deserialize, serialize;
    static final int[] CANDIDATES = {31337, 4242, 7777, 99999999};

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable t) {
            t.printStackTrace();
            System.exit(1);
        }
    }

    /** The official name of a named class, from the mapping file (the probe jar is remapped, strings are not). */
    static String official(String named) throws Exception {
        String path = System.getProperty("oracle.mappings");
        if (path == null) return named;
        try (BufferedReader r = new BufferedReader(new InputStreamReader(new FileInputStream(path), "UTF-8"))) {
            String[] header = r.readLine().split("\t");
            int off = Arrays.asList(header).indexOf("official") - 3;
            int nam = Arrays.asList(header).indexOf("named") - 3;
            for (String line; (line = r.readLine()) != null; ) {
                String[] p = line.split("\t", -1);
                if (p[0].equals("c") && p[1 + nam].equals(named.replace('.', '/'))) return p[1 + off].replace('/', '.');
            }
        }
        throw new IllegalStateException("no mapping for " + named);
    }

    static String hex(String s) throws Exception {
        return ServerProbe.hex(s.getBytes("UTF-8"));
    }

    /** {@code new MD5MessageDigest("local").digest(sums)}. */
    static String ck(String sums) throws Exception {
        String s = "local" + sums;
        MessageDigest md = MessageDigest.getInstance("MD5");
        md.update(s.getBytes(), 0, s.length());
        return new BigInteger(1, md.digest()).toString(16);
    }

    static Method byKeyMethod;

    /** {@code Stats.byKey(id)} (the server jar's Stats has no such method: reached by reflection, run against the client jar). */
    static Stat byKey(int id) throws Exception {
        if (byKeyMethod == null) byKeyMethod = Names.method(Stats.class, "byKey", int.class);
        return (Stat) byKeyMethod.invoke(null, id);
    }

    static String uuid(int id) throws Exception {
        Stat s = byKey(id);
        return s == null ? "null" : s.uuid;
    }

    /** serialize(...) of a map (single line). */
    @SuppressWarnings("unchecked")
    static String ser(String name, String session, int... idValues) throws Exception {
        Map<Stat, Integer> m = new HashMap<Stat, Integer>();
        for (int k = 0; k < idValues.length; k += 2) m.put(byKey(idValues[k]), idValues[k + 1]);
        return (String) serialize.invoke(null, name, session, m);
    }

    static String oneLine(String s) {
        return s.replace("\r", "").replace("\n", "");
    }

    /** A file with one entry {@code "<key>":<value>} whose checksum is that of (id, sum). */
    static String file(String key, String value, int id, String sumValue) throws Exception {
        return "{\"stats-change\":[{\"" + key + "\":" + value + "}],\"checksum\":\"" + ck(uuid(id) + "," + sumValue + ",") + "\"}";
    }

    static int n = 0;
    static Writer out;

    @SuppressWarnings("unchecked")
    static void deser(String text) throws Exception {
        int k = n++;
        out.write("sfcase i:" + k + " " + hex(text) + "\n");
        Object r;
        try {
            r = deserialize.invoke(null, text);
        } catch (InvocationTargetException e) {
            out.write("sfthrow i:" + k + "\n");
            reg(k);
            return;
        }
        if (r == null) {
            out.write("sfnull i:" + k + "\n");
        } else {
            TreeMap<Integer, Integer> sorted = new TreeMap<Integer, Integer>();
            for (Map.Entry<Stat, Integer> e : ((Map<Stat, Integer>) r).entrySet()) sorted.put(e.getKey().id, e.getValue());
            StringBuilder sb = new StringBuilder("sfmap i:" + k + " i:" + sorted.size());
            for (Map.Entry<Integer, Integer> e : sorted.entrySet()) sb.append(" i:").append(e.getKey()).append(" i:").append(e.getValue());
            out.write(sb + "\n");
        }
        reg(k);
    }

    static void reg(int k) throws Exception {
        StringBuilder sb = new StringBuilder("sfreg i:" + k);
        for (int id : CANDIDATES) sb.append(" i:").append(id).append(" z:").append(byKey(id) != null ? 1 : 0);
        out.write(sb + "\n");
    }

    static void serCase(String name, String session, int... idValues) throws Exception {
        int k = n++;
        StringBuilder sb = new StringBuilder("sfser i:" + k + " i:" + (name == null ? 0 : 1) + " " + hex(name == null ? "" : name) + " " + hex(session) + " i:" + idValues.length / 2);
        for (int v : idValues) sb.append(" i:").append(v);
        sb.append(' ').append(hex(ser(name, session, idValues)));
        out.write(sb + "\n");
    }

    private static void run(String[] args) throws Exception {
        File golden = new File(args[0]).getAbsoluteFile();
        Stats.init();
        playerStats = Class.forName(official("net.minecraft.stat.PlayerStats"));
        deserialize = Names.method(playerStats, "deserialize", String.class);
        serialize = Names.method(playerStats, "serialize", String.class, String.class, Map.class);
        out = ServerProbe.openGolden(golden);
        try {
            InputStream in = Stats.class.getResourceAsStream("/achievement/map.txt");
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            byte[] buf = new byte[4096];
            for (int r; (r = in.read(buf)) > 0; ) bo.write(buf, 0, r);
            out.write("sfuuid " + ServerProbe.hex(bo.toByteArray()) + "\n");

            String b1 = oneLine(ser("Steve", "local", 1000, 3));
            String b3 = oneLine(ser("Steve", "local", 1000, 3, 5242880, 1));
            String b0 = oneLine(ser("Steve", "local"));
            List<String> cases = new ArrayList<String>();
            cases.add(b1);
            cases.add(b3);
            cases.add(b0);
            cases.add(oneLine(ser(null, "local", 1000, 3)));
            // escapes that decode to the same text
            cases.add(b1.replace("\"1000\"", "\"\\u0031000\""));
            cases.add(b1.replace("\"stats-change\"", "\"stats\\u002Dchange\""));
            cases.add(b1.replace("\"stats-change\"", "\"stats\\u002dchange\""));
            cases.add(b1.replace("\"checksum\"", "\"check\\u0073um\""));
            cases.add(b1.replace("\"1000\"", "\"1\\/000\""));
            cases.add(b1.replace("\"1000\":3", "\"1000\":\"3\""));
            cases.add(b1.replace("\"Steve\"", "\"A\\\"\\\\\\/\\b\\f\\n\\r\\t\\u00e9\\ud83d\\ude00B\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u00E9\\uD83D\\uDE00\""));
            cases.add(b1.replace("\"Steve\"", "\"\u00e9\u20ac\""));
            // escapes that are wrong
            cases.add(b1.replace("\"Steve\"", "\"\\x\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u12\""));
            cases.add(b1.replace("\"Steve\"", "\"\\uZZZZ\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u00zz\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u+041\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u-041\""));
            cases.add(b1.replace("\"Steve\"", "\"\\ud800\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u0000\""));
            cases.add(b1.replace("\"Steve\"", "\"a\tb\""));
            cases.add(b1.replace("\"Steve\"", "\"a\u0001b\""));
            cases.add(b1.replace("\"Steve\"", "\"abc"));
            cases.add(b1.replace("\"Steve\"", "\"abc\\"));
            cases.add(b1.replace("\"Steve\"", "'Steve'"));
            // numbers (the checksum is that of the value the author expects)
            cases.add(file("1000", "3", 1000, "3"));
            cases.add(file("1000", "03", 1000, "3"));
            cases.add(file("1000", "3.0", 1000, "3"));
            cases.add(file("1000", "3.5", 1000, "3"));
            cases.add(file("1000", "-3", 1000, "-3"));
            cases.add(file("1000", "+3", 1000, "3"));
            cases.add(file("1000", "3e0", 1000, "3"));
            cases.add(file("1000", "3E+0", 1000, "3"));
            cases.add(file("1000", ".5", 1000, "5"));
            cases.add(file("1000", "0x10", 1000, "16"));
            cases.add(file("1000", "2147483647", 1000, "2147483647"));
            cases.add(file("1000", "2147483648", 1000, "2147483648"));
            cases.add(file("1000", "-2147483648", 1000, "-2147483648"));
            cases.add(file("1000", "-0", 1000, "0"));
            cases.add(file("1000", "0", 1000, "0"));
            cases.add(file("1000", "true", 1000, "true"));
            cases.add(file("1000", "null", 1000, "null"));
            cases.add(file("1000", "[3]", 1000, "3"));
            cases.add(file("1000", "{\"a\":1}", 1000, "1"));
            cases.add(file("1000", "\"3\"", 1000, "3"));
            cases.add(file("1000", "\"+3\"", 1000, "3"));
            cases.add(file("1000", "\" 3\"", 1000, "3"));
            cases.add(file("1000", "\"3 \"", 1000, "3"));
            cases.add(file("1000", "\"\\u0033\"", 1000, "3"));
            cases.add(file("1000", "\"\\u0663\"", 1000, "3"));
            cases.add(file("1000", "\"\u0663\"", 1000, "3"));
            cases.add(file("1000", "\"\"", 1000, "0"));
            cases.add(file("1000", "3 ", 1000, "3"));
            cases.add(file("1000", " 3", 1000, "3"));
            // keys
            cases.add(file("1e3", "3", 1000, "3"));
            cases.add(file(" 1000", "3", 1000, "3"));
            cases.add(file("+1000", "3", 1000, "3"));
            cases.add(file("-1000", "3", -1000, "3"));
            cases.add(file("01000", "3", 1000, "3"));
            cases.add(file("0x3e8", "3", 1000, "3"));
            cases.add(file("\\u0661000", "3", 1000, "3"));
            cases.add(file("1000.0", "3", 1000, "3"));
            cases.add(file("", "3", 1000, "3"));
            cases.add(file("2147483648", "3", 1000, "3"));
            // unknown statistics (UnknownStat.register) and the shape of the document
            cases.add(file("31337", "5", 31337, "5"));
            cases.add(file("4242", "-7", 4242, "-7"));
            cases.add("{\"stats-change\":[{\"31337\":5},{\"1000\":3}],\"checksum\":\"" + ck("null,5," + uuid(1000) + ",3,") + "\"}");
            cases.add("{\"stats-change\":[{\"1000\":3},{\"7777\":5}],\"checksum\":\"" + ck(uuid(1000) + ",3,null,5,") + "\"}");
            cases.add("{\"stats-change\":[],\"checksum\":\"" + ck("") + "\"}");
            cases.add("{\"stats-change\":[{}],\"checksum\":\"" + ck("") + "\"}");
            cases.add("{\"stats-change\":[{\"1000\":3,\"2000\":4}],\"checksum\":\"" + ck(uuid(1000) + ",3,") + "\"}");
            cases.add("{\"stats-change\":[{\"2000\":4,\"1000\":3}],\"checksum\":\"" + ck(uuid(2000) + ",4,") + "\"}");
            cases.add("{\"stats-change\":[{\"1000\":3,\"1000\":4}],\"checksum\":\"" + ck(uuid(1000) + ",3,") + "\"}");
            cases.add("{\"stats-change\":[{\"1000\":3,\"1000\":4}],\"checksum\":\"" + ck(uuid(1000) + ",4,") + "\"}");
            cases.add("{\"stats-change\":[{\"1000\":3},{\"1000\":4}],\"checksum\":\"" + ck(uuid(1000) + ",3," + uuid(1000) + ",4,") + "\"}");
            cases.add("{\"stats-change\":[{\"1000\":3}],\"stats-change\":[{\"1000\":4}],\"checksum\":\"" + ck(uuid(1000) + ",3,") + "\"}");
            cases.add("{\"stats-change\":[{\"1000\":3}],\"stats-change\":[{\"1000\":4}],\"checksum\":\"" + ck(uuid(1000) + ",4,") + "\"}");
            cases.add("{\"stats-change\":[{\"1000\":3}],\"checksum\":\"" + ck(uuid(1000) + ",3,") + "\",\"checksum\":\"x\"}");
            cases.add("{\"stats-change\":[{\"1000\":3}],\"checksum\":\"x\",\"checksum\":\"" + ck(uuid(1000) + ",3,") + "\"}");
            cases.add("{\"stats-change\":1,\"checksum\":\"x\"}");
            cases.add("{\"stats-change\":{},\"checksum\":\"x\"}");
            cases.add("{\"stats-change\":null,\"checksum\":\"x\"}");
            cases.add("{\"stats-change\":\"x\",\"checksum\":\"x\"}");
            cases.add("{\"stats-change\":[1],\"checksum\":\"x\"}");
            cases.add("{\"stats-change\":[[]],\"checksum\":\"x\"}");
            cases.add("{\"stats-change\":[null],\"checksum\":\"x\"}");
            cases.add("{\"stats-change\":[{\"1000\":3}]}");
            cases.add("{\"checksum\":\"x\"}");
            cases.add("{\"stats-change\":[{\"1000\":3}],\"checksum\":5}");
            cases.add("{\"stats-change\":[{\"1000\":3}],\"checksum\":null}");
            cases.add("{\"stats-change\":[{\"1000\":3}],\"checksum\":[]}");
            cases.add(b1.toUpperCase());
            cases.add(b1.replace("\"checksum\":\"", "\"checksum\":\"0"));
            cases.add(b1.replace("\"checksum\":\"", "\"checksum\":\" "));
            cases.add("{}");
            cases.add("[]");
            cases.add("");
            cases.add("   ");
            cases.add("null");
            cases.add("3");
            cases.add("\"x\"");
            cases.add("{");
            cases.add("{\"stats-change\":[");
            cases.add("{\"stats-change\":[{\"1000\":3}");
            // syntax quirks around a valid document
            cases.add(" " + b1 + " ");
            cases.add("\t" + b1);
            cases.add("\u00a0" + b1);
            cases.add("\u000b" + b1);
            cases.add("\ufeff" + b1);
            cases.add(b1 + "x");
            cases.add(b1 + "{}");
            cases.add(b1 + " ");
            cases.add(b1.replace("[{", "[ { ").replace("}]", " } ]"));
            cases.add(b1.replace(":3}", ":3},"));
            cases.add(b1.replace("[{\"1000\":3}]", "[{\"1000\":3},]"));
            cases.add(b1.replace("\"stats-change\":", "/* c */\"stats-change\":"));
            cases.add(b1.replace("\"stats-change\":", "// c\"stats-change\":"));
            cases.add(b1.replace("\"stats-change\"", "stats-change"));
            cases.add(b1.replace("\"stats-change\"", "'stats-change'"));
            cases.add(b1.replace("{\"1000\"", "{1000"));
            cases.add(b1.replace("\"checksum\":", "\"checksum\" :"));
            cases.add(b1.replace("\"checksum\":", "\"checksum\"\n:"));
            cases.add(b1.replace("\"checksum\":", "\"checksum\"::"));
            cases.add(b1.replace("\"Steve\"", "NaN"));
            cases.add(b1.replace("\"Steve\"", "Infinity"));
            cases.add(b1.replace("\"Steve\"", "tru"));
            cases.add(b1.replace("\"Steve\"", "True"));
            cases.add(b1.replace("\"Steve\"", "-"));
            cases.add(b1.replace("\"Steve\"", "1e"));
            cases.add(b1.replace("\"Steve\"", "01"));
            cases.add(b1.replace("\"Steve\"", "1.e3"));
            cases.add(b1.replace("\"Steve\"", "[1,2,{\"a\":[]}]"));
            cases.add(b1.replace("\"Steve\"", "[1,,2]"));
            cases.add(b1.replace("\"Steve\"", "{,}"));
            cases.add(b1.replace("\"Steve\"", "{\"a\":1,}"));
            cases.add(b1.replace("\"Steve\"", "{\"a\" 1}"));
            cases.add(b1.replace("\"Steve\"", "{\"a\":}"));
            cases.add(b1.replace("\"Steve\"", "{1:2}"));
            // digits of other scripts (Character.digit), in values, keys and escapes
            cases.add(file("1000", "\"\\uff13\"", 1000, "3"));
            cases.add(file("1000", "\"\\u0969\"", 1000, "3"));
            cases.add(file("1000", "\"\\u07c3\"", 1000, "3"));
            cases.add(file("1000", "\"\\u0033\\u0033\"", 1000, "33"));
            cases.add(file("1000", "\"-\\u0663\"", 1000, "-3"));
            cases.add(file("\\uff11000", "3", 1000, "3"));
            cases.add(file("1000", "\"\\u2169\"", 1000, "10"));
            cases.add(b1.replace("\"Steve\"", "\"\\u\uff21\uff22\uff23\uff24\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u\uff10\uff10\uff14\uff11\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u\u0660\u0660\u0664\u0661\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u 041\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u004\""));
            cases.add(b1.replace("\"Steve\"", "\"\\u00411\""));
            // which entry of an object is "the first" (a HashMap's, copied into another): 1 candidate in N is the one the checksum is for
            for (int n : new int[]{2, 3, 5, 13, 14, 20}) {
                for (int k = 0; k < n; k++) {
                    StringBuilder sb = new StringBuilder("{\"stats-change\":[{");
                    for (int j = 0; j < n; j++) {
                        if (j > 0) sb.append(',');
                        sb.append('"').append(100 + j * 7).append("\":7");
                    }
                    sb.append("}],\"checksum\":\"").append(ck(uuid(100 + k * 7) + ",7,")).append("\"}");
                    cases.add(sb.toString());
                }
            }
            cases.add("{\"stats-change\":[{\"1000\":3,\"2000\":4,\"1000\":5}],\"checksum\":\"" + ck(uuid(1000) + ",5,") + "\"}");
            cases.add("{\"stats-change\":[{\"1000\":3,\"2000\":4,\"1000\":5}],\"checksum\":\"" + ck(uuid(2000) + ",4,") + "\"}");
            for (String c : cases) deser(c);

            // serialize
            serCase("Steve", "local");
            serCase("Steve", "local", 1000, 3);
            serCase("Steve", "local", 1000, -3);
            serCase("Steve", "local", 5242880, 1);
            serCase("Steve", "local", 2000, 2147483647);
            serCase("Zo\u00eb \"q\"", "local", 1000, 3);
            serCase("Steve", "other", 1000, 3);
            serCase(null, "local", 1000, 3);
            serCase("", "", 1000, 3);
        } finally {
            out.close();
        }
    }
}
