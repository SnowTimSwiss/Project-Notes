#!/bin/bash
# usage: run.sh rust|electron  → eine Zeile: start_fenster_ms seite_ms pss_mb cpu_idle_pct procs
S=${BENCH_DIR:-/tmp/pn-bench}
export DISPLAY=:99; unset WAYLAND_DISPLAY
who=$1; ud=$S/ud-$who
rm -rf "$ud/Local Storage" "$ud/Cache" "$ud/GPUCache" 2>/dev/null
python3 -c "import json;p='$ud/settings.json';d=json.load(open(p));d.pop('ui',None);json.dump(d,open(p,'w'))"
cd /home/user/Project-Notes
t0=$(date +%s%N)
if [ $who = rust ]; then PROJECT_NOTES_USER_DATA=$ud rust/target/release/project-notes >/dev/null 2>&1 &
else node_modules/electron/dist/electron out/main/index.js --no-sandbox --ozone-platform=x11 --user-data-dir=$ud >/dev/null 2>&1 & fi
PID=$!
xdotool search --sync --name "Project Notes" >/dev/null 2>&1
t1=$(date +%s%N)
# warten bis die Oberfläche steht (Seitenliste zeigt "Bench")
sleep 4
xdotool search --name "Project Notes" windowactivate 2>/dev/null
# Seite öffnen: Klick in die Seitenliste, Zeit bis sich der Bildinhalt nicht mehr ändert
before=$(import -window root -crop 900x700+480+150 png:- | md5sum)
t2=$(date +%s%N)
xdotool mousemove 300 190 click 1
prev=""; stable=0; t3=$t2
for i in $(seq 1 200); do
  h=$(import -window root -crop 900x700+480+150 png:- | md5sum)
  now=$(date +%s%N)
  if [ "$h" = "$prev" ] && [ "$h" != "$before" ]; then stable=$((stable+1)); else stable=0; t3=$now; fi
  prev=$h; [ $stable -ge 3 ] && break
done
sleep 3
pids=$(pstree -pT $PID | grep -o '([0-9]*)' | tr -d '()')
tot=0; for p in $pids; do v=$(awk '/^Pss:/{print $2}' /proc/$p/smaps_rollup 2>/dev/null); tot=$((tot+${v:-0})); done
ticks() { s=0; for p in $pids; do v=$(awk '{print $14+$15}' /proc/$p/stat 2>/dev/null); s=$((s+${v:-0})); done; echo $s; }
c0=$(ticks); sleep 10; c1=$(ticks)
cpu=$(python3 -c "print(round(($c1-$c0)/100/10*100,2))")
import -window root $S/shot-$who.png
echo "$(( (t1-t0)/1000000 )) $(( (t3-t2)/1000000 )) $((tot/1024)) $cpu $(echo $pids | wc -w)"
kill $PID; sleep 1; pkill -P $PID 2>/dev/null; pkill -f "user-data-dir=$ud" 2>/dev/null; wait 2>/dev/null
