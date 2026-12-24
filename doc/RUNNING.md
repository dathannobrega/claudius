# Running Claudius

Claudius needs the original files of Caesar 3: an old CD-ROM, or a digital copy from [GOG](https://www.gog.com/game/caesar_3) or
[Steam](https://store.steampowered.com/app/517790/Caesar_3/). The first time, it asks for the folder where they are.

The packages are not signed with a paid certificate, so Windows and macOS warn about them the first time that they are opened.

If you have the high-quality MP3 music that was once on the Sierra website, the game plays it. The wiki of Augustus explains
[where to put it](https://github.com/Keriew/augustus/wiki/MP3-Support) and the
[command line options](https://github.com/Keriew/augustus/wiki/Command-line-options), which are the same here.

## The online empire

1. In the main menu, enter "Online empire". Write the address of the server and your name as governor.
2. The first time you are asked about the fingerprint of the server: compare it with the one that whoever runs it told you.
3. Your computer keeps a key that identifies you, instead of a password. Your city can only be governed from a computer that has it.

The game looks for a new version when the main menu opens, and asks before it downloads anything.

## Windows

Windows 10 or later, 64 bits.

1. Install Caesar 3.
2. Download [claudius-windows-x64.zip](https://github.com/dathannobrega/claudius/releases/latest/download/claudius-windows-x64.zip) and extract all of it to a folder where you can write, not in
   `Program Files`: the game could not update itself there.
3. Open `augustus.exe`. If Windows protects your computer from it, "More info" and "Run anyway".

**Note:** to launch it from Steam, open `SierraLauncher.ini` and replace `Game1Exe=c3.exe` with `Game1Exe=augustus.exe`. ***Do not***
rename `augustus.exe` to `c3.exe`: the mouse cursor would disappear when you scroll with the right button.

## Linux

1. Get the files of Caesar 3 in one of the two ways below.
2. Download [claudius-linux-x64.AppImage](https://github.com/dathannobrega/claudius/releases/latest/download/claudius-linux-x64.AppImage).
3. `chmod +x claudius-linux-x64.AppImage`, and run it.

### GOG version with InnoExtract
If you bought the GOG edition, you can download the offline installer exe, and use
[InnoExtract](http://constexpr.org/innoextract/) to extract the game files:

1. Download Claudius
2. [Install](http://constexpr.org/innoextract/install) `innoextract` for your distribution (`brew install innoextract` for mac)
3. Download the Caesar 3 offline installer exe from GOG
4. Run the following command to extract the game files to a new `app` directory:

        $ innoextract -m setup_caesar3_2.0.0.9.exe

5. Run Claudius with the path to the game files, or choose that directory when it asks:

        $ ./claudius-linux-x64.AppImage path-to-app-directory

Note that your user requires write access to the directory containing the game files, since the
saved games are also stored there.

### Using WINE

Another option is to get the game files by installing Caesar 3 using [WINE](https://www.winehq.org/):

1. Download Claudius
2. Install Caesar 3 using WINE, take note where the game is installed
3. Run Claudius with the path where the game is installed:

        $ ./claudius-linux-x64.AppImage path-to-c3-directory

## macOS

Download [claudius-macos.dmg](https://github.com/dathannobrega/claudius/releases/latest/download/claudius-macos.dmg) and drag the game to Applications: it cannot update itself from the disk image. If macOS
does not open it, go to System Settings, Privacy & Security, and choose "Open Anyway".

To get the files of Caesar 3 from the GOG or CD-ROM version:

### GOG: using InnoExtract

1. Install InnoExtract through [Homebrew](https://brew.sh/):
   ```
   $ brew install innoextract
   ```
2. Download the Caesar 3 offline installer exe from GOG
3. Extract the setup file to a new `app` folder:
   ```
   $ innoextract -m setup_caesar3_2.0.0.9.exe
   ```
4. Start Claudius, and point the game to the `app` folder that was just extracted

### CD-ROM: using UnShield

1. Install Unshield through [Homebrew](https://brew.sh/):
   ```
   $ brew install unshield
   ```
2. Open a Terminal in the directory where you want the Caesar 3 files
3. Insert your CD-ROM and run the following command to extract the installer (replace `{CD}` with the name of your C3 cd-rom):
   ```
   $ unshield -g Exe x /Volumes/{CD}/data1.cab
   ```
4. Copy sound and video files over to the Exe directory:
   ```
   $ cp -r /Volumes/{CD}/555 Exe
   $ cp -r /Volumes/{CD}/SMK Exe
   $ cp -r /Volumes/{CD}/wavs Exe
   $ cp -r /Volumes/{CD}/Soundfx/* Exe/wavs
   ```
5. Start Claudius, and point the game to the `Exe` folder that was just extracted

# Other systems

The code still builds for these, for one player and without the online empire. Claudius publishes no packages for them.

## Vita

1. Ensure you have a jailbroken Vita. Detailed jailbreaking instructions can be found on
   [vita.hacks.guide](https://vita.hacks.guide).
2. Install the `augustus.vpk` file using Vitashell, like any other homebrew.
3. Copy all the files from a Caesar 3 install into a folder `ux0:/data/julius/`, so that you
   have the file `ux0:/data/julius/c3.eng` and more in your folder.

### Controls

| Input                                          | Effect                                                       |
| ---------------------------------------------- | ------------------------------------------------------------ |
| Left Analog Stick                              | Move the mouse pointer                                       |
| Right Analog Stick or Dpad Up/Down/Left/Right  | Scroll the map                                               |
| R / Cross                                      | Left mouse button                                            |
| L / Circle                                     | Right mouse button                                           |
| Triangle                                       | Simulate Page Up keypress (speed up in-game time)            |
| Square                                         | Simulate Page Down keypress (slow down in-game time)         |
| Start                                          | Bring up on-screen keyboard, useful to enter player name etc.|
| Select                                         | Toggle between touch modes                                   |

Touch modes can be toggled with the select button. There are three modes:
1. Touchpad mode (default)
    * Single finger drag = move the mouse pointer (indirectly like on a touchpad)
    * Single short tap = left mouse click
    * Single short tap while holding a second finger down = right mouse click
2. Direct mode
    * Pointer jumps to finger, nothing else
3. [Julius mode](https://github.com/bvschaik/julius/wiki/Touch-Support)

For multi-touch gestures, the fingers have to be far enough apart from each other, so that the
Vita will not erroneously recognize them as a single finger. Otherwise the pointer will jump around.

Physical Bluetooth mice and keyboards are supported. This was tested with the "Jelly Comb Mini Bluetooth
Keyboard With Mouse Touchpad," and with the "Jelly Comb Bluetooth Wireless Mouse." The Vita doesn't pair
with all Bluetooth devices.

## Switch

1. Ensure you have a jailbroken Switch. Detailed jailbreaking instructions can be found on
   [Nintendo Homebrew's Guide](https://nh-server.github.io/switch-guide/) or, alternatively, on
   [AtlasNX's Guide](https://guide.teamatlasnx.com/).
2. Extract the contents of `augustus_switch.zip` into the `switch` folder on your SD card,
   so that you have a folder `/switch/julius` with `augustus.nro` inside.
3. Copy all the files from a Caesar 3 install into the `/switch/julius/` folder, so that you
   have the file `/switch/julius/c3.eng` and more.

### Controls

| Input                                          | Effect                                                       |
| ---------------------------------------------- | ------------------------------------------------------------ |
| Left Analog Stick                              | Move the mouse pointer                                       |
| Right Analog Stick or Dpad Up/Down/Left/Right  | Scroll the map                                               |
| R / A                                          | Left mouse button                                            |
| L / B                                          | Right mouse button                                           |
| ZR                                             | Hold to slow down analog stick mouse pointer                 |
| ZL                                             | Hold to speed up analog stick mouse pointer                  |
| X                                              | Simulate Page Up keypress (speed up in-game time)            |
| Y                                              | Simulate Page Down keypress (slow down in-game time)         |
| Plus                                           | Bring up on-screen keyboard, useful to enter player name etc.|
| Minus                                          | Toggle between touch modes                                   |

Touch modes can be toggled with the minus button. There are three modes:
1. Touchpad mode (default)
    * Single finger drag = move the mouse pointer (indirectly like on a touchpad)
    * Single short tap = left mouse click
    * Single short tap while holding a second finger down = right mouse click
2. Direct mode
    * Pointer jumps to finger, nothing else
3. [Julius mode](https://github.com/bvschaik/julius/wiki/Touch-Support)

For multi-touch gestures, the fingers have to be far enough apart from each other, so that the
Switch will not erroneously recognize them as a single finger. Otherwise the pointer will jump around.

Physical USB mice and keyboards are supported. All keyboards seem to work. Not all mice work.
A mouse compatibility list is available
[here](https://docs.google.com/spreadsheets/d/1Drbo5-QuSX901MwtOytSMuqRGxeIkq2HELM806I9dj0/edit#gid=0)

## Android

Like on other platforms, you must first make sure you obtain the original Caesar III files to your
Android device. You may do so by installing Caesar III on your computer then copying the files to
Android, or, if you have purchased Caesar III from GOG, you can use [Inno Setup Extractor](https://play.google.com/store/apps/details?id=uk.co.armedpineapple.innoextract).

If you do use Inno Setup Extractor, the game files will be in the `app` folder inside your desired
extraction folder. You can freely delete the `tmp` folder.

The first time you run Claudius, the game will notify you that you need to point it to the game folder
location. If you used Inno Setup Extractor, that would be the `app` folder, otherwise point the game to
wherever you downloaded the files to. After setting up the folder for the first time, you will not be
asked to do so again.

Claudius has full touch support. For detailed touch usage, please check the
[Touch Support](https://github.com/bvschaik/julius/wiki/Touch-Support) page.

Claudius for Android has limited mouse support. Right mouse button clicks are notoriously flaky.
However, if you have a recent Samsung smartphone, Claudius is fully compatible with Samsung DeX.
