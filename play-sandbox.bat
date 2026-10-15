@echo off
rem Starts the sandbox build of the Rust client (see docs\SANDBOX.md).
rem Needs: target\release\mc-client.exe (cargo build --release -p client --features perf-layer) and your own 1.6.4 client.jar.
cd /d "%~dp0"
if not exist "target\release\mc-client.exe" (
  echo target\release\mc-client.exe is missing. Build it first:
  echo   PowerShell: . .\tools\env.ps1 ; cargo build --release -p client --features perf-layer
  pause
  exit /b 1
)
if not exist "vendor-private\1.6.4\client.jar" (
  echo vendor-private\1.6.4\client.jar is missing ^(your own Minecraft 1.6.4 client jar; see docs\HANDOFF.md^).
  pause
  exit /b 1
)
if not exist "run\sandbox" mkdir "run\sandbox"
"target\release\mc-client.exe" --jar "vendor-private\1.6.4\client.jar" --gameDir "run\sandbox" %*
