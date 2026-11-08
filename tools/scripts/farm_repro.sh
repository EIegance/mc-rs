#!/usr/bin/env bash
# PERF-ENT-FARM: the user's hidden mob farm (fps 600 -> 200 while a farm of ~300 mobs hidden behind terrain is in the view cone, 400+ once the
# mobs are in sight), on a headless Linux VM (lavapipe: the GPU numbers mean nothing, the main thread's spans do). A dedicated server on
# 127.0.0.1 with a superflat world; the first client session builds a sealed, lit stone box (16 x 9 x 16 inside) with 250 persistent
# zombies / skeletons / creepers and a stepped stone hill between the box and the measuring spots; then one client session per spot
# (frames of its last MEASURE ticks are the measurement). Driven from the PC by farm_repro.py.
#
#   tools/scripts/farm_repro.sh SNAPSHOT_DIR TARGET_DIR LABEL [RD=16] [extra MC_* env as K=V ...]
#
# Output in ~/mcwt/perf-ent-farm/LABEL/<spot>/frames.txt (MC_FRAME_LOG), client.log; server.log; summary.txt (farm_repro_sum.py).
set -u
SNAP=${1:?snapshot dir}; TGT=${2:?target dir}; LABEL=${3:?label}; RD=${4:-16}
shift $(( $# < 4 ? $# : 4 ))
W=$HOME/mcwt/perf-ent-farm; OUT=$W/$LABEL; PORT=25596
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
  local prof=()
  # FARM_PERF="spot ...": a flat sampling profile of those sessions (perf record, all threads; the main thread's top goes to summary.txt)
  if [[ " ${FARM_PERF:-} " == *" $spot "* ]]; then prof=(sudo -E perf record -F 1999 -o "$OUT/$spot/perf.data" --); fi
  "${prof[@]}" env MC_GFX_RENDERER=vulkan MC_GFX_FPS_LIMIT=unlimited MC_GFX_RENDER_DISTANCE=$RD MC_NO_FOCUS=1 MC_GPU_TIMER=1 \
      MC_FRAME_LOG="$OUT/$spot/frames.txt" MC_FLIGHT_SAVE_AT_EXIT=1 MC_OPT_ITEM_MODEL_FIX=off "${EXTRA[@]}" \
      timeout 600 xvfb-run -a -s "-screen 0 1024x768x24" "$TGT/release/mc-client" --jar "$JAR" --gameDir "$OUT/$spot/game" --username Bench --no-tips \
      --width ${FARM_W:-426} --height ${FARM_H:-240} --connect 127.0.0.1:$PORT --do "$steps" > "$OUT/$spot/client.log" 2>&1
  echo "spot $spot: rc $?"
}
EXTRA=("$@")

# the farm: shell x 0..17, y 4..15, z 80..97; inside x 1..16, y 5..13, z 81..96 under a glowstone ceiling (y 14)
S="wait:100|say:/tp Bench 8.5 4 50.5|wait:300|say:/gamerule doMobSpawning false|say:/gamerule doDaylightCycle false|say:/time set 18000|say:/gamemode 1|wait:10"
S="$S|say:/fill 0 4 80 17 15 97 stone|say:/fill 1 5 81 16 14 96 air|say:/fill 1 14 81 16 14 96 glowstone"
# the hill: nine stone steps between z 40 and 75, up to y 21
for k in 0 1 2 3 4 5 6 7 8; do
  S="$S|say:/fill $((-30 + 3 * k)) $((4 + 2 * k)) $((40 + 2 * k)) $((47 - 3 * k)) $((5 + 2 * k)) $((75 - 2 * k)) stone"
done
# the lookout over the farm (the visible spot): a platform at y 30
S="$S|say:/fill 7 30 69 10 30 72 stone|say:/fill 7 30 87 10 30 90 glass|wait:20"
n=0
for kind in zombie skeleton creeper; do
  cnt=$([ $kind = zombie ] && echo 100 || ([ $kind = skeleton ] && echo 80 || echo 70))
  for i in $(seq 1 $cnt); do
    x=$(( 1 + (n % 16) )); z=$(( 81 + (n / 16) % 16 ))
    S="$S|say:/summon $kind $x.5 5 $z.5 {PersistenceRequired:1b}"
    n=$((n + 1))
  done
done
# the buried farm (the user's: a lit room under the ground, ~40 blocks off and 8 below the eye): a stone ground x 160..240, y 4..19,
# z -40..40 with a room x 192..207, y 8..16, z 16..31 under a glowstone ceiling (y 17); the player stands on the ground at z -20
S="$S|say:/tp Bench 200.5 21 -20.5|wait:300"
for z0 in -40 -20 0 20; do
  S="$S|say:/fill 160 4 $z0 240 19 $((z0 + 19)) stone"
done
S="$S|say:/fill 160 4 40 240 19 40 stone|say:/fill 192 8 16 207 17 31 air|say:/fill 192 17 16 207 17 31 glowstone|wait:20"
n=0
for kind in zombie skeleton creeper; do
  cnt=$([ $kind = zombie ] && echo 100 || ([ $kind = skeleton ] && echo 80 || echo 70))
  for i in $(seq 1 $cnt); do
    x=$(( 192 + (n % 16) )); z=$(( 16 + (n / 16) % 16 ))
    S="$S|say:/summon $kind $x.5 8 $z.5 {PersistenceRequired:1b}"
    n=$((n + 1))
  done
done
S="$S|wait:100|quit"
client setup "$S"

FARM="8.5,9,88.5"
spot() { # name x y z look
  # FARM_ONLY="spot ...": only those spots (the set-up always runs)
  if [ -n "${FARM_ONLY:-}" ] && [[ " $FARM_ONLY " != *" $1 "* ]]; then return; fi
  # FARM_SHOT=1: a screenshot of the last frame before the client quits (GP-3 C8's picture check of the farm)
  local shot=""; [ -n "${FARM_SHOT:-}" ] && shot="|shot:$OUT/$1/shot.png|wait:5"
  client "$1" "wait:60|say:/tp Bench $2 $3 $4|wait:40|lookat:$5|wait:$FILL|lookat:$5|wait:$MEASURE$shot|quit"
}
spot plains 8.5 4 28.5 "8.5,5,-50"
spot buried 200.5 20 -20.5 "200,12,24"
spot buried_away 200.5 20 -20.5 "200,21,-80"
spot hidden_far 8.5 4 28.5 "$FARM"
spot hidden_near 8.5 4 36.5 "$FARM"
spot sealed_above 8.5 31 70.5 "8.5,6,88.5"
# the variant open to the sky: the roof and the ceiling taken off
client open_setup "wait:60|say:/fill 1 14 81 16 15 96 air|wait:60|quit"
spot open_hidden 8.5 4 28.5 "$FARM"
# (on the glass over the open farm, looking down: every mob in sight)
spot open_visible 8.5 31 88.5 "8.5,5,88.6"

kill $SPID 2>/dev/null; wait $SPID 2>/dev/null
echo "summoned: $(grep -c Summoned "$OUT/server.log"), not loaded: $(grep -c "not loaded" "$OUT/setup/client.log"), chat: $(grep -c "CHAT" "$OUT/setup/client.log")"
python3 -I "$SNAP/tools/scripts/farm_repro_sum.py" "$OUT" $MEASURE | tee "$OUT/summary.txt"
for d in "$OUT"/*/; do
  if [ -f "$d/perf.data" ]; then
    echo "== profile $(basename "$d") (main thread, self) ==" | tee -a "$OUT/summary.txt"
    sudo perf report -i "$d/perf.data" --comm mc-client --no-children --sort sym --stdio 2>/dev/null | grep -v "^#" | grep -v "^$" | head -70 | tee -a "$OUT/summary.txt"
  fi
done
rm -rf "$OUT/files/world/region.tmp"
echo "done: $OUT"
