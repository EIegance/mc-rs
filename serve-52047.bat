@echo off
rem Rust 1.6.4 server on this PC, port 52047 (forward TCP 52047 on the router for internet play).
rem Console: stop, save-all, whitelist on, whitelist add NAME, op NAME, list, ...  World + ops/whitelist files: run\server\
cd /d "%~dp0"
if not exist run\server mkdir run\server
target\release\mc_serve.exe --host 0.0.0.0 --port 52047 --world "run\server\world" --files "run\server" --jar "vendor-private\1.6.4\client.jar"
pause
