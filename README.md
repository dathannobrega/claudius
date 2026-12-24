<p align="center">
  <img src="docs/images/claudius.jpg" alt="Claudius" width="100%">
</p>

<h3 align="center">One empire. Every city has a governor.</h3>

<p align="center">
  A persistent online world for <em>Caesar III</em>: your city goes on in an empire shared with other players,<br>
  where you trade, make alliances, march and build together.
</p>

<p align="center">
  <a href="https://github.com/dathannobrega/claudius/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/dathannobrega/claudius?label=download&color=54163a"></a>
  <a href="https://github.com/dathannobrega/claudius/actions/workflows/online.yml"><img alt="Tests" src="https://img.shields.io/github/actions/workflow/status/dathannobrega/claudius/online.yml?branch=master&label=tests"></a>
  <a href="LICENSE.txt"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-b8863b"></a>
</p>

<p align="center">
  <a href="#download">Download</a> ·
  <a href="#what-you-do-in-it">The game</a> ·
  <a href="#run-your-own-empire">Run a server</a> ·
  <a href="#build-it">Build it</a> ·
  <a href="README.pt-BR.md">Português</a>
</p>

---

## Download

| System | Package |
| --- | --- |
| **Windows** 10 or later, 64 bits | [claudius-windows-x64.zip](https://github.com/dathannobrega/claudius/releases/latest/download/claudius-windows-x64.zip) |
| **macOS**, Intel or Apple silicon | [claudius-macos.dmg](https://github.com/dathannobrega/claudius/releases/latest/download/claudius-macos.dmg) |
| **Linux** 64 bits | [claudius-linux-x64.AppImage](https://github.com/dathannobrega/claudius/releases/latest/download/claudius-linux-x64.AppImage) |

**You need your own copy of Caesar III** ([GOG](https://www.gog.com/game/caesar_3), [Steam](https://store.steampowered.com/app/517790/Caesar_3/)
or the old CD). Claudius has none of its files.

1. Open Claudius and choose the folder where Caesar III is.
2. In the menu, enter **Online empire**, write the address of a server and your name as governor.
3. Choose a place on the map and found your city.

There is no password: your computer keeps a key that is yours. From then on the game offers each new version by itself.
More in [Running Claudius](doc/RUNNING.md).

## What you do in it

<table>
  <tr>
    <td width="50%"><img src="docs/images/empire.jpg" alt="Map of the empire with cities, ships and armies on their way"></td>
    <td width="50%"><img src="docs/images/market.jpg" alt="The market, with offers of other governors"></td>
  </tr>
  <tr>
    <td><strong>An empire that goes on.</strong> Goods and armies take real time to cross the map. When you come back, the game tells you what happened.</td>
    <td><strong>A market made by players.</strong> No land produces everything. Give orders by hand, or rules so that your city buys and sells by itself.</td>
  </tr>
  <tr>
    <td><img src="docs/images/siege.jpg" alt="Legions defending a city in a siege"></td>
    <td><img src="docs/images/rankings.jpg" alt="Ranking of governors in the season"></td>
  </tr>
  <tr>
    <td><strong>Sieges in the streets.</strong> The battle is in the real city, both sides command it, and officers defend it if you are away. You choose the hours when a siege may begin, and no city is ever deleted.</td>
    <td><strong>Reasons to come back.</strong> Requests of Rome, seasons with titles, and a great work that is too large for one city.</td>
  </tr>
</table>

And also: blockades and escorts at sea, tributes, alliances that send legions to each other, pacts, messages and gifts, and cities
governed by Rome so that nobody plays alone. The online empire is in English, Spanish and Portuguese.

The game for one player is still there: missions, custom campaigns and the map editor.

## Run your own empire

A server is one program and a PostgreSQL database. With Docker:

```sh
git clone https://github.com/dathannobrega/claudius && cd claudius
echo "CLAUDIUS_DB_PASSWORD=$(openssl rand -hex 24)" > online/deploy/.env
docker compose -f online/deploy/compose.yaml up -d --build
docker compose -f online/deploy/compose.yaml logs world
```

Open the port **29073, in UDP and TCP**. The log shows the fingerprint of the server, which each player is asked to confirm the first
time. The server does not need the files of Caesar III.

For Debian there is a package, `claudius-server-debian-x64.tar.gz`, with an [installer](online/deploy/debian/install.sh) that also
updates and makes a copy of the database first. The rules of your empire are in [`world.toml`](online/config/world.toml).

## Build it

The game is in C with SDL, and the server and the network in Rust. You need CMake, SDL2, SDL2_mixer and Rust 1.90 or later:

```sh
git clone --recursive https://github.com/dathannobrega/claudius && cd claudius
cmake -S . -B build && cmake --build build -j
```

| To know about | Read |
| --- | --- |
| Compiling and its options | [doc/BUILDING.md](doc/BUILDING.md) |
| How client, server and simulation fit together | [docs/online/ARCHITECTURE.md](docs/online/ARCHITECTURE.md) |
| Prices, wages and what a city needs | [docs/online/ECONOMY.md](docs/online/ECONOMY.md) |
| Windows of the online game | [docs/online/INTERFACE.md](docs/online/INTERFACE.md) |
| How a version reaches the players | [docs/online/RELEASES.md](docs/online/RELEASES.md) |
| Contributing | [CONTRIBUTING.md](CONTRIBUTING.md) |

## Where it comes from

Claudius is a project of its own, and it stands on the work of others. Its engine comes from
[Augustus](https://github.com/Keriew/augustus) by Keriew, José Cadete and many contributors, which comes from
[Julius](https://github.com/bvschaik/julius) by Bianca van Schaik. The history of this repository keeps each of their commits. The
online empire, its server and its network were added here from 2026 on. Neither project is responsible for Claudius: please bring its
problems here, not to them.

## License

The code is under the [GNU AGPL 3.0](LICENSE.txt): whoever runs a changed server for others has to offer them its source. The pictures
and sounds in `res/assets` are under [CC BY-SA 3.0](res/assets/LICENSE).

Caesar III is a trademark of its owners. Claudius is not made, sponsored nor approved by them, and does not include their files.
