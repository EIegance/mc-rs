package oracle;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.security.KeyFactory;
import java.security.PublicKey;
import java.security.spec.X509EncodedKeySpec;
import java.util.List;

import javax.crypto.Cipher;
import javax.crypto.spec.IvParameterSpec;
import javax.crypto.spec.SecretKeySpec;

/**
 * A 1.6.4 client at the socket level, for the login probe (ScenarioLoginnet): it connects to the dedicated server's listener, writes the
 * packets of the login by hand (handshake 2, client reply 252, client status 205, the 1.6 ping 254, arbitrary bytes) and reads what the
 * server answers (key 253, client reply 252, disconnect 255, login 1; anything else is only named). The server's connection listener
 * is ticked by hand while the bot waits ({@code pump}); no world tick runs in between.
 *
 * <p>Every action is recorded as {@code bact <case> <kind> ...} and every answer as {@code brecv <case> <kind> ...}; the Rust test
 * replays the actions against its own listener and compares the answers. The shared secret is fixed (the bytes 0 to 15): the server
 * answers the same whatever the bytes are.
 */
final class LoginBot {
    final Scenario.Ctx c;
    final String label;
    final List<String> lines;
    Socket s;
    InputStream in;
    OutputStream out;
    Cipher enc, dec;
    final ByteArrayOutputStream pending = new ByteArrayOutputStream();
    byte[] buf = new byte[0];
    boolean eof;
    byte[] nonce;
    PublicKey pub;
    static final byte[] SECRET = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15};
    /** The packets after a server packet this bot cannot parse are not read. */
    boolean lost;

    LoginBot(Scenario.Ctx c, String label, int port) throws IOException {
        this.c = c;
        this.label = label;
        this.lines = c.lines;
        s = new Socket("127.0.0.1", port);
        s.setSoTimeout(1);
        in = s.getInputStream();
        out = s.getOutputStream();
        lines.add("bact " + label + " connect");
    }

    static String hexu(String str) {
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < str.length(); k++) u.append(String.format("%04x", (int) str.charAt(k)));
        return u.toString();
    }

    /** Milliseconds a pump sleeps: 1 normally; the pings that wait for the rest of their packet run at the pace of the server's ticks. */
    int pace = 1;

    void slow(int ms) {
        lines.add("bact " + label + " slow i:" + ms);
        pace = ms;
    }

    void pump() {
        c.server.getConnection().tick();
        try {
            Thread.sleep(pace);
        } catch (InterruptedException e) {
            throw new RuntimeException(e);
        }
    }

    /** Waits (ticking the listener) until `n` bytes are buffered, the stream ends or `ms` pass. */
    boolean need(int n, long ms) {
        long end = System.currentTimeMillis() + ms;
        byte[] tmp = new byte[4096];
        while (buf.length < n && !eof) {
            pump();
            try {
                int r = in.read(tmp);
                if (r < 0) {
                    eof = true;
                } else if (r > 0) {
                    byte[] got = new byte[r];
                    System.arraycopy(tmp, 0, got, 0, r);
                    if (dec != null) got = dec.update(got);
                    byte[] nb = new byte[buf.length + got.length];
                    System.arraycopy(buf, 0, nb, 0, buf.length);
                    System.arraycopy(got, 0, nb, buf.length, got.length);
                    buf = nb;
                }
            } catch (SocketTimeoutException e) {
                // nothing yet
            } catch (IOException e) {
                eof = true;
            }
            if (System.currentTimeMillis() > end) break;
        }
        return buf.length >= n;
    }

    int pos;

    boolean avail(int n, long ms) {
        return need(pos + n, ms);
    }

    int u8() {
        return buf[pos++] & 255;
    }

    int i16() {
        int v = (short) (((buf[pos] & 255) << 8) | (buf[pos + 1] & 255));
        pos += 2;
        return v;
    }

    int i32() {
        int v = ((buf[pos] & 255) << 24) | ((buf[pos + 1] & 255) << 16) | ((buf[pos + 2] & 255) << 8) | (buf[pos + 3] & 255);
        pos += 4;
        return v;
    }

    /** A string of `len` chars (UTF-16), or null when the bytes do not come. */
    String str(long ms) {
        if (!avail(2, ms)) return null;
        int len = i16();
        if (!avail(len * 2, ms)) return null;
        StringBuilder b = new StringBuilder();
        for (int k = 0; k < len; k++) {
            b.append((char) (((buf[pos] & 255) << 8) | (buf[pos + 1] & 255)));
            pos += 2;
        }
        return b.toString();
    }

    byte[] bytes(int n, long ms) {
        if (!avail(n, ms)) return null;
        byte[] b = new byte[n];
        System.arraycopy(buf, pos, b, 0, n);
        pos += n;
        return b;
    }

    /** Drops the parsed bytes. */
    void consume() {
        byte[] nb = new byte[buf.length - pos];
        System.arraycopy(buf, pos, nb, 0, nb.length);
        buf = nb;
        pos = 0;
    }

    /** Reads one server packet within `ms` and records it as `brecv`; returns its id, -1 for none, -2 for the end of the stream. */
    int read(long ms) {
        if (lost) {
            lines.add("brecv " + label + " lost");
            return -1;
        }
        if (!avail(1, ms)) {
            int r = eof ? -2 : -1;
            lines.add("brecv " + label + (eof ? " eof" : " none"));
            return r;
        }
        int id = u8();
        switch (id) {
            case 253: {
                String sid = str(ms);
                if (sid == null || !avail(2, ms)) break;
                int kl = i16();
                byte[] key = bytes(kl, ms);
                if (key == null || !avail(2, ms)) break;
                int nl = i16();
                byte[] n = bytes(nl, ms);
                if (n == null) break;
                nonce = n;
                try {
                    pub = KeyFactory.getInstance("RSA").generatePublic(new X509EncodedKeySpec(key));
                } catch (Exception e) {
                    throw new RuntimeException(e);
                }
                lines.add("brecv " + label + " key " + hexu(sid) + " i:" + kl + " i:" + nl);
                consume();
                return id;
            }
            case 252: {
                if (!avail(2, ms)) break;
                int a = i16();
                if (bytes(a, ms) == null || !avail(2, ms)) break;
                int b = i16();
                if (bytes(b, ms) == null) break;
                lines.add("brecv " + label + " reply i:" + a + " i:" + b);
                consume();
                try {
                    dec = Cipher.getInstance("AES/CFB8/NoPadding");
                    dec.init(Cipher.DECRYPT_MODE, new SecretKeySpec(SECRET, "AES"), new IvParameterSpec(SECRET));
                    // (what followed the packet in the buffer was read in the clear: it is decrypted now)
                    if (buf.length > 0) buf = dec.update(buf);
                } catch (Exception e) {
                    throw new RuntimeException(e);
                }
                return id;
            }
            case 255: {
                String r = str(ms);
                if (r == null) break;
                lines.add("brecv " + label + " disc " + hexu(r));
                consume();
                return id;
            }
            case 1: {
                if (!avail(4, ms)) break;
                int eid = i32();
                String lt = str(ms);
                if (lt == null || !avail(5, ms)) break;
                int mode = u8(), dim = (byte) u8(), diff = u8(), h = u8(), maxp = u8();
                lines.add("brecv " + label + " login i:" + eid + " " + hexu(lt) + " i:" + mode + " i:" + dim + " i:" + diff + " i:" + h + " i:" + maxp);
                consume();
                return id;
            }
            default:
                lines.add("brecv " + label + " other i:" + id);
                lost = true;
                return id;
        }
        lines.add("brecv " + label + " partial i:" + id);
        lost = true;
        return -1;
    }

    /** Whether the server closes the connection within `ms` (recorded as `brecv eof` or `open`). */
    boolean expectEof(long ms) {
        long end = System.currentTimeMillis() + ms;
        byte[] tmp = new byte[4096];
        while (!eof && System.currentTimeMillis() < end) {
            pump();
            try {
                int r = in.read(tmp);
                if (r < 0) eof = true;
            } catch (SocketTimeoutException e) {
                // still open
            } catch (IOException e) {
                eof = true;
            }
        }
        lines.add("brecv " + label + (eof ? " eof" : " open"));
        return eof;
    }

    /**
     * Reads until the stream ends (or `ms` pass) and records whether the bytes held a disconnect packet (255) with `reason`:
     * {@code brecv <label> eofdisc u:<reason> i:<0|1> i:<1 when the stream ended>}. For a client that has logged in and is let go of later: what
     * the server sent before cannot be parsed here.
     */
    void expectDisconnectIn(String reason, long ms) {
        long end = System.currentTimeMillis() + ms;
        byte[] tmp = new byte[8192];
        ByteArrayOutputStream all = new ByteArrayOutputStream();
        all.write(buf, 0, buf.length);
        while (!eof && System.currentTimeMillis() < end) {
            pump();
            try {
                int r = in.read(tmp);
                if (r < 0) {
                    eof = true;
                } else if (r > 0) {
                    byte[] got = new byte[r];
                    System.arraycopy(tmp, 0, got, 0, r);
                    if (dec != null) got = dec.update(got);
                    all.write(got, 0, got.length);
                }
            } catch (SocketTimeoutException e) {
                // nothing yet
            } catch (IOException e) {
                eof = true;
            }
        }
        ByteArrayOutputStream want = new ByteArrayOutputStream();
        want.write(255);
        putStr(want, reason);
        byte[] a = all.toByteArray(), w = want.toByteArray();
        boolean found = false;
        for (int k = 0; k + w.length <= a.length && !found; k++) {
            boolean m = true;
            for (int j = 0; j < w.length && m; j++) m = a[k + j] == w[j];
            found = m;
        }
        lines.add("brecv " + label + " eofdisc " + hexu(reason) + " i:" + (found ? 1 : 0) + " i:" + (eof ? 1 : 0));
    }

    void write(byte[] b) throws IOException {
        if (b.length == 0) return;
        if (enc != null) b = enc.update(b);
        try {
            out.write(b);
            out.flush();
        } catch (IOException e) {
            // the server closed: the next read says so
        }
    }

    static void putStr(ByteArrayOutputStream o, String str) {
        o.write(str.length() >> 8);
        o.write(str.length());
        for (int k = 0; k < str.length(); k++) {
            o.write(str.charAt(k) >> 8);
            o.write(str.charAt(k));
        }
    }

    static void putInt(ByteArrayOutputStream o, int v) {
        o.write(v >> 24);
        o.write(v >> 16);
        o.write(v >> 8);
        o.write(v);
    }

    /** Packet 2: the protocol version, the name, the host and port the client says it connects to. */
    void handshake(int version, String name, String host, int port) throws IOException {
        lines.add("bact " + label + " hs i:" + version + " " + hexu(name) + " " + hexu(host) + " i:" + port);
        ByteArrayOutputStream o = new ByteArrayOutputStream();
        o.write(2);
        o.write(version);
        putStr(o, name);
        putStr(o, host);
        putInt(o, port);
        write(o.toByteArray());
    }

    /** Packet 252 with the shared secret and the nonce the server sent, RSA-encrypted; mode 1: another nonce, 2: bytes that are no
     * RSA block. The client's output is encrypted from here on (the server's is, once it answers). */
    void reply(int mode) throws Exception {
        lines.add("bact " + label + " reply i:" + mode);
        ByteArrayOutputStream o = new ByteArrayOutputStream();
        o.write(252);
        byte[] a, b;
        if (mode == 2) {
            a = new byte[]{1, 2, 3, 4, 5};
            b = new byte[]{6, 7, 8, 9, 10};
        } else {
            Cipher rsa = Cipher.getInstance("RSA/ECB/PKCS1Padding");
            rsa.init(Cipher.ENCRYPT_MODE, pub);
            a = rsa.doFinal(SECRET);
            byte[] n = nonce.clone();
            if (mode == 1) n[0] ^= 1;
            rsa.init(Cipher.ENCRYPT_MODE, pub);
            b = rsa.doFinal(n);
        }
        o.write(a.length >> 8);
        o.write(a.length);
        o.write(a, 0, a.length);
        o.write(b.length >> 8);
        o.write(b.length);
        o.write(b, 0, b.length);
        write(o.toByteArray());
        enc = Cipher.getInstance("AES/CFB8/NoPadding");
        enc.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(SECRET, "AES"), new IvParameterSpec(SECRET));
    }

    /** Packet 205 (client status; 0 is the login). */
    void status(int v) throws IOException {
        lines.add("bact " + label + " status i:" + v);
        write(new byte[]{(byte) 205, (byte) v});
    }

    /** Bytes written as they are (encrypted when the client output is). */
    void raw(byte[] b) throws IOException {
        StringBuilder h = new StringBuilder("x:");
        for (byte x : b) h.append(String.format("%02x", x & 255));
        lines.add("bact " + label + " raw " + (b.length == 0 ? "x:" : h.toString()));
        write(b);
    }

    /** The 1.6 ping (packet 254 with the MC|PingHost payload). */
    void ping(int protocol, String host, int port) throws IOException {
        ByteArrayOutputStream o = new ByteArrayOutputStream();
        o.write(254);
        o.write(1);
        o.write(250);
        putStr(o, "MC|PingHost");
        int n = 3 + 2 * host.length() + 4;
        o.write(n >> 8);
        o.write(n);
        o.write(protocol);
        putStr(o, host);
        putInt(o, port);
        raw(o.toByteArray());
    }

    /** The listener ticks `n` times (the idle time of a connection that says nothing). */
    void wait(int n) {
        lines.add("bact " + label + " wait i:" + n);
        for (int k = 0; k < n; k++) c.server.getConnection().tick();
    }

    void close() throws IOException {
        lines.add("bact " + label + " close");
        s.close();
    }
}
