#!/bin/bash
# usage: mem.sh rust|electron  -> PSS (MB) of the whole process tree after opening the PDF page
export DISPLAY=:99 PROJECT_NOTES_USER_DATA=/tmp/claude-0/s/383710350048/scratchpad/demo/ud
unset WAYLAND_DISPLAY
cd /home/user/Project-Notes
if [ "$1" = rust ]; then rust/target/release/project-notes >/dev/null 2>&1 & else
  node_modules/electron/dist/electron out/main/index.js --no-sandbox --ozone-platform=x11 --user-data-dir=$PROJECT_NOTES_USER_DATA >/dev/null 2>&1 & fi
PID=$!
sleep 6; xdotool search --name "Project Notes" windowfocus 2>/dev/null; xdotool mousemove 290 250 click 1; sleep 6
pids=$(pstree -pT $PID | grep -o '([0-9]*)' | tr -d '()')
tot=0; for p in $pids; do v=$(awk '/^Pss:/{print $2}' /proc/$p/smaps_rollup 2>/dev/null); tot=$((tot+${v:-0})); done
echo "$1: $(echo $pids | wc -w) Prozesse, PSS $((tot/1024)) MB"
import -window root /tmp/claude-0/s/383710350048/scratchpad/mem-$1.png
kill $PID; sleep 1; pkill -P $PID 2>/dev/null; wait 2>/dev/null
