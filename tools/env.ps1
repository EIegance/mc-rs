# Dot-source to use the project-local toolchains:  . .\tools\env.ps1
$root = Split-Path -Parent $PSScriptRoot
$env:RUSTUP_HOME = Join-Path $root "tools\rust\rustup"
$env:CARGO_HOME  = Join-Path $root "tools\rust\cargo"
$env:JAVA_HOME   = Join-Path $root "tools\jdk\zulu8"
$env:PATH = (Join-Path $env:CARGO_HOME "bin") + ";" + (Join-Path $env:JAVA_HOME "bin") + ";" + $env:PATH
$sc = Join-Path $root "tools\rust\sccache\sccache.exe"
if ((Test-Path $sc) -and ($env:MCR_NO_SCCACHE -ne "1")) { $env:RUSTC_WRAPPER = $sc; if (-not $env:SCCACHE_DIR) { $env:SCCACHE_DIR = "U:\mcwt\sccache" }; if (-not $env:SCCACHE_CACHE_SIZE) { $env:SCCACHE_CACHE_SIZE = "40G" } }
