#!/bin/bash
# usage: start.sh rust|electron → ms bis Fenster da, ms bis Oberfläche gezeichnet
S=${BENCH_DIR:-/tmp/pn-bench}
export DISPLAY=:99; unset WAYLAND_DISPLAY
who=$1; ud=$S/ud-$who
cd /home/user/Project-Notes
empty=$(import -window root -crop 300x40+0+110 png:- | md5sum)
t0=$(date +%s%N)
if [ $who = rust ]; then PROJECT_NOTES_USER_DATA=$ud rust/target/release/project-notes >/dev/null 2>&1 &
else node_modules/electron/dist/electron out/main/index.js --no-sandbox --ozone-platform=x11 --user-data-dir=$ud >/dev/null 2>&1 & fi
PID=$!
until xdotool search --name "Project Notes" >/dev/null 2>&1; do sleep 0.01; done
t1=$(date +%s%N)
# Oberfläche steht, wenn in der Notizbuchspalte "BENCH" erscheint (Bildausschnitt ändert sich und bleibt)
prev=""; n=0; t2=0
for i in $(seq 1 400); do
  h=$(import -window root -crop 300x40+0+110 png:- | md5sum)
  if [ "$h" != "$empty" ]; then
    if [ "$h" = "$prev" ]; then n=$((n+1)); else n=0; t2=$(date +%s%N); fi
    [ $n -ge 3 ] && break
  fi
  prev=$h
done
echo "$(( (t1-t0)/1000000 )) $(( (t2-t0)/1000000 ))"
kill $PID; sleep 1; pkill -P $PID 2>/dev/null; pkill -f "user-data-dir=$ud" 2>/dev/null; wait 2>/dev/null
xsetroot -solid black 2>/dev/null; sleep 0.5
