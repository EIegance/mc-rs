# Source to use the project-local toolchains:  . tools/env.sh
_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# the toolchain through its real path (a worktree's tools/rust is a junction to the main tree's): the shared sccache
# server inherits RUSTUP_HOME from whoever starts it, and must not point into a worktree that is removed later
_main="$(cd "$_root" && cd "$(git rev-parse --git-common-dir 2>/dev/null || echo .git)/.." 2>/dev/null && pwd)"
_rust="$_main/tools/rust"; [ -d "$_rust" ] || _rust="$_root/tools/rust"
export RUSTUP_HOME="$_rust/rustup" CARGO_HOME="$_rust/cargo" JAVA_HOME="$_root/tools/jdk/zulu8"
export PATH="$CARGO_HOME/bin:$JAVA_HOME/bin:$PATH"
# sccache (D189): sccache.exe and U:/mcwt/sccache under Git Bash; sccache and /tmp/mcwt-sccache elsewhere (as testpar.py)
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) _exe=.exe _scd=U:/mcwt/sccache ;; *) _exe= _scd=/tmp/mcwt-sccache ;; esac
_sc="$(cd "$_root/tools/rust" 2>/dev/null && pwd -P)/sccache/sccache$_exe"
[ -x "$_sc" ] && [ "$MCR_NO_SCCACHE" != "1" ] && export RUSTC_WRAPPER="$_sc" SCCACHE_DIR="${SCCACHE_DIR:-$_scd}" SCCACHE_CACHE_SIZE="${SCCACHE_CACHE_SIZE:-40G}"
# a project-local Java 17+ for the build tools (tools/scripts/cloud_setup.sh installs one when PATH has none)
[ -z "$MCR_TOOL_JAVA" ] && [ -x "$_root/tools/jdk/zulu17/bin/java" ] && export MCR_TOOL_JAVA="$_root/tools/jdk/zulu17/bin/java"
:
