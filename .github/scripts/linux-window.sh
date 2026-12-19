#!/bin/sh
# Starts the Iruist window on a virtual X screen and checks it is drawn: the panel is
# light or dark but never black (an empty screen is black, 16 in video range).
# Run under xvfb-run. Writes window.png, window-tree.txt and gui.log.
set -u
luma() {
    ffmpeg -hide_banner -i "$1" -vf signalstats,metadata=print:key=lavfi.signalstats.YAVG -f null - 2>&1 | sed -n 's/.*YAVG=//p'
}
iruist > gui.log 2>&1 &
app=$!
drawn=0
for i in $(seq 1 8); do    # 16 s at most
    sleep 2
    ffmpeg -loglevel error -y -f x11grab -video_size 1400x900 -i "$DISPLAY" -frames:v 1 window.png
    y=$(luma window.png)
    web=$(ps -eo etimes,args | awk '/WebKitWebProcess/ && !/awk/ {print $1 "s"}' | tr '\n' ' ')
    echo "after $((i * 2)) s: brightness $y, page processes: ${web:-none}"
    if awk -v y="$y" 'BEGIN { exit !(y > 24) }'; then drawn=1; break; fi
done
xwininfo -root -tree > window-tree.txt 2>&1
alive=0
kill -0 "$app" 2>/dev/null && alive=1 && kill "$app"
echo "app running: $alive, window drawn: $drawn"
command -v bwrap >/dev/null && echo "bwrap: $(command -v bwrap)"
sudo -n dmesg 2>/dev/null | grep -iE 'apparmor="DENIED"|bwrap|segfault|WebKit' | tail -n 5
[ "$alive" = 1 ] && [ "$drawn" = 1 ]
