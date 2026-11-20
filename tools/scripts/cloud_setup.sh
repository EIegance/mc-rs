#!/usr/bin/env bash
# cloud_setup.sh - a Linux (x86_64 / aarch64) checkout ready for oracle-backed tests and mutation runs (docs/CLOUD.md).
#
#   tools/scripts/cloud_setup.sh [-j N] [SUITE ...]
#
# Idempotent; every step is skipped when its output is already there:
#   1. toolchains: Rust via rustup in tools/rust, the exact version of rust-toolchain.toml (the pin; never stable), Azul Zulu 8
#      (D3: 8.0.504, SHA-256 from Azul's metadata API) in tools/jdk/zulu8, a Java 17+ for the build tools (PATH, else
#      Zulu 17 in tools/jdk/zulu17), Python 3.10+;
#   2. reference: setup_reference.py fetch mappings tools remap (each stage retried: the Ornithe maven sometimes stalls).
#      Downloads come from Mojang's own servers (piston-meta, as a launcher does) into the gitignored vendor-private/;
#      no account, no auth or session server. decompile / compile / verify are not needed by the probes and not run;
#   3. with SUITE arguments: python3 -I tools/scripts/oracle.py -j N SUITE ... (each captured twice, determinism-checked).
# Timings go to stdout and target/cloud-setup/timings.txt.
#
# Overrides: MCR_ZULU8_VERSION (8.0.504), MCR_TOOL_JAVA (a java 17+ executable),
# MCR_TOOL_JAVA_VERSION (17), MCR_RETRIES (5).
# Afterwards:  . tools/env.sh   (sets RUSTUP_HOME / CARGO_HOME / JAVA_HOME / PATH / MCR_TOOL_JAVA for a shell)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
JOBS=4
SUITES=()
while [ $# -gt 0 ]; do
    case "$1" in
        -j) JOBS="$2"; shift 2 ;;
        -j*) JOBS="${1#-j}"; shift ;;
        -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
        *) SUITES+=("$1"); shift ;;
    esac
done
RETRIES="${MCR_RETRIES:-5}"
LOGDIR="$ROOT/target/cloud-setup"
mkdir -p "$LOGDIR"
TIMINGS="$LOGDIR/timings.txt"
echo "# cloud_setup.sh $(date -u +%Y-%m-%dT%H:%M:%SZ) $(uname -srm), $(nproc) cores" >> "$TIMINGS"

log() { echo "[cloud] $*"; }
die() { echo "[cloud] ERROR: $*" >&2; exit 1; }
STEP_NAME="" STEP_T0=0
step() { STEP_NAME="$1"; STEP_T0=$(date +%s); log "=== $1 ==="; }
done_step() {
    local s=$(( $(date +%s) - STEP_T0 ))
    log "--- $STEP_NAME: ${s}s"
    printf '%-28s %6ss\n' "$STEP_NAME" "$s" >> "$TIMINGS"
}
retry() {  # retry N CMD...: runs CMD until it succeeds, at most N times, waiting 15 s, 30 s, ... in between
    local n="$1" i=1; shift
    until "$@"; do
        [ "$i" -ge "$n" ] && return 1
        log "attempt $i of $n failed: $*; retrying in $((15 * i))s"
        sleep $((15 * i)); i=$((i + 1))
    done
}

# ------------------------------------------------------------------ preflight
step preflight
[ "$(uname -s)" = Linux ] || die "Linux only (Windows uses the existing local set-up, CLAUDE.md)"
case "$(uname -m)" in
    x86_64|amd64) AZUL_ARCH=x64 ;;
    aarch64|arm64) AZUL_ARCH=aarch64 ;;
    *) die "unsupported architecture $(uname -m)" ;;
esac
for t in curl tar git cc sha256sum; do
    command -v "$t" >/dev/null || die "missing $t (Debian / Ubuntu: apt-get install -y curl tar git build-essential coreutils)"
done
PY="$(command -v python3 || true)"
[ -n "$PY" ] || die "python3 (3.10+) missing"
"$PY" -I -c 'import sys; sys.exit(sys.version_info < (3, 10))' || die "$("$PY" --version) is older than 3.10"
log "python: $("$PY" --version), git: $(git --version | cut -d' ' -f3), cores: $(nproc), free disk: $(df -h . | awk 'NR==2 {print $4}')"
done_step

# ------------------------------------------------------------------ 1a. Rust
step rust
export RUSTUP_HOME="$ROOT/tools/rust/rustup" CARGO_HOME="$ROOT/tools/rust/cargo"
export PATH="$CARGO_HOME/bin:$PATH"
# the pin: rust-toolchain.toml's channel (an exact version; tools/scripts/rust_pin.py reads the same file). Never `stable`.
RUST_PIN="$(sed -n 's/^channel *= *"\([0-9][0-9.]*\)".*/\1/p' "$ROOT/rust-toolchain.toml" | head -1)"
[ -n "$RUST_PIN" ] || die "rust-toolchain.toml has no exact channel = \"x.y.z\""
if [ ! -x "$CARGO_HOME/bin/rustup" ]; then
    tmp="$(mktemp -d)"
    retry "$RETRIES" curl --proto '=https' --tlsv1.2 -sSf -o "$tmp/rustup-init.sh" https://sh.rustup.rs
    sh "$tmp/rustup-init.sh" -y --no-modify-path --profile minimal --default-toolchain "$RUST_PIN"
    rm -rf "$tmp"
fi
# install the pin explicitly (idempotent), make it the default, clippy too (remote.py clippy / verify need it)
rustup toolchain install "$RUST_PIN" --profile minimal -c clippy >/dev/null
rustup default "$RUST_PIN" >/dev/null
log "$(cargo --version), $(rustc --version) (pin $RUST_PIN)"
[ "$(rustc --version | awk '{print $2}')" = "$RUST_PIN" ] || die "rustc $(rustc --version | awk '{print $2}') is not the pin $RUST_PIN"
done_step

# ------------------------------------------------------------------ 1a'. sccache (shared compile cache, D189 / D-pending sccache-vm)
# tools/env.sh and testpar.py set RUSTC_WRAPPER when tools/rust/sccache/sccache exists; the cache lives in /tmp/mcwt-sccache
# (40 GB cap). Mozilla's release tarball, SHA-256 from the sidecar file published next to it. MCR_SCCACHE_VERSION overrides.
step sccache
SCV="${MCR_SCCACHE_VERSION:-0.18.0}"
SCDIR="$ROOT/tools/rust/sccache"
if [ -x "$SCDIR/sccache" ]; then
    log "sccache: $("$SCDIR/sccache" --version)"
else
    case "$(uname -m)" in x86_64|amd64) SCA=x86_64 ;; *) SCA=aarch64 ;; esac
    SCN="sccache-v$SCV-$SCA-unknown-linux-musl"
    SCU="https://github.com/mozilla/sccache/releases/download/v$SCV/$SCN.tar.gz"
    sctmp="$(mktemp -d)"
    retry "$RETRIES" curl -sSfL -o "$sctmp/sc.tgz" "$SCU"
    retry "$RETRIES" curl -sSfL -o "$sctmp/sc.sha256" "$SCU.sha256"
    [ "$(sha256sum "$sctmp/sc.tgz" | cut -d' ' -f1)" = "$(cut -d' ' -f1 "$sctmp/sc.sha256" | tr -d '[:space:]')" ] || die "sccache SHA-256 mismatch"
    mkdir -p "$SCDIR"
    tar -xzf "$sctmp/sc.tgz" -C "$sctmp"
    install -m 755 "$sctmp/$SCN/sccache" "$SCDIR/sccache"
    rm -rf "$sctmp"
    log "sccache: $("$SCDIR/sccache" --version)"
fi
done_step

# ------------------------------------------------------------------ 1b. Java (Azul Zulu, SHA-256 checked)
# install_zulu VERSION DEST: the Zulu JDK tar.gz for Linux / this arch (glibc), checked against the SHA-256 that Azul's
# metadata API publishes, unpacked into DEST (top directory stripped). Skipped when DEST/bin/java exists.
install_zulu() {
    local version="$1" dest="$2"
    if [ -x "$dest/bin/java" ]; then
        log "$dest: $(cat "$dest/.zulu-package" 2>/dev/null || echo present)"
        return 0
    fi
    local api="https://api.azul.com/metadata/v1/zulu/packages"
    local q="?java_version=$version&os=linux&arch=$AZUL_ARCH&archive_type=tar.gz&java_package_type=jdk&javafx_bundled=false&crac_supported=false&release_status=ga&availability_types=CA&page_size=20"
    local tmp; tmp="$(mktemp -d)"
    retry "$RETRIES" curl -sSf --max-time 60 -o "$tmp/list.json" "$api/$q"
    # the newest glibc build: the list holds musl builds too (the lib_c_type filter is not applied by the API)
    local uuid
    uuid="$("$PY" -I -c '
import json, sys
pk = [p for p in json.load(open(sys.argv[1])) if "musl" not in p["name"] and p["name"].endswith("-linux_" + sys.argv[2] + ".tar.gz")]
pk.sort(key=lambda p: (p["java_version"], p["distro_version"]), reverse=True)
print(pk[0]["package_uuid"] if pk else "")' "$tmp/list.json" "$AZUL_ARCH")"
    [ -n "$uuid" ] || die "no Zulu $version JDK for linux/$AZUL_ARCH in Azul's metadata"
    retry "$RETRIES" curl -sSf --max-time 60 -o "$tmp/pkg.json" "$api/$uuid"
    local url name sha
    read -r url name sha < <("$PY" -I -c '
import json, sys
p = json.load(open(sys.argv[1]))
print(p["download_url"], p["name"], p["sha256_hash"])' "$tmp/pkg.json")
    log "downloading $name"
    retry "$RETRIES" curl -sSf --max-time 900 -o "$tmp/$name" "$url"
    echo "$sha  $tmp/$name" | sha256sum -c --status || die "SHA-256 mismatch for $name (expected $sha)"
    rm -rf "$dest"
    mkdir -p "$dest"
    tar -xzf "$tmp/$name" -C "$dest" --strip-components=1
    echo "$name sha256 $sha" > "$dest/.zulu-package"
    rm -rf "$tmp"
    log "$dest: $name (SHA-256 ok)"
}

java_major() {  # java_major JAVA: the major version (8 for 1.8)
    "$1" -version 2>&1 | "$PY" -I -c '
import re, sys
m = re.search(r"version \"(\d+)(?:\.(\d+))?", sys.stdin.read())
print(0 if not m else (int(m.group(2)) if m.group(1) == "1" else int(m.group(1))))'
}

step jdk8
install_zulu "${MCR_ZULU8_VERSION:-8.0.504}" "$ROOT/tools/jdk/zulu8"
[ "$(java_major "$ROOT/tools/jdk/zulu8/bin/java")" = 8 ] || die "tools/jdk/zulu8 is not a Java 8"
done_step

step tool-java
if [ -z "${MCR_TOOL_JAVA:-}" ]; then
    sys_java="$(command -v java || true)"
    if [ -n "$sys_java" ] && [ "$(java_major "$sys_java")" -ge 17 ]; then
        MCR_TOOL_JAVA="$sys_java"
    else
        install_zulu "${MCR_TOOL_JAVA_VERSION:-17}" "$ROOT/tools/jdk/zulu17"
        MCR_TOOL_JAVA="$ROOT/tools/jdk/zulu17/bin/java"
    fi
fi
export MCR_TOOL_JAVA
[ "$(java_major "$MCR_TOOL_JAVA")" -ge 17 ] || die "$MCR_TOOL_JAVA is not Java 17+"
log "build tools use $MCR_TOOL_JAVA (Java $(java_major "$MCR_TOOL_JAVA"))"
done_step

# ------------------------------------------------------------------ 2. reference jars for the probes
for stage in fetch mappings tools remap; do
    step "reference-$stage"
    retry "$RETRIES" "$PY" -I tools/scripts/setup_reference.py "$stage"
    done_step
done
[ -f reference/jars/server-named.jar ] && [ -f reference/jars/client-named.jar ] || die "remap left no named jars"

# ------------------------------------------------------------------ 3. goldens for this run's suites
if [ ${#SUITES[@]} -gt 0 ]; then
    step "capture (${SUITES[*]})"
    "$PY" -I tools/scripts/oracle.py -j "$JOBS" "${SUITES[@]}"
    done_step
fi

log "disk: $(du -sh tools/rust tools/jdk tools/bin vendor-private reference oracle/golden 2>/dev/null | tr '\t' ' ' | paste -sd, -)"
log "timings in $TIMINGS. In a new shell: . tools/env.sh"
