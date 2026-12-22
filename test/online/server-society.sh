#!/bin/sh
# Two governors get to know each other on a real server: see "Two governors and a real server" in README.md.
#
#   test/online/server-society.sh <build> <directory with the original game> <server> <work directory>
set -eu
[ $# -eq 4 ] || { sed -n '2,4p' "$0"; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$4"
work=$(cd "$4" && pwd)
play() {
    sed -e "s|@SERVER@|$3|" "$here/scripts/server-society-$4.txt" > "$work/$4.txt"
    python3 "$here/play.py" "$1" "$2" "$work/$4.txt" --work "$work/games" --home "$work/$5" --screens "$work/screens" \
        --timeout 550
}
play "$1" "$2" "$3" founding livia
play "$1" "$2" "$3" offer lucius
play "$1" "$2" "$3" answer livia
play "$1" "$2" "$3" friends lucius
