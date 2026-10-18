package oracle;

/**
 * Variant "tpack" (S4, suite worldtpack with {@code texture-pack=http://127.0.0.1/pack.zip}): {@code PlayerManager.onLogin} offers the pack
 * ({@code ServerPlayerEntity.sendResourcePack(url, 16)}: a {@code MC|TPack} custom payload, the url, a NUL and the resolution) after the first
 * world time packet; both players' logins carry it. The url the server holds is recorded as {@code tpack u:<UTF-16 hex>} (the Rust test sets it
 * before the first login). Both players stand.
 */
final class ScenarioTpack extends CmdBase {
    void before(Ctx c) throws Exception {
        start(c);
        if (c.i == 1) {
            String url = c.server.getResourcePackUrl();
            StringBuilder u = new StringBuilder("u:");
            for (int k = 0; k < url.length(); k++) u.append(String.format("%04x", (int) url.charAt(k)));
            c.lines.add("tpack " + u);
        }
    }
}
