#!/bin/sh
# Builds the server for Debian 13 on Intel/AMD, on any machine with Docker, and packs it with what it needs.
#
#   online/deploy/debian/package.sh OUTPUT_DIRECTORY
#
# The game of the players must be built from the same commit.
set -eu
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=$(mkdir -p "$1" && cd "$1" && pwd)
version=$(git -C "$root" describe --always --dirty --abbrev=9 --exclude '*')
docker run --rm -v "$root:/claudius:ro" -v "$out:/out" -v claudius-online-package:/build -e OWNER="$(id -u):$(id -g)" \
    -e CARGO_TARGET_DIR=/build/target -e CARGO_HOME=/build/cargo -e JOBS="${JOBS:-4}" rust:1.90-slim-trixie sh -euc '
    export PATH="$PATH:/usr/local/cargo/bin" target=x86_64-unknown-linux-gnu
    export DEBIAN_FRONTEND=noninteractive
    if [ "$(uname -m)" != x86_64 ]; then
        apt-get update -qq && apt-get install -y -qq --no-install-recommends gcc-x86-64-linux-gnu libc6-dev-amd64-cross > /dev/null
        export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc
    fi
    rustup target add $target
    cd /claudius/online
    cargo build --release --locked --jobs "$JOBS" --target $target -p claudius-world -p claudius-sim-worker
    mkdir -p /out/bin && cp /build/target/$target/release/claudius-world /build/target/$target/release/claudius-sim-worker /out/bin
    # in Linux they would belong to root, and could not be packed and removed
    chown -R "$OWNER" /out/bin'
cd "$out"
mkdir -p res online/deploy
cp -R "$root/res/maps" res/
cp -R "$root/online/config" online/
cp -R "$root/online/deploy/debian" online/deploy/
echo "$version" > VERSION
[ "$(uname)" != Darwin ] || no_attributes="--no-xattrs --no-mac-metadata"
tar ${no_attributes:-} -czf "claudius-server-$version.tar.gz" VERSION bin res online
rm -rf VERSION bin res online
echo "$out/claudius-server-$version.tar.gz"
