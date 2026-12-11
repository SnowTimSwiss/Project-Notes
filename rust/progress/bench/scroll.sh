#!/bin/bash
# usage: scroll.sh rust|electron → CPU-Sekunden für 80 Mausrad-Schritte über der Seite (hin und zurück)
S=${BENCH_DIR:-/tmp/pn-bench}
export DISPLAY=:99; unset WAYLAND_DISPLAY
who=$1; ud=$S/ud-$who
cd /home/user/Project-Notes
if [ $who = rust ]; then PN_NOMSAA=$NOMSAA PROJECT_NOTES_USER_DATA=$ud rust/target/release/project-notes >/dev/null 2>&1 &
else node_modules/electron/dist/electron out/main/index.js --no-sandbox --ozone-platform=x11 --user-data-dir=$ud >/dev/null 2>&1 & fi
PID=$!
sleep 5; xdotool mousemove 300 190 click 1; sleep 3
pids=$(pstree -pT $PID | grep -o '([0-9]*)' | tr -d '()')
ticks() { s=0; for p in $pids; do v=$(awk '{print $14+$15}' /proc/$p/stat 2>/dev/null); s=$((s+${v:-0})); done; echo $s; }
xdotool mousemove 900 500
c0=$(ticks); t0=$(date +%s%N)
for i in $(seq 1 40); do xdotool click 5; sleep 0.03; done
for i in $(seq 1 40); do xdotool click 4; sleep 0.03; done
sleep 1
c1=$(ticks); t1=$(date +%s%N)
echo "$(python3 -c "print(($c1-$c0)/100)") $(( (t1-t0)/1000000 ))"
kill $PID; sleep 1; pkill -P $PID 2>/dev/null; pkill -f "user-data-dir=$ud" 2>/dev/null; wait 2>/dev/null
