# Source to use the project-local toolchains:  . tools/env.sh
_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export RUSTUP_HOME="$_root/tools/rust/rustup" CARGO_HOME="$_root/tools/rust/cargo" JAVA_HOME="$_root/tools/jdk/zulu8"
export PATH="$CARGO_HOME/bin:$JAVA_HOME/bin:$PATH"
_sc="$(cd "$_root/tools/rust" && pwd -P)/sccache/sccache.exe"
[ -x "$_sc" ] && [ "$MCR_NO_SCCACHE" != "1" ] && export RUSTC_WRAPPER="$_sc" SCCACHE_DIR="${SCCACHE_DIR:-U:/mcwt/sccache}" SCCACHE_CACHE_SIZE="${SCCACHE_CACHE_SIZE:-40G}"
