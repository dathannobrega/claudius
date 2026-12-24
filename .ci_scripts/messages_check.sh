#!/usr/bin/env bash
# The games that the players have must understand the next server, and the next games the server that is there. This fails if the
# messages changed in a way that breaks them although OLDEST_PROTOCOL says that they still get along.
#
#   messages_check.sh MANIFEST        claudius-update.txt of the last release. If it is empty there is nothing to compare with
#
# online/crates/protocol/messages.txt says since which version each message exists. What the last release already had must still be
# there, in the same order, and what is new must belong to a newer version. See docs/online/RELEASES.md
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
list=online/crates/protocol/messages.txt
value() { sed -n "s/^$1 //p" "$manifest"; }
number() { grep -oE "$1: u16 = [0-9]+" "$root/online/crates/protocol/src/lib.rs" | grep -oE '[0-9]+$'; }

manifest=$1
if [ ! -s "$manifest" ]; then
    echo "There is no last release to compare the messages with"
    exit 0
fi
last=$(value protocol)
commit=$(value commit)
oldest=$(number OLDEST_PROTOCOL)
if [ "$oldest" -gt "$last" ]; then
    echo "The last release speaks version $last of the protocol, and from now on $oldest is the oldest: everybody is updated on the same day"
    exit 0
fi

git -C "$root" cat-file -e "$commit^{commit}" 2> /dev/null || git -C "$root" fetch --quiet --depth 1 origin "$commit"
before=$(git -C "$root" show "$commit:$list" | grep -v '^#')
now=$(grep -v '^#' "$root/$list" | awk -v last="$last" '$1 <= last')
if ! difference=$(diff <(echo "$before") <(echo "$now")); then
    echo "The players have version $last of the protocol, and this is not the same any more (<: what they have, >: what is here):"
    echo "$difference"
    echo "What is new needs a larger PROTOCOL_VERSION (now $(number PROTOCOL_VERSION)), and what they have cannot change. If it has to, raise"
    echo "OLDEST_PROTOCOL as well: then the server and the games are updated on the same day."
    exit 1
fi
echo "The games and the server of version $last understand these messages"
