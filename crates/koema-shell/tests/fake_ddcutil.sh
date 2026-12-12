#!/bin/sh
# A fake `ddcutil` for tests. It is reached through a link in a folder of the test's own, and
# that folder says what it does: `detect` is what `detect --terse` prints; `bus-N` holds the
# brightness of the monitor on bus N and `max-N` its maximum (100 without it); `sleep` holds
# how long each run takes; `fail` makes every run fail; `hang` makes every run take longer than anyone waits. Each
# run is recorded in `calls`. It never touches a real monitor.
dir=$(dirname "$0")
echo "$*" >> "$dir/calls"
[ -f "$dir/hang" ] && sleep 15
[ -f "$dir/sleep" ] && sleep "$(cat "$dir/sleep")"
[ -f "$dir/fail" ] && exit 1
case "$*" in
"detect --terse")
    cat "$dir/detect"
    ;;
"--bus "*" getvcp 10 --terse")
    if [ ! -f "$dir/bus-$2" ]; then
        echo "No monitor detected on bus /dev/i2c-$2"
        exit 1
    fi
    max=100
    [ -f "$dir/max-$2" ] && max=$(cat "$dir/max-$2")
    echo "VCP 10 C $(cat "$dir/bus-$2") $max"
    ;;
"--bus "*" --noverify setvcp 10 "*)
    [ -f "$dir/bus-$2" ] || exit 1
    echo "$6" > "$dir/bus-$2"
    ;;
*)
    exit 2
    ;;
esac
