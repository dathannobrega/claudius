# Contributing to Claudius

Reports, ideas, translations and code are welcome, in English, Portuguese or Spanish.

## A problem

Open an [issue](https://github.com/dathannobrega/claudius/issues/new/choose). What helps most: the version (in the corner of the main
menu), the system, what you did, and `augustus-log.txt`. **Never attach the key of your computer nor the files of Caesar III.**
Something that lets a player harm others, or a server, is better told in private: use "Report a vulnerability" in the Security tab.

Do not report problems of Claudius to Augustus or Julius.

## Code

1. Talk about it in an issue first if it changes how the game is played, the protocol or the economy.
2. Make a branch from `master`, one matter for each pull request.
3. Run what checks your change:

| You changed | Run |
| --- | --- |
| Rust, or the simulation | `cd online && cargo fmt --all --check && cargo clippy --release --workspace --all-targets -- -D warnings && cargo test --release --workspace` |
| A text | `test/translation/check.sh` |
| A window of the online game | the scripts of [test/online](test/online/README.md) |

## Four things to know before you change something

- **The simulation is the same in every computer.** Client and server run the same C code and must get the same result. An edit in
  `src/{building,city,core,empire,figure,figuretype,game,map,online,scenario}`, even in a comment, changes the number of the simulation,
  and then the realm and all the games have to be updated on the same day. See [RELEASES.md](docs/online/RELEASES.md).
- **Texts go in three languages**, with the words of [GLOSSARY.md](docs/online/GLOSSARY.md).
- **`master` reaches the players.** What is merged and passes the tests is offered to every game.
- **Some files are still called `augustus`** on purpose: [IDENTITY.md](doc/IDENTITY.md) says which and why.

## License

What you contribute is under the [GNU AGPL 3.0](LICENSE.txt), and pictures and sounds of `res/assets` under
[CC BY-SA 3.0](res/assets/LICENSE). Only send what you made or may share, and nothing taken from Caesar III.
