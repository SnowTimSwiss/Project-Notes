#!/bin/bash
# usage: [BIN=pfad] heavy.sh → Bildzeiten der Rust-Fassung auf der Stress-Seite (mkheavy.py) je Phase:
# Bilder, Median/95-%/Max der App-Zeit pro Bild (Aufbau+Zerlegen+Zeichnen, ohne Anzeigen), CPU-Sekunden
S=${BENCH_DIR:-/tmp/pn-bench}
export DISPLAY=:99; unset WAYLAND_DISPLAY
ud=$S/ud-rust-heavy; log=$S/heavy-frames.txt
cd /home/user/Project-Notes
# Jedes Mal frisch: die App merkt sich Zoom und Scrollposition der Seite.
BENCH_DIR=$S python3 rust/progress/bench/mkheavy.py >/dev/null
PROJECT_NOTES_TRACE_FRAMES=1 PROJECT_NOTES_USER_DATA=$ud ${BIN:-rust/target/release/project-notes} 2>$log &
PID=$!
sleep 4
W=$(xdotool search --name "Project Notes" | head -1); xdotool windowfocus $W
ticks() { awk '{print $14+$15}' /proc/$PID/stat; }
phase() { # name, befehle…
  local name=$1; shift
  local l0=$(grep -c '^\[bild\]' $log) c0=$(ticks) t0=$(date +%s%N)
  "$@"
  local t1=$(date +%s%N) c1=$(ticks)
  tail -n +1 $log | grep '^\[bild\]' | tail -n +$((l0+1)) | python3 -c "
import sys
f=[sum(map(float,l.split()[1:4])) for l in sys.stdin]
f.sort(); n=len(f)
q=lambda p: f[min(n-1,int(p*n))] if n else 0
print(f'%-10s %4d Bilder  Median %6.2f ms  95%%: %6.2f ms  Max %7.2f ms  CPU %.2f s  Dauer %.1f s' % ('$name', n, q(.5), q(.95), f[-1] if n else 0, ($c1-$c0)/100, ($t1-$t0)/1e9))"
}
open_page() { xdotool mousemove 300 190 click 1; sleep 4; }
scroll() { xdotool mousemove 900 500; for i in $(seq 1 40); do xdotool click 5; sleep 0.03; done; for i in $(seq 1 40); do xdotool click 4; sleep 0.03; done; sleep 1; }
zoom() { xdotool mousemove 900 500 keydown ctrl; for i in $(seq 1 10); do xdotool click 5; sleep 0.05; done; for i in $(seq 1 10); do xdotool click 4; sleep 0.05; done; xdotool keyup ctrl; sleep 1; }
write() { for k in $(seq 1 5); do y=$((300+k*40)); xdotool mousemove 520 $y mousedown 1; for j in $(seq 1 60); do xdotool mousemove $((520+j*4)) $((y + (j%7)*3)); sleep 0.008; done; xdotool mouseup 1; sleep 0.3; done; sleep 1; }
idle() { sleep 3; }
phase Öffnen open_page
phase Leerlauf idle
phase Scrollen scroll
phase Zoomen zoom
phase Schreiben write
kill $PID; wait $PID 2>/dev/null; true
