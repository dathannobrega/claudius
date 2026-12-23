#!/bin/sh
# A whole siege between two games and a real server: see "A siege between two games" in README.md.
#
#   test/online/server-siege.sh <build> <directory with the original game> <server> <work directory>
set -eu
[ $# -eq 4 ] || { sed -n '2,4p' "$0"; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$4"
work=$(cd "$4" && pwd)
rm -f "$work/defender-ready"
play() {
    sed -e "s|@SERVER@|$3|" -e "s|@DIR@|$work|" "$here/scripts/server-siege-$4.txt" > "$work/$4.txt"
    python3 "$here/play.py" "$1" "$2" "$work/$4.txt" --work "$work/games" --home "$work/$4" --screens "$work/screens" \
        --timeout 1800
}
play "$1" "$2" "$3" defender &
defender=$!
result=0
play "$1" "$2" "$3" attacker || result=1
wait $defender || result=1
exit $result
