# Claudius and the name of its files

The project is Claudius. Its engine comes from Augustus, and some files still have that name because the games that players already
have look for it. Whoever renames one of them without a step in between leaves those games without updates, settings or saved games.

| Name | Who needs it |
| --- | --- |
| `augustus.exe` in the package for Windows | `WINDOWS_PROGRAM` in `online/crates/update/src/install.rs`, of the games that are out there |
| `augustus.app` and the program in it | shortcuts and permissions of who has it on a Mac, `.ci_scripts/check_package.sh` |
| `augustus.ini`, `augustus-hotkeys.ini` | the settings of each player. They are in `src/core`, which is part of the simulation |
| the `augustus` directory of the user | the settings and where Caesar III is |
| `augustus-log.txt` | the texts that tell the player where to look |
| `share/augustus-game` | where the game finds its pictures on Linux |

To rename the program: first publish a version whose updater takes both names, wait until the players have it, and then change the
package. The settings need the same: read the old name when the new one is not there, on an update day.

What is not one of these is called Claudius: windows, texts, icons, and the identifier `io.github.dathannobrega.claudius`.

The names Augustus and Julius also stay where they say who made something: copyright, credits, the manual in `res/manual`, and the
comments that compare the simulation with that of Augustus.
