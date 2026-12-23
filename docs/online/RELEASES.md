# Releases, and how the game replaces itself

## What happens by itself

1. Something reaches `master` and the tests of `online.yml` pass.
2. `release.yml` makes the packages for Windows, macOS and Linux and that of the server, all from the same commit, and checks that
   a program that runs can replace itself on the three systems.
3. It creates the release `online-NUMBER`, where the number is that of commits. `claudius-update.txt` says what is in it: number,
   protocol, simulation, and the size and SHA-256 of each package.
4. **If the simulation and the protocol are those of the last release**, it becomes the last one, and the games of the players offer
   it the next time that they open. **If not, it waits as a pre-release**: a game can only enter a server with its own simulation,
   so whoever took it would stay outside until the server is updated.

## Update day: a new simulation

The realm and the games change together. With the number of the pre-release that waits:

1. Install `claudius-server-debian-x64.tar.gz` of that release in the server, see `online/deploy/debian/install.sh`. It makes a copy of
   the database first.
2. `gh release edit online-NUMBER --prerelease=false --latest`

From that moment a game that tries to enter hears that the server needs the new version, with a button to get it. Between the two
steps it hears that the server has another version.

## In the game

- It looks once, when the main menu opens (`look_for_updates` in `online.ini`, a checkbox in the window), and when a server refuses
  its version. It asks, and nothing is downloaded before the player says yes. Who says "later" keeps a sign in the menu.
- Only the packages of `release.yml` do this. A game that somebody compiled has the number 0 and never looks
  (`-DONLINE_RELEASE=N` and `-DONLINE_RELEASES_PAGE=address` for who publishes a game of their own).
- What is trusted: the certificate of GitHub, and the SHA-256 in the manifest that comes from there. The packages have no signature of
  their own: whoever could publish in the repository could reach every player.
- The new files are unpacked in `.claudius-update` beside the game and checked before the first one is moved. If one can not be
  replaced all of them go back, and if the computer goes off halfway they go back the next time that the game opens.
- Files that are not in the package stay: saved games, `augustus.ini`, a Caesar III in the same folder.
- It can not replace itself if it cannot write where it is (a disk image, a folder of the system) or if the system installed it
  (Flatpak). Then it says so, and opens the page of the release.

Code: `online/crates/update` (download, check, replace), `online/crates/net/src/update.rs` and `src/online/client/update.h` (for C),
`src/online/client/updater.c` (when), `src/window/online/update.c` (the window).

## How to try it

```sh
cargo test -p claudius-update                                # in online/: a program replaces itself while it runs
python3 test/online/play.py build-fake <game> test/online/scripts/screens-update.txt
# the real game, on a Mac: two builds with -DONLINE_UI_SCRIPT=ON, and -DONLINE_RELEASE=1 and =2
python3 test/online/update_test.py old/augustus.app new/augustus.app <copy of the original game> <work directory>
```
