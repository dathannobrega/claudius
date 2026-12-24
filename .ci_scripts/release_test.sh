#!/usr/bin/env bash
# Which releases reach the players at once, and which ones wait for the server: publish_release.sh and messages_check.sh in a small
# repository of their own, with an invented page of releases. It needs nothing but git, and nothing leaves this computer. That something
# new is not in the middle of an enum is checked by online/crates/protocol/tests/messages.rs
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin" "$work/repo/.ci_scripts" "$work/repo/online/crates/protocol/src" "$work/packages"
cp "$here"/publish_release.sh "$here"/messages_check.sh "$work/repo/.ci_scripts"
printf '#!/bin/sh\necho "$SIMULATION"\n' > "$work/bin/cargo"
printf '#!/bin/sh\nexec cat "%s"\n' "$work/last.txt" > "$work/bin/curl"
printf '#!/bin/sh\necho "nobody may be called: gh $*"; exit 1\n' > "$work/bin/gh"
chmod +x "$work"/bin/*
command -v sha256sum > /dev/null || printf '#!/bin/sh\nexec shasum -a 256 "$@"\n' > "$work/bin/sha256sum" && chmod +x "$work"/bin/*
export PATH="$work/bin:$PATH" GITHUB_REPOSITORY=nobody/nothing DRY_RUN=1
for name in windows-x64.zip macos.zip linux-x64.AppImage; do echo "$name" > "$work/packages/claudius-$name"; done
cd "$work/repo"
git init -q .
git config user.name test
git config user.email test@localhost

# release SIMULATION OLDEST PROTOCOL MESSAGE...   prints how it would be published. A message is "version what"
release() {
    export SIMULATION=$1
    printf 'pub const PROTOCOL_VERSION: u16 = %s;\npub const OLDEST_PROTOCOL: u16 = %s;\n' "$3" "$2" > online/crates/protocol/src/lib.rs
    shift 3
    { echo "# a comment"; printf '%s\n' "$@"; } > online/crates/protocol/messages.txt
    git add -A
    git commit -q --allow-empty -m "release"
    NUMBER=${number:-$(git rev-list --count HEAD)} COMMIT=$(git rev-parse HEAD) .ci_scripts/publish_release.sh "$work/packages" > "$work/out.txt" 2>&1 || { echo refused; return; }
    sed -n 's/^Nothing is published.* --//p' "$work/out.txt"
}

# The release becomes that of the players, by itself or on an update day
accept() { cp "$work/packages/claudius-update.txt" "$work/last.txt"; }

expect() {
    if [ "$2" != "$3" ]; then
        echo "FAILED: $1: $2 instead of $3"
        cat "$work/out.txt"
        exit 1
    fi
    echo "ok: $1: $3"
}

a="11 Fruit::Apple" b="12 Fruit::Banana" c="13 Fruit::Cherry"

printf 'claudius-update 1\nnumber 0\ncommit none\nprotocol 10\nsimulation one\n' > "$work/last.txt"
expect "the first version that can negotiate" "$(release one 11 11 "$a")" prerelease
expect "a new simulation" "$(release two 11 11 "$a")" prerelease
accept
expect "only the windows changed" "$(release two 11 11 "$a")" latest
accept
expect "a message more, and the server is still old" "$(release two 11 12 "$a" "$b")" latest
accept
grep -qx "realm 11" "$work/last.txt" || { echo "FAILED: the server may still be of version 11"; exit 1; }
expect "a second one" "$(release two 11 13 "$a" "$b" "$c")" latest
accept
expect "something new without a new version" "$(release two 11 13 "$a" "$b" "$c" "13 Fruit::Date")" refused
expect "something that the players have is different" "$(release two 11 14 "11 Fruit::Apple(i32)" "$b" "$c")" refused
expect "another order" "$(release two 11 14 "$b" "$a" "$c")" refused
# the players have 13, but nobody knows whether the server was updated since 11
expect "it needs a server of version 12" "$(release two 12 14 "$a" "$b" "$c")" prerelease
accept
expect "after that update day" "$(release two 12 15 "$a" "$b" "$c" "15 Fruit::Date")" latest
expect "it breaks with everything" "$(release two 16 16 "16 Fruit::Apple(i32)")" prerelease
expect "an old release that is built again" "$(number=1; release two 12 14 "$a" "$b" "$c")" ""
