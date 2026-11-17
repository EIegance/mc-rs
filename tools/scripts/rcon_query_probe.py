#!/usr/bin/env python3
"""RCON and Query differential probe (F1): the same requests against the original 1.6.4 dedicated server and against mc_serve.

  python -I tools/scripts/rcon_query_probe.py run --target original --mode explicit --out A.json
  python -I tools/scripts/rcon_query_probe.py run --target rust --mode explicit --out B.json --mc-serve PATH
  python -I tools/scripts/rcon_query_probe.py compare A.json B.json
  python -I tools/scripts/rcon_query_probe.py all --mc-serve PATH --out-dir DIR     (both targets, both modes, then compare)

Modes: `explicit` writes rcon.port and query.port; `defaults` leaves them out (vanilla then writes rcon.port = server port + 10
and query.port = server port, and debug=false). Everything listens on 127.0.0.1.

Each request's reply is recorded as hex (UDP: one entry per datagram; TCP: everything that arrived within the quiet window,
and whether the server closed the connection). `compare` allows only what must differ between two runs: the challenge tokens
(the decimal token in a handshake reply, and the token bytes a later request carries), and the date line of server.properties.
The query steps run first: vanilla's query cleans its tokens every 30 s since the query thread started, so they must come early.
"""
import argparse
import json
import os
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
import setup_reference as s  # noqa: E402  (GAME, JDK8: the 1.6.4 jars of vendor-private)

PASSWORD = "secret"
HOST = "127.0.0.1"
QUIET = 0.5  # seconds a reply is awaited (silence is an answer too)
SID_A = b"\x01\x02\x03\x04"
SID_B = b"\x0a\x0b\x0c\x0d"


# ---------------------------------------------------------------- ports and the server process
def free_tcp(port=0):
    with socket.socket() as so:
        so.bind((HOST, port))
        return so.getsockname()[1]


def pick_ports(mode):
    """Server port P (TCP and UDP free) and, for `defaults`, P+10 (the RCON port vanilla derives) free too."""
    for _ in range(200):
        p = free_tcp()
        try:
            if mode == "defaults":
                free_tcp(p + 10)
                with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as u:
                    u.bind((HOST, p))
            return p, (p + 10 if mode == "defaults" else free_tcp()), (p if mode == "defaults" else free_tcp())
        except OSError:
            continue
    raise SystemExit("no free ports")


def write_properties(workdir, mode, port, rcon_port, query_port):
    lines = [
        "online-mode=false",
        "server-ip=127.0.0.1",
        f"server-port={port}",
        "enable-rcon=true",
        f"rcon.password={PASSWORD}",
        "enable-query=true",
        "level-name=world",
        "view-distance=3",
        "motd=A Minecraft Server",
        "max-players=20",
    ]
    if mode == "explicit":
        lines += [f"rcon.port={rcon_port}", f"query.port={query_port}"]
    (workdir / "server.properties").write_text("\n".join(lines) + "\n")


def boot(target, workdir, log, mc_serve):
    if target == "original":
        cmd = [str(s.JDK8 / "bin" / ("java.exe" if os.name == "nt" else "java")), "-Xmx1G", "-cp", str(s.GAME / "server.jar"),
               "net.minecraft.server.MinecraftServer", "nogui"]
    else:
        cmd = [str(mc_serve), "--files", str(workdir), "--jar", str(s.GAME / "client.jar")]
    out = open(log, "wb")
    return bgproc.popen_game(cmd, cwd=workdir, stdin=subprocess.PIPE, stdout=out, stderr=subprocess.STDOUT)


def wait_ready(rcon_port, proc, timeout=420):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if proc.poll() is not None:
            raise SystemExit(f"the server exited with {proc.returncode} before it listened")
        try:
            with socket.create_connection((HOST, rcon_port), timeout=1):
                return
        except OSError:
            time.sleep(0.3)
    raise SystemExit("the server did not listen for RCON in time")


def stop(proc):
    try:
        proc.stdin.write(b"stop\n")
        proc.stdin.flush()
        proc.wait(timeout=120)
    except (subprocess.TimeoutExpired, BrokenPipeError, OSError):
        proc.kill()
        proc.wait()


# ---------------------------------------------------------------- the wire
def udp_step(sock, addr, name, payload, token_masked=False, handshake=False):
    sock.sendto(payload, addr)  # (token_masked: the request carries the challenge token, bytes 7..11)
    replies = []
    end = time.monotonic() + QUIET
    while True:
        left = end - time.monotonic()
        if left <= 0:
            break
        sock.settimeout(left)
        try:
            replies.append(sock.recv(4096).hex())
        except socket.timeout:
            break
        except ConnectionResetError:
            replies.append("ICMP")
    return {"name": name, "kind": "udp", "sent": payload.hex(), "token_masked": token_masked, "handshake": handshake, "replies": replies}


def tcp_step(conn, name, payload, eof_expected=False):
    if payload:
        conn.sendall(payload)
    data = b""
    eof = False
    end = time.monotonic() + QUIET
    while True:
        left = end - time.monotonic()
        if left <= 0:
            break
        conn.settimeout(left)
        try:
            chunk = conn.recv(4096)
        except socket.timeout:
            break
        except (ConnectionResetError, OSError):
            eof = True
            break
        if not chunk:
            eof = True
            break
        data += chunk
    return {"name": name, "kind": "tcp", "sent": payload.hex(), "reply": data.hex(), "closed": eof}


def rcon_packet(req_id, typ, body):
    """A request as vanilla clients send it: the length counts id, type, body and the two NULs (not the length field)."""
    body = body.encode() + b"\x00\x00"
    return struct.pack("<iii", 8 + len(body), req_id, typ) + body


def query_packet(kind, sid, token=None):
    head = b"\xfe\xfd" + bytes([kind]) + sid
    if token is None:
        return head
    tok = struct.pack(">i", token)
    return head + tok


def handshake_token(reply_hex):
    """The decimal challenge token in a handshake reply: 0x09, the 4 session bytes, the token, NUL."""
    b = bytes.fromhex(reply_hex)
    assert b and b[0] == 9, f"not a handshake reply: {reply_hex}"
    return int(b[5:b.index(0, 5)].decode())


def query_steps(addr):
    steps = []
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.bind((HOST, 0))
    try:
        hs = udp_step(sock, addr, "q1 handshake", query_packet(9, SID_A), handshake=True)
        steps.append(hs)
        tok1 = handshake_token(hs["replies"][0])
        steps.append(udp_step(sock, addr, "q2 basic stat", query_packet(0, SID_A, tok1), token_masked=True))
        steps.append(udp_step(sock, addr, "q3 full stat", query_packet(0, SID_A, tok1) + b"\x00\x00\x00\x00", token_masked=True))
        hs2 = udp_step(sock, addr, "q4 handshake (second session)", query_packet(9, SID_B), handshake=True)
        steps.append(hs2)
        tok2 = handshake_token(hs2["replies"][0])
        steps.append(udp_step(sock, addr, "q5 full stat, same session B (served from the 5 s cache)", query_packet(0, SID_B, tok2) + b"\x00\x00\x00\x00", token_masked=True))
        steps.append(udp_step(sock, addr, "q6 basic with the first token (replaced)", query_packet(0, SID_A, tok1), token_masked=True))
        steps.append(udp_step(sock, addr, "q7 basic with a wrong token", query_packet(0, SID_B, tok2 + 1), token_masked=True))
        steps.append(udp_step(sock, addr, "q8 basic stat, session B", query_packet(0, SID_B, tok2), token_masked=True))
        steps.append(udp_step(sock, addr, "q9 unknown type 5", query_packet(5, SID_B, tok2), token_masked=True))
        steps.append(udp_step(sock, addr, "q10 no magic", b"\x00\x01\x02"))
        steps.append(udp_step(sock, addr, "q11 magic only", b"\xfe\xfd"))
        steps.append(udp_step(sock, addr, "q12 type 0 without a token", b"\xfe\xfd\x00\x0a\x0b\x0c\x0d"))
    finally:
        sock.close()
    return steps


def rcon_steps(addr):
    steps = []
    conn = socket.create_connection(addr)
    try:
        steps.append(tcp_step(conn, "r1 auth, wrong password", rcon_packet(1, 3, "wrong")))
        steps.append(tcp_step(conn, "r2 command before authenticating", rcon_packet(2, 2, "list")))
        steps.append(tcp_step(conn, "r3 auth, right password", rcon_packet(3, 3, PASSWORD)))
        steps.append(tcp_step(conn, "r4 list", rcon_packet(4, 2, "list")))
        steps.append(tcp_step(conn, "r5 say", rcon_packet(5, 2, "say hello from rcon")))
        steps.append(tcp_step(conn, "r6 time set 0", rcon_packet(6, 2, "time set 0")))
        steps.append(tcp_step(conn, "r7 unknown command", rcon_packet(7, 2, "nosuchcommand")))
        steps.append(tcp_step(conn, "r8 time set (usage)", rcon_packet(8, 2, "time set")))
        steps.append(tcp_step(conn, "r9 unknown request type 7f", rcon_packet(9, 0x7f, "")))
        steps.append(tcp_step(conn, "r10 empty command", rcon_packet(10, 2, "")))
    finally:
        conn.close()
    conn = socket.create_connection(addr)
    try:
        steps.append(tcp_step(conn, "r11 auth, empty password", rcon_packet(11, 3, "")))
    finally:
        conn.close()
    conn = socket.create_connection(addr)
    try:
        steps.append(tcp_step(conn, "r12 short packet (8 bytes)", struct.pack("<iii", 4, 1, 0)[:8]))
    finally:
        conn.close()
    conn = socket.create_connection(addr)
    try:
        steps.append(tcp_step(conn, "r13 length field not matching", struct.pack("<iii", 99, 1, 3) + PASSWORD.encode() + b"\x00\x00"))
    finally:
        conn.close()
    return steps


def read_props(workdir):
    text = (workdir / "server.properties").read_text(errors="replace")
    lines = text.splitlines()
    # the second line is the date the file was written
    return "\n".join(l for i, l in enumerate(lines) if i != 1)


def run(target, mode, out, mc_serve):
    port, rcon_port, query_port = pick_ports(mode)
    workdir = Path(tempfile.mkdtemp(prefix=f"rq-{target}-{mode}-"))
    try:
        write_properties(workdir, mode, port, rcon_port, query_port)
        proc = boot(target, workdir, workdir / "server.log", mc_serve)
        try:
            wait_ready(rcon_port, proc)
            time.sleep(0.2)
            steps = query_steps((HOST, query_port))
            steps += rcon_steps((HOST, rcon_port))
            props = read_props(workdir)
        finally:
            stop(proc)
        record = {"target": target, "mode": mode, "ports": {"server": port, "rcon": rcon_port, "query": query_port},
                  "steps": steps, "properties": props}
        Path(out).write_text(json.dumps(record, indent=1))
        print(f"{target}/{mode}: {len(steps)} steps -> {out}")
    finally:
        shutil.rmtree(workdir, ignore_errors=True)


# ---------------------------------------------------------------- comparison
# the keys this feature reads or writes; the others of server.properties are the game's own (not compared here)
FEATURE_KEYS = ("server-port", "rcon.port", "rcon.password", "query.port", "debug", "enable-rcon", "enable-query", "server-ip", "motd", "level-name",
                "max-players", "view-distance")


def normal_udp(step, reply_hex, ports):
    """Masks what must differ: the token digits of a handshake reply, and the server's own port wherever a reply gives it (the
    `hostport` value of the full stat, the little-endian port of the basic stat): each run picks its own free ports."""
    b = bytes.fromhex(reply_hex)
    if step.get("handshake") and len(b) > 5 and b[0] == 9:
        end = b.index(0, 5)
        b = b[:5] + b"<token>" + b[end:]
    port = ports["server"]
    b = b.replace(b"hostport\x00" + str(port).encode() + b"\x00", b"hostport\x00<port>\x00")
    host = b"127.0.0.1\x00"
    i = b.find(host)
    if b"splitnum" not in b and i >= 2 and b[i - 2:i] == struct.pack("<H", port):
        b = b[:i - 2] + b"<p>" + b[i:]
    return b.hex()


def normal_sent(step):
    b = bytearray(bytes.fromhex(step["sent"]))
    if step.get("token_masked"):
        b[7:11] = b"<tok>"
    return b.hex()


def feature_props(text, ports):
    """The feature's keys with each port written as its role (the server's, RCON's, the query's), and the keys' values."""
    named = {str(ports["server"]): "<server>", str(ports["rcon"]): "<rcon>", str(ports["query"]): "<query>"}
    out = {}
    for line in text.splitlines():
        k, _, v = line.partition("=")
        if k in FEATURE_KEYS:
            out[k] = named.get(v, v) if k in ("server-port", "rcon.port", "query.port") else v
    return out


def compare(a_path, b_path):
    a = json.loads(Path(a_path).read_text())
    b = json.loads(Path(b_path).read_text())
    diffs = []
    notes = []
    if a["mode"] != b["mode"]:
        diffs.append(f"modes differ: {a['mode']} / {b['mode']}")
    if len(a["steps"]) != len(b["steps"]):
        diffs.append(f"step counts differ: {len(a['steps'])} / {len(b['steps'])}")
    for sa, sb in zip(a["steps"], b["steps"]):
        name = sa["name"]
        if sa["name"] != sb["name"]:
            diffs.append(f"step order differs: {sa['name']} / {sb['name']}")
            continue
        if sa["kind"] == "udp":
            if normal_sent(sa) != normal_sent(sb):
                diffs.append(f"{name}: sent differs")
            ra = [normal_udp(sa, r, a["ports"]) for r in sa["replies"]]
            rb = [normal_udp(sb, r, b["ports"]) for r in sb["replies"]]
            if ra != rb:
                diffs.append(f"{name}: replies differ\n    {a['target']}: {ra}\n    {b['target']}: {rb}")
        else:
            if sa["sent"] != sb["sent"]:
                diffs.append(f"{name}: sent differs")
            if sa["reply"] != sb["reply"] or sa["closed"] != sb["closed"]:
                diffs.append(f"{name}: reply differs\n    {a['target']}: {sa['reply']} closed={sa['closed']}\n    {b['target']}: {sb['reply']} closed={sb['closed']}")
    fa, fb = feature_props(a["properties"], a["ports"]), feature_props(b["properties"], b["ports"])
    if fa != fb:
        diffs.append(f"server.properties feature keys differ:\n    {a['target']}: {fa}\n    {b['target']}: {fb}")
    if a["mode"] == "defaults":
        for k in ("rcon.port", "query.port"):
            if fa.get(k) is None:
                diffs.append(f"{a['target']}: {k} was not written (defaults mode)")
    # the game's own keys (not this feature's): listed, not compared
    ka = {l.partition("=")[0] for l in a["properties"].splitlines()}
    kb = {l.partition("=")[0] for l in b["properties"].splitlines()}
    if ka != kb:
        notes.append(f"keys only in {a['target']}: {sorted(ka - kb)}; only in {b['target']}: {sorted(kb - ka)} (not this feature)")
    label = f"{a['target']} vs {b['target']} ({a['mode']}): {len(a['steps'])} steps"
    for n in notes:
        print("  note: " + n)
    if diffs:
        print(f"DIFFERENT {label}")
        for d in diffs:
            print("  " + d)
        return False
    print(f"identical {label}; feature properties identical")
    return True


def cmd_all(args):
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    ok = True
    for mode in ("explicit", "defaults"):
        files = {}
        for target in ("original", "rust"):
            f = out_dir / f"{target}-{mode}.json"
            run(target, mode, str(f), args.mc_serve)
            files[target] = f
        ok = compare(files["original"], files["rust"]) and ok
    print("RCON/QUERY " + ("OK" if ok else "DIFFERENT"))
    return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--target", choices=("original", "rust"), required=True)
    r.add_argument("--mode", choices=("explicit", "defaults"), default="explicit")
    r.add_argument("--out", required=True)
    r.add_argument("--mc-serve", help="the mc_serve binary (rust target)")
    c = sub.add_parser("compare")
    c.add_argument("a")
    c.add_argument("b")
    al = sub.add_parser("all")
    al.add_argument("--mc-serve", required=True)
    al.add_argument("--out-dir", required=True)
    args = ap.parse_args()
    if args.cmd == "run":
        if args.target == "rust" and not args.mc_serve:
            ap.error("--mc-serve is needed for the rust target")
        run(args.target, args.mode, args.out, args.mc_serve)
        return 0
    if args.cmd == "compare":
        return 0 if compare(args.a, args.b) else 1
    return cmd_all(args)


if __name__ == "__main__":
    sys.exit(main())
