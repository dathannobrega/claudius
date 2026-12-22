#!/bin/sh
# Plays with the user interface, see online/crates/sim-sys/testkit/ui_player.c. Compares single player games with those of
# Augustus, and checks that in an online city the interface changes nothing on its own.
#
# ui-test.sh <directory with the original game> <work dir> [actions per game, default 1000] [games of each kind, default 3]
#   UPSTREAM  commit of Augustus to compare with (default a7d3201db)
#   CFLAGS    added at the end, e.g. "-fsanitize=address,undefined -fno-sanitize-address-use-after-scope". Augustus reads out
#             of bounds in the window of the entertainment advisor and stops there, so the games then count as different:
#             look for messages in ours.log and online.log
#   JOBS      default 3
# It only reads the original game: every run works on a copy. The work dir needs about 700 MB, less where copies are free.
set -e
game=$(cd "$1" && pwd)
mkdir -p "$2"
work=$(cd "$2" && pwd)
actions=${3:-1000}
games=${4:-3}
upstream=${UPSTREAM:-a7d3201db}
root=$(cd "$(dirname "$0")/../.." && pwd)
testkit=$root/online/crates/sim-sys/testkit

# build <sources> <output dir> <flags>
build() {
    mkdir -p "$2"
    files=$(tr ' ")' '\n\n\n' < "$1/CMakeLists.txt" | sed -n 's|^.*${PROJECT_SOURCE_DIR}/\(.*\.c\)$|\1|p' | sort -u |
        grep -E '^(src/|ext/(tinyfiledialogs|spng|sxml|zip))' |
        grep -E -v '^src/(online/client/|platform/|game/file_io\.c)')
    files="$files src/platform/file_manager.c src/platform/file_manager_cache.c src/platform/prefs.c"
    files="$files src/platform/user_path.c"
    {
        # what malloc leaves in the unused bytes of a saved game must not count as a difference
        printf 'FLAGS=-std=gnu99 -O2 -w -fsigned-char -DNDEBUG -include %s/zero_malloc.h' "$testkit"
        printf ' -I%s/src -I%s/ext -I%s/ext/easyav1_dummy -I%s/src %s %s\n' "$1" "$1" "$1" "$root" "$3" "$CFLAGS"
        objects=
        rules=
        for file in $files; do
            object=$(printf %s "$file" | tr '/' '_').o
            rename=
            if [ "$file" = src/online/command.c ]; then
                rename=-Dcommand_send=real_command_send
            fi
            objects="$objects $object"
            rules="$rules$object: $1/$file
	\$(CC) \$(FLAGS) $rename -MMD -c $1/$file -o $object
"
        done
        rules="${rules}ui_player.o: $testkit/ui_player.c
	\$(CC) \$(FLAGS) -MMD -c $testkit/ui_player.c -o ui_player.o
"
        printf 'ui_player:%s ui_player.o\n\t$(CC) $(FLAGS) $^ -lm -o ui_player\n%s\n-include *.d\n' "$objects" "$rules"
    } > "$2/Makefile"
    make -s -C "$2" -j"${JOBS:-3}" ui_player
}

# play <program> <name> <map> <seed> <town> [online]
play() {
    rm -rf "$work/game-$2"
    mkdir -p "$work/game-$2"
    # copies that share the disk space, where the file system can
    for file in "$game"/*.sg2 "$game"/*.555 "$game"/*.eng "$game"/*.emp "$game"/555 "$game"/*.map "$root"/res/maps/*.map \
        "$root/res/assets"; do
        if [ -e "$file" ]; then
            cp -cR "$file" "$work/game-$2/" 2>/dev/null || cp -R "$file" "$work/game-$2/"
        fi
    done
    (cd "$work/game-$2" && "$1" "$work/game-$2" "$3" "$4" "$actions" "$work/$2.txt" "$5" $6 > "$work/$2.log" 2>&1) ||
        { echo "FAILED: $2 in $3 with seed $4, see $work/$2.txt and $work/$2.log"; failed=1; }
    rm -rf "$work/game-$2"
}

if [ ! -f "$work/upstream/CMakeLists.txt" ]; then
    mkdir -p "$work/upstream"
    git -C "$root" archive "$upstream" src ext CMakeLists.txt | tar -x -C "$work/upstream"
fi
build "$work/upstream" "$work/build-upstream" ""
build "$root" "$work/build-ours" -DOURS

# the constructions of the city of tests/commands.rs, with numbers instead of names
awk 'FNR == NR {
        if (match($0, /BUILDING_[A-Z0-9_]+/)) {
            name = substr($0, RSTART, RLENGTH)
            if (match($0, /= *[0-9]+/)) { value = substr($0, RSTART + 1, RLENGTH - 1) + 0 }
            if (!(name in type)) { type[name] = value++ }
        }
        next
    }
    { sub(/#.*/, "") }
    $2 == "CONSTRUCT" { print $1, type["BUILDING_" $3], $4, $5, $6, $7 }' \
    "$root/src/building/type.h" "$root/online/crates/sim-sys/tests/scripts/tripontium.txt" > "$work/town.txt"
: > "$work/nothing.txt"

failed=0
seed=1
while [ "$seed" -le "$games" ]; do
    for map in Tripontium Berenice; do
        town=$work/town.txt
        [ "$map" = Tripontium ] || town=$work/nothing.txt
        play "$work/build-upstream/ui_player" upstream "$map" "$seed" "$town"
        play "$work/build-ours/ui_player" ours "$map" "$seed" "$town"
        if cmp "$work/upstream.txt" "$work/ours.txt"; then
            echo "$map, seed $seed: $(grep -c '^city' "$work/ours.txt") equal cities; $(tail -1 "$work/ours.txt")"
        else
            echo "DIFFERENT from Augustus: $map with seed $seed"
            failed=1
        fi
        grep COMMANDS "$work/ours.log" || true
        play "$work/build-ours/ui_player" online "$map" "$seed" "$town" online
        echo "$map online, seed $seed: $(grep -c 'THE INTERFACE CHANGED' "$work/online.txt") changes by the interface;" \
            "$(tail -1 "$work/online.txt")"
        grep COMMANDS "$work/online.log" || true
    done
    seed=$((seed + 1))
done
exit $failed
