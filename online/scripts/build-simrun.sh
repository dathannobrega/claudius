#!/bin/sh
# Builds `simrun`, the test driver of the simulation, with nothing but a C compiler and make. For comparing compilers,
# systems and CPUs, where installing Rust is too much. The list of files and the flags are those of sim-sys/build.rs.
#
# build-simrun.sh <output dir> [client]
#   CC      compiler (default cc)
#   CFLAGS  added at the end, so they win (e.g. "-O1 -fsanitize=address,undefined")
#   LDFLAGS
#   JOBS    default 3
# With `client`, the engine is compiled as in the desktop game: it loads the original graphics. See testkit/client_platform.c
set -e
out=$1
kind=${2:-headless}
root=$(cd "$(dirname "$0")/../.." && pwd)
testkit=online/crates/sim-sys/testkit
mkdir -p "$out"
out=$(cd "$out" && pwd)

files=$(tr ' ")' '\n\n\n' < "$root/CMakeLists.txt" | sed -n 's|^.*${PROJECT_SOURCE_DIR}/\(.*\.c\)$|\1|p' | sort -u |
    grep -E '^(src/|ext/(tinyfiledialogs|spng|sxml|zip))' | grep -v '^src/online/client/' |
    grep -E -v '^src/platform/' || true)
files="$files src/platform/file_manager.c src/platform/file_manager_cache.c src/platform/log.c src/platform/prefs.c"
files="$files src/platform/user_path.c src/online/headless_platform.c src/online/image_groups.c src/online/sim_headless.c"
files="$files $testkit/citygen.c $testkit/battle.c $testkit/simrun.c"
case $(${CC:-cc} -dumpmachine) in
    *mingw*) LDFLAGS="$LDFLAGS -static -lole32 -lcomdlg32" ;; # and no fork() for --fuzz
    *) files="$files $testkit/fuzz.c" ;;
esac
defines="-DNDEBUG"
if [ "$kind" = client ]; then
    files="$files $testkit/client_platform.c"
    defines="$defines -DTESTKIT_CLIENT"
else
    defines="$defines -DCLAUDIUS_HEADLESS"
fi

{
    printf 'CC=%s\n' "${CC:-cc}"
    printf 'FLAGS=-std=gnu99 -O2 -w -ffp-contract=off -fsigned-char -fwrapv -fno-strict-aliasing %s -I%s/src -I%s/ext -I%s/ext/easyav1_dummy %s\n' \
        "$defines" "$root" "$root" "$root" "$CFLAGS"
    objects=
    rules=
    for file in $files; do
        object=$(printf %s "$file" | tr '/' '_').o
        objects="$objects $object"
        rules="$rules$object: $root/$file
	\$(CC) \$(FLAGS) -MMD -c $root/$file -o $object
"
    done
    printf 'simrun:%s\n\t$(CC) $(FLAGS) $^ %s -lm -o simrun\n' "$objects" "$LDFLAGS"
    printf '%s\n-include *.d\n' "$rules"
} > "$out/Makefile"
make -s -C "$out" -j"${JOBS:-3}" simrun
