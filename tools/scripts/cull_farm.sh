#!/usr/bin/env bash
# CULL-FARM: a farm-like room buried under a stone ground (60 persistent mobs, 42 chests, 14 hoppers, 24 dropped items, minecarts in a
# tunnel below, a cave path and a shaft that turn away from the camera) with the camera on the ground 40 blocks off and ~10 above it, on a headless
# Linux VM (lavapipe: the GPU numbers mean nothing, the main thread's spans do). A dedicated server on 127.0.0.1 with a superflat world; the first
# client session builds the scene; then one client session per spot (frames of its last MEASURE ticks are the measurement); the `churn` spots toggle a
# lamp block and a water source in the room every 4 ticks (a farm's redstone and water: the room's sections are remeshed again and again).
#
#   tools/scripts/cull_farm.sh SNAPSHOT_DIR TARGET_DIR LABEL [RD=16] [extra MC_* env as K=V ...]
#
# Output in ~/mcwt/cull-farm/LABEL/<spot>/frames.txt (MC_FRAME_LOG), client.log; server.log; summary.txt (cull_farm_sum.py).
set -u
SNAP=${1:?snapshot dir}; TGT=${2:?target dir}; LABEL=${3:?label}; RD=${4:-16}
shift $(( $# < 4 ? $# : 4 ))
W=$HOME/mcwt/cull-farm; OUT=$W/$LABEL; PORT=${CULL_PORT:-25597}
JAR=$SNAP/vendor-private/1.6.4/client.jar
FILL=${FARM_FILL:-500}; MEASURE=${FARM_MEASURE:-400}
rm -rf "$OUT"; mkdir -p "$OUT/files"
cat > "$OUT/files/server.properties" <<EOF
level-name=world
level-seed=4242
level-type=FLAT
server-port=$PORT
server-ip=127.0.0.1
online-mode=false
view-distance=$RD
difficulty=1
gamemode=1
allow-flight=true
spawn-animals=false
spawn-monsters=false
spawn-npcs=false
generate-structures=false
white-list=false
max-players=4
player-idle-timeout=0
EOF
echo Bench > "$OUT/files/ops.txt"
"$TGT/release/mc_serve" --host 127.0.0.1 --port $PORT --world "$OUT/files/world" --files "$OUT/files" --jar "$JAR" > "$OUT/server.log" 2>&1 < /dev/null &
SPID=$!
for i in $(seq 1 120); do (exec 3<>/dev/tcp/127.0.0.1/$PORT) 2>/dev/null && break; sleep 1; done; sleep 2

client() { # spot steps
  local spot=$1 steps=$2
  mkdir -p "$OUT/$spot/game"
  env MC_GFX_RENDERER=vulkan MC_GFX_FPS_LIMIT=unlimited MC_GFX_RENDER_DISTANCE=$RD MC_NO_FOCUS=1 MC_GPU_TIMER=1 \
      MC_FRAME_LOG="$OUT/$spot/frames.txt" MC_FLIGHT_SAVE_AT_EXIT=1 MC_OPT_ITEM_MODEL_FIX=off "${EXTRA[@]}" \
      timeout 900 xvfb-run -a -s "-screen 0 1024x768x24" "$TGT/release/mc-client" --jar "$JAR" --gameDir "$OUT/$spot/game" --username Bench --no-tips \
      --width ${FARM_W:-426} --height ${FARM_H:-240} --connect 127.0.0.1:$PORT --do "$steps" > "$OUT/$spot/client.log" 2>&1
  echo "spot $spot: rc $?"
}
EXTRA=("$@")

# the ground: stone x 160..240, y 4..27, z -40..40 (the surface is y 28); the room x 192..207, y 18..24, z 16..31 under a glowstone roof (y 25), in the same 16-block section as the surface (y 28)
S="wait:100|say:/tp Bench 200.5 29 -20.5|wait:300|say:/gamerule doMobSpawning false|say:/gamerule doDaylightCycle false|say:/time set 18000|say:/gamemode 1|wait:10"
for z0 in -40 -24 -8 8 24; do
  S="$S|say:/fill 160 4 $z0 240 27 $((z0 + 15)) stone"
done
S="$S|say:/fill 160 4 40 240 27 40 stone|say:/fill 192 18 16 207 25 31 air|say:/fill 192 25 16 207 25 31 glowstone|wait:20"
# storage: three rows of chests and a row of hoppers along the floor, a stone pillar (x 199..200, z 24..25) with 28 item frames on its north and south faces (summoned at the player, who stands in the room: a chat line is at most 100 characters)
S="$S|say:/fill 193 18 17 206 18 17 chest|say:/fill 193 18 19 206 18 19 chest|say:/fill 193 18 29 206 18 29 chest|say:/fill 193 18 21 206 18 21 hopper"
S="$S|say:/fill 199 18 24 200 24 25 stone"
for y in 18 19 20 21 22 23 24; do
  for x in 199 200; do
    S="$S|say:/summon item_frame {TileX:$x,TileY:$y,TileZ:24,Direction:2b,ItemRotation:0b,Item:{id:$((y % 2 + 1))s}}"
    S="$S|say:/summon item_frame {TileX:$x,TileY:$y,TileZ:25,Direction:0b,ItemRotation:0b,Item:{id:$((50 + y % 2))s}}"
  done
done
# the cave path (a tunnel east from the room, a shaft up that opens on the ground at x 235, far off to the side) and a mine below the farm with minecarts
S="$S|say:/fill 208 19 24 235 20 24 air|say:/fill 235 19 24 235 27 24 air|say:/fill 170 5 10 200 6 10 air"
S="$S|say:/tp Bench 200.5 19 23.5|wait:200"
for i in 0 1 2 3 4 5; do
  S="$S|say:/summon minecart $((172 + i * 5)).5 5 10.5"
done
n=0
for kind in zombie skeleton creeper; do
  cnt=$([ $kind = zombie ] && echo 30 || ([ $kind = skeleton ] && echo 20 || echo 10))
  for i in $(seq 1 $cnt); do
    x=$(( 193 + (n % 14) )); z=$(( 22 + (n / 14) % 6 ))
    S="$S|say:/summon $kind $x.5 19 $z.5 {PersistenceRequired:1b}"
    n=$((n + 1))
  done
done
# dropped items (a different kind each so they do not merge)
for i in $(seq 1 24); do
  S="$S|say:/summon item $((193 + i % 14)).5 19 $((26 + i / 14)).5 {Item:{id:$((260 + i)),Count:1b,Damage:0s},Age:-32768s}"
done
S="$S|wait:100|quit"
client setup "$S"

LOOK="200,21,24"
spot() { # name x y z look [churn]
  # FARM_ONLY="spot ...": only those spots (the set-up always runs)
  if [ -n "${FARM_ONLY:-}" ] && [[ " $FARM_ONLY " != *" $1 "* ]]; then return; fi
  local steps="wait:60|say:/tp Bench $2 $3 $4|wait:40|lookat:$5|wait:$FILL|lookat:$5"
  if [ "${6:-}" = churn ]; then
    # (every 8 ticks the lamp and the water source in the room change: 50 rounds of 8 ticks = MEASURE 400)
    for k in $(seq 1 $(( MEASURE / 8 ))); do
      steps="$steps|say:/setblock 203 24 20 glowstone|say:/setblock 205 24 22 water|wait:4|say:/setblock 203 24 20 air|say:/setblock 205 24 22 air|wait:4"
    done
  elif [ "${6:-}" = turn ]; then
    # (the head turns every 10 ticks between the room and the side: the eye stays where it is)
    for k in $(seq 1 $(( MEASURE / 20 ))); do
      steps="$steps|lookat:230,22,0|wait:10|lookat:$5|wait:10"
    done
  elif [ "${6:-}" = walk ]; then
    # (strafing right and left with the view bobbing: the eye changes every frame; D = 32, A = 30)
    for k in $(seq 1 $(( MEASURE / 80 ))); do
      steps="$steps|hold:32|wait:40|release:32|hold:30|wait:40|release:30"
    done
  else
    steps="$steps|wait:$MEASURE"
  fi
  client "$1" "$steps|quit"
}
spot away 200.5 29 -20.5 "200,29,-80"
spot hidden 200.5 29 -20.5 "$LOOK"
spot hidden_churn 200.5 29 -20.5 "$LOOK" churn
spot hidden_walk 200.5 29 -20.5 "$LOOK" walk
spot hidden_turn 200.5 29 -20.5 "$LOOK" turn
spot visible 200.5 19 18.5 "200,20,30"

kill $SPID 2>/dev/null; wait $SPID 2>/dev/null
echo "summoned: $(grep -c Summoned "$OUT/server.log"), chat: $(grep -c "CHAT" "$OUT/setup/client.log")"
python3 -I "$SNAP/tools/scripts/cull_farm_sum.py" "$OUT" $MEASURE | tee "$OUT/summary.txt"
rm -rf "$OUT/files/world/region.tmp"
echo "done: $OUT"
