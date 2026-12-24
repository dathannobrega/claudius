#!/usr/bin/env bash
# Creates the release online-NUMBER with the packages of a directory and the manifest that the games read.
#
#   publish_release.sh DIRECTORY        NUMBER, COMMIT, GITHUB_REPOSITORY, and DRY_RUN to only write the manifest
#
# The game of a player can only enter a server with the same simulation and with a protocol that both understand. If that is so with
# every server and every game since the last update day, this release takes the place of the last one at once. If not, it waits as a
# "pre-release" until the server of the players is updated, see docs/online/RELEASES.md
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$1"
page="https://github.com/$GITHUB_REPOSITORY/releases"
manifest=claudius-update.txt

simulation=$(cd "$root/online" && cargo run --quiet --locked -p claudius-sim-id)
constant() { grep -oE "$1: u16 = [0-9]+" "$root/online/crates/protocol/src/lib.rs" | grep -oE '[0-9]+$'; }
protocol=$(constant PROTOCOL_VERSION)
oldest=$(constant OLDEST_PROTOCOL)
test -n "$simulation" && test -n "$protocol" && test -n "$oldest"

last=$(mktemp)
curl -fsSL --retry 3 "$page/latest/download/$manifest" > "$last" 2> /dev/null || true
value() { sed -n "s/^$1 //p" "$last"; }
if [ "$(value number)" ] && [ "$(value number)" -ge "$NUMBER" ]; then
    echo "The last release is $(value number): there is nothing to publish"
    exit 0
fi

# The server of the players may be any of those since the last update day: `realm` is the protocol of the first one. The releases
# before this line existed only spoke their own
realm=$(value realm)
realm=${realm:-$(value protocol)}
if [ "$(value simulation)" = "$simulation" ] && [ "$oldest" -le "${realm:-0}" ]; then
    "$root/.ci_scripts/messages_check.sh" "$last"
    kind=--latest
    echo "The same simulation as the last release, and a server of protocol $realm still understands this game: the games replace"
    echo "themselves with this one"
else
    kind=--prerelease
    realm=$protocol
    echo "Another simulation, or a protocol that is too new for the server: it waits until the server is updated"
fi

line() { echo "file $1 $(wc -c < "$2" | tr -d ' ') $(sha256sum "$2" | cut -d' ' -f1) $2"; }
{
    echo "claudius-update 1"
    echo "number $NUMBER"
    echo "commit $COMMIT"
    echo "protocol $protocol"
    echo "oldest $oldest"
    echo "realm $realm"
    echo "simulation $simulation"
    line windows-x64 claudius-windows-x64.zip
    line macos claudius-macos.zip
    line linux-x64 claudius-linux-x64.AppImage
} > "$manifest"
cat "$manifest"

cat > ../notes.md <<NOTES
**Windows:** \`claudius-windows-x64.zip\`, extract it to a folder and open \`augustus.exe\`. **macOS:** \`claudius-macos.dmg\`, drag the game
to Applications. **Linux:** \`claudius-linux-x64.AppImage\`, make it executable. The game asks for the folder of your Caesar III.
From then on it replaces itself with each new version.

**Windows:** \`claudius-windows-x64.zip\`, extraia numa pasta e abra \`augustus.exe\`. **macOS:** \`claudius-macos.dmg\`, arraste o jogo para
Aplicativos. **Linux:** \`claudius-linux-x64.AppImage\`, torne executável. O jogo pergunta a pasta do seu Caesar III. Depois disso ele
se atualiza sozinho a cada versão nova.

The server is \`claudius-server-debian-x64.tar.gz\`. Commit $COMMIT, protocol $protocol, simulation $simulation.
NOTES
if [ -n "${DRY_RUN:-}" ]; then
    echo "Nothing is published. It would be: online-$NUMBER $kind"
    exit 0
fi
gh release create "online-$NUMBER" --repo "$GITHUB_REPOSITORY" --target "$COMMIT" --title "Claudius Online $NUMBER" \
    --notes-file ../notes.md "$kind" claudius-*
