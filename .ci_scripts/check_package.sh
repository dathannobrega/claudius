#!/usr/bin/env bash
# Whether a package has the online game, the pictures and the number of its release. Without Rust, cmake would leave the online
# game out and say nothing.
#
#   check_package.sh windows|macos|linux FILE        ONLINE_RELEASE=number
set -euo pipefail
system=$1
package=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
case "$system" in
    windows) 7z x -bso0 "$package"; program=augustus.exe; assets=assets; test -f SDL2.dll; test -f SDL2_mixer.dll ;;
    macos) ditto -x -k "$package" .; program=augustus.app/Contents/MacOS/augustus; assets=augustus.app/Contents/Resources/assets
        codesign --verify --deep --strict augustus.app ;;
    linux) chmod +x "$package"; "$package" --appimage-extract > /dev/null; program=squashfs-root/usr/bin/augustus
        assets=squashfs-root/usr/share/augustus-game/assets ;;
esac
grep -aq "claudius-update.txt" "$program" || { echo "$program has no online game"; exit 1; }
test -d "$assets/Graphics" || { echo "there are no pictures in $assets"; exit 1; }
[ "${ONLINE_RELEASE:-0}" -gt 0 ] || { echo "the release has no number"; exit 1; }
echo "$(basename "$package"): $(find . -type f | wc -l) files, release $ONLINE_RELEASE"
