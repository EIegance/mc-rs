@echo off
rem Rust 1.6.4 server on this PC. Settings: run\server\server.properties (port 52047, all interfaces, allow-flight, ...).
rem Console: stop, save-all, whitelist on, whitelist add NAME, op NAME, gamemode 1 NAME, list, ...
cd /d "%~dp0"
if not exist run\server mkdir run\server
if not exist run\server\server.properties (
  (
    echo #Minecraft server properties ^(mc_serve^). Edit, then restart the server.
    echo server-ip=0.0.0.0
    echo server-port=52047
    echo max-players=20
    echo view-distance=10
    echo spawn-protection=16
    echo motd=A Minecraft Server
    echo spawn-monsters=true
    echo level-seed=
    echo allow-flight=true
    echo pvp=true
    echo difficulty=1
  ) > run\server\server.properties
)
target\release\mc_serve.exe --world "run\server\world" --files "run\server" --jar "vendor-private\1.6.4\client.jar"
pause
