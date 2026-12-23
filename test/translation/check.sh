#!/bin/sh
# Checks the texts of the online game in English, Spanish and Portuguese, in seconds and without the game or its data:
# none is missing, empty or still in English, all have the same %1..%3, well written plurals and only letters that the
# original fonts have, and every language of the game has room in the buffer of translation.c.
#
# check.sh                      says everything that is wrong, and fails if there is something
# check.sh --report [percent]   the texts that are much longer than the English one, to look for them on the screens
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
build=$(mktemp -d)
trap 'rm -rf "$build"' EXIT
# language_choice.c needs the options of the game
sources=$(find "$root/src/translation" -name '*.c' ! -name language_choice.c)
# shellcheck disable=SC2086 # one word for each file
"${CC:-cc}" -std=c99 -Wall -I"$root/src" -I"$root/res" -o "$build/check" "$root/test/translation/check.c" \
    $sources "$root"/src/core/encoding*.c "$root/src/core/string.c" "$root/src/core/calc.c" "$root/src/graphics/font.c" -lm
"$build/check" "$root/src/translation/translation.h" "$@"
