package oracle;

/**
 * Shared by the S4 scenarios: a text file of the server's work directory as the golden keeps it. The dates the server writes (a ban's start
 * and expiry, the file header's) are the wall clock's, so they are replaced by {@code DATE} before the text is recorded as
 * {@code file i:tick u:<name, UTF-16 hex> x:<ISO-8859-1 bytes, hex>}; a missing file is {@code <missing>}.
 */
final class SProbe {
    /** [`fileRecord`] of a properties file: the two comment lines {@code Properties.store} writes (one of them the date) are left out. */
    static void fileRecordNoComments(Scenario.Ctx c, String name) throws Exception {
        record(c, name, true);
    }

    static void fileRecord(Scenario.Ctx c, String name) throws Exception {
        record(c, name, false);
    }

    private static void record(Scenario.Ctx c, String name, boolean dropComments) throws Exception {
        java.io.File f = new java.io.File(name);
        String text = f.exists() ? new String(java.nio.file.Files.readAllBytes(f.toPath()), "ISO-8859-1") : "<missing>";
        if (dropComments) {
            while (text.startsWith("#")) text = text.substring(text.indexOf('\n') + 1);
        }
        text = text.replaceAll("\\d{4}-\\d{2}-\\d{2} \\d{2}:\\d{2}:\\d{2} [+-]\\d{4}", "DATE").replaceAll("# Updated .* by Minecraft", "# Updated DATE by Minecraft");
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < name.length(); k++) u.append(String.format("%04x", (int) name.charAt(k)));
        c.lines.add("file i:" + c.i + " " + u + " " + ServerProbe.hex(text.getBytes("ISO-8859-1")));
    }
}
