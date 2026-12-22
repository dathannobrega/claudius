#!/bin/sh
# Checks that the same city goes on in the same way everywhere: in another process, after saving and loading, with other
# compilers and systems, and in the desktop game. Exit status 0 only if everything was equal.
#
# determinism.sh [quick|full]
#   quick   cities on two maps and two lands, a few minutes (default)
#   full    all the cities of res/maps and all kinds of lands, 100,000 ticks: more than an hour
# The environment can say:
#   OUT          folder for builds, cities and results (default: online/target/determinism). Cities in it are used again
#   CC           compiler (default cc). The others in COMPILERS, separated by commas, must give the same hashes: for example
#                COMPILERS="gcc-14,clang -arch x86_64"
#   C3_DATA      folder with the files of the original game and the `assets` of Augustus: also compares the client build, which
#                draws the city with them. Better a folder of links, so that nothing can be written in the original
#   DOCKER=1     also compares Linux with gcc and clang, of this CPU and of x86-64, in a new container claudius-online-determinism-<pid>
#   JOBS         processes at the same time (default 3)
#
# determinism.sh hashes <simrun> <folder of cities> <ticks> <output folder>
#   only writes the hashes of every city, to be compared with those of another machine with `diff -r`
#
# The same checks, shorter: cargo test -p claudius-sim-sys --release
root=$(cd "$(dirname "$0")/../.." && pwd)
JOBS=${JOBS:-3}
kinds="valley coast-northern plain-desert hills forest desert"
export JOBS

fail() {
    echo "FAILED  $*"
    failures=$((failures + 1))
}

# run_all <simrun> <folder of cities> <output folder> <ticks> <options...>: one file of hashes per city, and one for each kind
# of land that is made again, with nothing on it
run_all() {
    simrun=$1 cities=$2 to=$3 ticks=$4
    shift 4
    rm -rf "$to"
    mkdir -p "$to"
    for city in "$cities"/*.clsn; do
        basename "$city" .clsn
    done | xargs -P "$JOBS" -I NAME sh -c '
        name=$1 simrun=$2 cities=$3 to=$4; shift 4
        cd "$to" || exit 1
        "$simrun" "$cities/$name.clsn" "$@" > "$name.txt" 2> "$name.log" || echo "stopped with $?" >> "$name.txt"
        [ -s "$name.log" ] || rm -f "$name.log"
        ' run NAME "$simrun" "$cities" "$to" --ticks "$ticks" --events "$@"
    for kind in $kinds; do
        (cd "$to" && "$simrun" "land:$kind" --ticks 300 --events "$@" > "land-$kind.txt" 2> /dev/null ||
            echo "stopped with $?" >> "land-$kind.txt")
    done
}

# compare <what> <expected folder> <actual folder>
compare() {
    for file in "$2"/*.txt; do
        name=$(basename "$file" .txt)
        if grep -q stopped "$file" "$3/$name.txt"; then
            fail "$1, $name: did not get to the end, see $3/$name.log"
        elif ! cmp -s "$file" "$3/$name.txt"; then
            fail "$1, $name: first difference $(diff "$file" "$3/$name.txt" | sed -n '2p;/^>/{p;q;}' | tr '\n' ' ')"
        else
            echo "equal   $1, $name: $(tail -1 "$file")"
        fi
    done
}

if [ "$1" = hashes ]; then
    mkdir -p "$5"
    run_all "$(cd "$(dirname "$2")" && pwd)/$(basename "$2")" "$(cd "$3" && pwd)" "$(cd "$5" && pwd)" "$4" --every 100 --wars
    exit
fi

if [ -n "$C3_DATA" ] && [ ! -d "$C3_DATA/assets" ]; then
    echo "$C3_DATA has no assets: the windows never finish drawing without them" >&2
    exit 1
fi

case ${1:-quick} in
    quick)
        maps='^(Tripontium|Berenice)[.]map$' lands='coast hills'
        # to tick 10,000: past the new year, when much happens that does not in a month
        months=5 long=6000 reloading=6000 other=6000 damaged=90 ;;
    full)
        maps='[.](map|mapx|svx)$' lands=$kinds
        months=8 long=100000 reloading=50000 other=20000 damaged=300 ;;
    *)
        sed -n '2,/^root/s/^# \{0,1\}//p' "$0"
        exit 2 ;;
esac

out=${OUT:-$root/online/target/determinism}
mkdir -p "$out/cities"
out=$(cd "$out" && pwd)
failures=0

echo "== building"
"$root/online/scripts/build-simrun.sh" "$out/main" || exit 1

echo "== cities, $months months"
{
    ls "$root/res/maps" | grep -E "$maps" | sed "s|^|$root/res/maps/|"
    for kind in $lands; do echo "land:$kind"; done
} | while IFS= read -r map; do
    name=$(basename "$map" | sed 's/^land://; s/\.[a-z]*$//; s/[^A-Za-z0-9]//g')
    [ -f "$out/cities/$name.clsn" ] || printf '%s\0%s\0' "$map" "$name"
done | (cd "$out/cities" && xargs -0 -P "$JOBS" -n 2 sh -c '
    "$0/main/simrun" "$2" --rules "npc_trade=1 scenario_invasions=1" --seed 1 --build --grow "$1" --clear-rocks --stats --out "$3.clsn" \
        > "$3.txt" 2> /dev/null && echo "$3: $(sed -n "1p;3p" "$3.txt" | tr "\n" " ")"' "$out" "$months")
[ -n "$(ls "$out/cities"/*.clsn 2> /dev/null)" ] || exit 1

run="$out/results"
echo "== $long ticks in three processes"
run_all "$out/main/simrun" "$out/cities" "$run/process1" "$long" --every 1000
run_all "$out/main/simrun" "$out/cities" "$run/process2" "$long" --every 1000
run_all "$out/main/simrun" "$out/cities" "$run/process3" "$long" --every 1000 --check
compare "another process" "$run/process1" "$run/process2"
compare "another process" "$run/process1" "$run/process3"

echo "== $reloading ticks, saving and loading every 777"
run_all "$out/main/simrun" "$out/cities" "$run/straight" "$reloading" --every 1000
run_all "$out/main/simrun" "$out/cities" "$run/reloading" "$reloading" --every 1000 --reload-every 777
compare "saving and loading" "$run/straight" "$run/reloading"

echo "== $other ticks with sieges, every load after another city, and with garbage in the new memory"
run_all "$out/main/simrun" "$out/cities" "$run/short" "$other" --every 100 --wars
visit=$(ls "$out/cities"/*.clsn | tail -1)
run_all "$out/main/simrun" "$out/cities" "$run/visiting" "$other" --every 100 --wars --reload-every 333 --visit "$visit"
compare "loading after another city" "$run/short" "$run/visiting"
(
    export MallocScribble=1 MallocPreScribble=1 MALLOC_PERTURB_=165
    run_all "$out/main/simrun" "$out/cities" "$run/garbage" "$other" --every 100 --wars --check --reload-every 777
)
compare "garbage in the new memory" "$run/short" "$run/garbage"

echo "$COMPILERS" | tr ',' '\n' > "$out/compilers"
while IFS= read -r compiler; do
    [ -n "$compiler" ] || continue
    echo "== compiler $compiler"
    name=$(echo "$compiler" | sed 's/[^A-Za-z0-9.]/-/g')
    if CC=$compiler "$root/online/scripts/build-simrun.sh" "$out/$name"; then
        run_all "$out/$name/simrun" "$out/cities" "$run/$name" "$other" --every 100 --wars
        compare "$compiler" "$run/short" "$run/$name"
    else
        fail "building with $compiler"
    fi
done < "$out/compilers"

if [ -n "$DOCKER" ]; then
    echo "== Linux"
    docker run --rm --name "claudius-online-determinism-$$" -e JOBS="$JOBS" -v "$root:/src:ro" -v "$out:/out" ubuntu:24.04 sh -c '
        apt-get update -q > /dev/null
        apt-get install -qy --no-install-recommends gcc libc6-dev clang make gcc-x86-64-linux-gnu libc6-dev-amd64-cross > /dev/null
        build=/src/online/scripts/build-simrun.sh
        CC=gcc $build /b/linux-gcc
        CC=clang $build /b/linux-clang
        CC=x86_64-linux-gnu-gcc LDFLAGS=-static $build /b/linux-gcc-x86-64
        CC="clang --target=x86_64-linux-gnu" LDFLAGS=-static $build /b/linux-clang-x86-64
        for variant in linux-gcc linux-clang linux-gcc-x86-64 linux-clang-x86-64; do
            sh /src/online/scripts/determinism.sh hashes /b/$variant/simrun /out/cities '"$other"' /out/results/$variant
        done' || fail "container"
    for variant in linux-gcc linux-clang linux-gcc-x86-64 linux-clang-x86-64; do
        compare "$variant" "$run/short" "$run/$variant"
    done
fi

if [ -n "$C3_DATA" ]; then
    echo "== the desktop game: original graphics, drawing, opening windows, turning the camera"
    if "$root/online/scripts/build-simrun.sh" "$out/client" client; then
        run_all "$out/client/simrun" "$out/cities" "$run/client" "$other" --every 100 --wars --graphics "$C3_DATA" \
            --rotate-every 130 --draw-every 97 --open-windows
        compare "client" "$run/short" "$run/client"
    else
        fail "building the client"
    fi
fi

echo "== $other ticks with the sanitizers: not every processor does the same with a wrong operation"
sanitizers="-fsanitize=address,undefined,float-cast-overflow -fno-sanitize=shift-base"
if CFLAGS="-O1 -g $sanitizers" LDFLAGS=$sanitizers "$root/online/scripts/build-simrun.sh" "$out/sanitizers"; then
    export ASAN_OPTIONS=detect_leaks=0:allocator_may_return_null=1:max_allocation_size_mb=1000
    run_all "$out/sanitizers/simrun" "$out/cities" "$run/sanitizers" "$other" --every 100 --wars --reload-every 777
    compare "sanitizers" "$run/short" "$run/sanitizers"
    if grep -h 'runtime error' "$run/sanitizers"/*.log 2> /dev/null | sort | uniq -c | head -20 | grep .; then
        fail "undefined behaviour, see $run/sanitizers"
    fi

    echo "== $damaged damaged snapshots of each city, with the sanitizers"
    rm -rf "$run/damaged"
    mkdir -p "$run/damaged"
    for city in "$out/cities"/*.clsn; do
        name=$(basename "$city" .clsn)
        i=0
        while [ $i -lt "$JOBS" ]; do
            part=$((damaged / JOBS))
            "$out/sanitizers/simrun" "$city" --fuzz $part --fuzz-first $((i * part)) --fuzz-ticks 60 \
                > "$run/damaged/$name.$i.txt" 2> "$run/damaged/$name.$i.log" &
            i=$((i + 1))
        done
        wait
        if [ "$(cat "$run/damaged/$name".*.txt | grep -c ' 0 failed')" -eq "$JOBS" ]; then
            echo "refused or usable  $name"
        else
            fail "damaged snapshots of $name, see $run/damaged"
        fi
        if grep -h 'runtime error' "$run/damaged/$name".*.log | head -3 | grep .; then
            fail "undefined behaviour with $name, see $run/damaged"
        fi
    done
else
    echo "this compiler has no sanitizers: skipped"
fi

echo
if [ $failures -gt 0 ]; then
    echo "$failures checks FAILED"
    exit 1
fi
echo "everything was equal"
