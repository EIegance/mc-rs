# Dot-source to use the project-local toolchains:  . .\tools\env.ps1
$root = Split-Path -Parent $PSScriptRoot
$env:RUSTUP_HOME = Join-Path $root "tools\rust\rustup"
$env:CARGO_HOME  = Join-Path $root "tools\rust\cargo"
$env:JAVA_HOME   = Join-Path $root "tools\jdk\zulu8"
$env:PATH = (Join-Path $env:CARGO_HOME "bin") + ";" + (Join-Path $env:JAVA_HOME "bin") + ";" + $env:PATH
