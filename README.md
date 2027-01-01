# reDuckburg

![reDuckburg: Donald jumps over a charging red animal in a meadow, in 21:9, rendered at 3440x1440](docs/screenshots/meadow-21x9.jpg)

*Daisy is gone, and there is exactly one duck for the job. Sorry, it's Donald.*

reDuckburg is a native Linux and Windows port of the PC game **Donald Duck: Quack Attack**, called *Goin' Quackers* in America. It plays the whole game, from the first level to the credits, without the
original program and without Wine. Play it as it was, or in widescreen, with smooth motion and a controller that does what you expect.

## You bring the duck

The download contains **nothing of the game**: no levels, pictures, sounds or texts, and no part of its program. You need your own disc. The original does not have to be installed. At the first start, the setup copies the files it needs from it. After that,
the disc can go back on the shelf. Nothing is downloaded.

## What you get

- **Two looks.** **Original** is the game as it was: 640x480, 4:3, with its quirks. **Modern** is the game with the improvements below, each of them a setting of its own.
- **A wide, sharp picture** in the size of your window, with as many frames per second as your screen can show. The game itself still runs at 60 steps per second.
- **Cleaner looks:** smooth edges, leaves without dark rims, and a sharp title, drawn anew from the picture on your disc. Donald and the other figures throw shadows in their own shapes; SHADOWS under OPTIONS, MORE turns them off.
- **Jumps that count:** a jump pressed a moment before Donald lands is no longer lost.
- **Controllers:** plug one in while you play. The left stick runs, the right one turns the camera to the side, and the texts show the buttons of what you hold. If the controller is disconnected in a level, the menu opens. It vibrates when a blow of yours lands, when you are hit, when something throws you up, and in the chases as the pursuer comes nearer. How strongly, or not at all: OPTIONS, CONTROL, VIBRATION.
- **Your own buttons:** choose what each button and key does by pressing it. The pictures in the texts follow.
- **No lost games:** Modern saves by itself when you come back to the map with something new, and CONTINUE goes on with your newest game. Games that you saved yourself are never replaced.
- **Voices you can hear:** music and effects get quieter while somebody speaks, and quiet lines are raised.

Original and Modern both have the five languages that the game itself offers, in text and speech: English, French, German, Italian and Spanish.

In Modern, you change many settings in the game under OPTIONS: size, full screen and widescreen on the VIDEO page, buttons, keys and the vibration on the CONTROL page, others under MORE. The rest are in `settings.txt`.

## What you need

- **The game:** the PC version on CD: the European release of 2003, or the American one, *Goin' Quackers*, of 2000 or its re-release. Each has English, French, German, Spanish and Italian speech. As a disc in a drive, a disc
  image or a folder with its files. Other editions are not supported yet; the setup then writes a list of what differs, with names, sizes and checksums, that you can send us.
- **The computer:** 64-bit Linux (glibc 2.31 or newer, which most distributions since 2020 have) or 64-bit Windows, and a graphics card with a driver for Vulkan. On weak graphics, such as those built into small office PCs, the picture can get less smooth in Modern where a lot is going on; the game itself keeps its speed. The picture is drawn a little smaller there by itself while it is needed. A smaller size under OPTIONS, VIDEO helps, too, and so does having SHADOWS under MORE off.
- **Room:** about 480 MB for the files of the disc.

## Setup

1. **Windows:** unpack the zip into a folder of its own and start `reduckburg.exe`. The program is not signed, so Windows may show "Windows protected your PC" at the first start: choose "More info", then "Run anyway".

   **Linux:** make the AppImage executable (in most file managers under Properties, or with `chmod +x`) and start it.
2. Show the setup your disc, a disc image or a folder. It checks every file while it copies. As soon as it can read the game's menu there, it shows that room and those letters behind its own pages.
3. Choose Original or Modern, and play.

`Setup.exe` beside the program (Windows) or `--setup` after its name (Linux) opens the setup again, to choose anew or to copy the disc again. `--original` or `--modern` plays that way just this once; settings that you
changed yourself still count. `--help` lists the rest.

## Keys and controller

| Key | |
|---|---|
| arrows | run, choose in a menu |
| Return | confirm, answer |
| Escape | menu, back |
| A, X or V | jump |
| space, C, B or S | action, hit |
| left Shift, held | walk slowly |
| Alt+Return | full screen and back |

| Controller | Modern | Original |
|---|---|---|
| left stick | run | run |
| directional pad | run | - |
| A / cross | jump, confirm | action, hit, back |
| B / circle | action, hit, back | jump, confirm |
| X / square | action, hit | - |
| Y / triangle | - | - |
| shoulder buttons | turn the camera | - |
| left trigger, held | walk sideways | - |
| right trigger, held | walk slowly | walk sideways |
| right stick | turn the camera to the side | - |
| Start | menu | - |

In Modern you can choose other buttons and keys under OPTIONS, CONTROL, BUTTONS or KEYS: take a line, then press what it shall be. If that did something else before, the two change places. Return, Escape and Backspace always stay what they are.

Where the game leads the camera itself, turning it does nothing.

A film ends with Escape, Return or space; in Modern also with the jump keys, and with A, B, X or Start on a controller.

## Where your files are

On Linux in `~/.local/share/reduckburg`, on Windows in `%APPDATA%\reduckburg`:

- `saves`: your saved games and `settings.txt`
- `game`: the copy of the files from your disc
- `logs`: the logs of the last ten starts

To carry everything on a USB stick, make an empty folder `game` beside the program before the first start; then all three folders are kept beside it.

In Modern the game saves by itself on the map. To save under a name, go back into the house, press Escape there and choose SAVE. This does not work inside a level, just as in the original. On the plates of a world, Escape or Start halts the game and offers to go on, to change the options or to go to the menu. From there you come back into the house, and nothing you have won is lost. In Original they do nothing on the plates, as in the game itself.

## Known limits

What does not work yet is listed in [CHANGELOG.md](CHANGELOG.md).

Something wrong? Please open an issue: <https://github.com/MissingTheDao/reDuckburg/issues>. The newest file in `logs` helps. If you can make it happen again, start with `--record <file>`: with that file we can play it
again step by step. It also contains your saved games with their names, and the date and time, so decide first whether you want to share it.

## Testers wanted

**What we wish for most: somebody who plays with a real controller on Windows.** We could only try that with a simulated one. Do the buttons, both sticks and the vibration do what they should, and does the game sound right?

We also have no NVIDIA card, no Windows 10 and no Steam Deck. If you have one of these, or a controller we don't know, tell us how it runs: [open an issue](https://github.com/MissingTheDao/reDuckburg/issues) with your system, graphics card, controller and the newest log. "Everything works" helps us too. The log can contain folder names with your user name, so please have a look at it first.

## How it was made

reDuckburg was written mostly by AI (Anthropic's Claude) under the direction of its maintainer, who sets the goals, plays the builds and decides what ships.

Its functions were written anew in Rust after reading the program on a disc of the game, and then compared with that program step by step. No file of the game and no output of a decompiler is in this repository. No code of other
projects around this engine was used, and no leaked material.

What was compared: the original and reDuckburg were given the same recorded input, and the state of the game was looked at in both. That was done for the beginnings of all 27 levels, and for long plays through all four worlds,
the last two bosses and the credits, there at every 100th step. The American edition was compared in the same way at a few places, among them the map and a boss. Not every way through every level was compared, so differences can still be found. Modern goes beyond the original on purpose; Original stays with it, quirks included.

The films are in an old format that is only partly documented. The numbers missing for our decoder were worked out from the films on the disc and from the pictures that FFmpeg makes of them. We used FFmpeg only as a program,
not its source.

```
crates/reduckburg      the program: its arguments, its folders
crates/duck-setup      the pages of the setup
crates/duck-importer   copying from the disc
crates/duck-host       window, input, timing, saved games
crates/duck-game       levels, menus, films
crates/osp-engine      the engine: figures, movement, scripts, sound events
crates/osp-image       the original's 32-bit data, and its conversion
crates/duck-formats    the files of the disc
crates/duck-render     the picture
crates/duck-audio      the sound
crates/duck-seam, crates/duck-settings   the interface between the game and the machine, and all settings
tools/release          the packages
```

To build it you need Rust and SDL3: `cargo build --release -p reduckburg`.

## Licences and credits

- **reDuckburg:** MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`).
- **SDL3** (zlib licence): `LICENSES-SDL3-ZIG.txt`. **The Rust libraries** inside the program: `LICENSES-RUST.txt`.
- **SMAA** by Jorge Jimenez, Jose I. Echevarria, Belen Masia, Fernando Navarro and Diego Gutierrez (MIT). <https://github.com/iryoku/smaa>
- **Noto Sans** by the Noto Project Authors (SIL Open Font License 1.1): `LICENSES-FONTS.txt`.
- **The AppImage runtime** (MIT), which contains other libraries, is the beginning of the Linux package: `LICENSES-APPIMAGE.txt`.

Donald Duck and all related characters and names are trademarks of Disney. The game was published by Ubi Soft. reDuckburg is a fan project, not affiliated with or endorsed by Disney or Ubisoft.
