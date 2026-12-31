# Changelog

## 0.3.0

- **Modern:** BUTTONS, KEYS and VIBRATION stand under OPTIONS, CONTROL now, below the game's own line for the pad. They were under MORE. In the menu on the plates of a world, which has no such page, they stay where they were.
- **Modern:** the title of the game, in every language, has sharp edges at any size. The program draws it anew from the picture on your disc; only the small Disney word above it and the lines below stay as they are there.
- **Modern:** letters and numbers have clean edges at any size, in the menus and on the display as in the countdown and on the clock of the races. Their shapes are the disc's.
- Repaired: if you leave a level with keys held down and still hold them as the next one begins, Donald goes on as before, as in the original. He began from rest.

## 0.2.0

- **Modern:** the controller vibrates: when Donald is hit, loses a try or steams with rage; when a blow of his lands, on anybody and each time, when something throws him up, such as somebody's head or a trampoline, or he comes down from high up; when something bursts or breaks near him; and in the chases, the more the nearer the pursuer is. The console games of that time gave the idea and some of the strengths. How strongly, or not at all: OPTIONS, MORE, VIBRATION. The controller shows the strength as you choose it.
- **Modern:** choose your own buttons and keys: OPTIONS, MORE, BUTTONS or KEYS. Take a line and press what it shall be. The pictures of buttons in the texts follow.
- Repaired, **Modern:** the shadow under some moving things, such as the conveyor belts on the roofs, blinked. It stays now.
- Repaired, **Modern:** the shoulder buttons turn the camera, as the README has said since 0.1.0. They did nothing. In Original no button turns it, and the README does not say so any more.

## 0.1.2

- **Modern:** where you can talk to somebody or use something, such as a plate or a machine, Donald thinks of the button for it, in the bubble in which he dreams of Daisy. It can be turned off under OPTIONS, MORE, BUTTON HINTS.
- **Modern:** better SHADOWS, and they are on now from the start. To turn them off: OPTIONS, MORE. If you have ever changed SHADOWS in an earlier version, your choice stays; otherwise they are on after the update. Donald's own shape falls straight down in place of the round shadow, so it shows where he comes down. So does the shape of the first boss, and his large shadow no longer sinks into the hill (with SHADOWS off, too). The others' shadows fall away from one steady light. All of them are sharp at the feet and lie whole on the plates.
- **Modern:** where the graphics card shows fewer than 50 pictures a second for a while, the picture is drawn a little smaller, at 90, 80 or 70 % of its height, and shown as large as before. A computer that keeps up never does this. In `settings.txt` this is `smaller_when_slow`.
- **Modern:** at the sides of a wide picture, magic books and the sign at the end of a level no longer come out of nothing.
- **Modern:** in a wide picture, stars, milkshakes and checkpoints are no longer cut in half for a moment at the edge of the original's picture. They can be seen from farther away in the middle, too.
- Repaired: with graphics cards from AMD, blocks could be missing for a moment in what is shown at the edges of the screen, such as Donald's head beside the lives. We saw it in the level of the second world's boss.

### Known limits

- At the far sides of a wide picture some figures, such as butterflies and opponents, still come into view late, and rarely something shows there for a moment.
- What Donald can pick up, checkpoints and magic books can be seen from farther away in a wide picture than in the original. Everything else appears as far away as there.
- Some figures only wake up when you come close, as in the original.
- On a very wide screen the scenery can end at the far left or right in some places, where the original never showed anything.
- In about one of several thousand pictures a block of 2 x 2 pixels can have a wrong colour. It is right again in the next one, and we do not know why it happens.
- **Modern:** showing things early at the sides can change the soft edge of the round shadow by the smallest step of brightness, in a few pixels.
- Other editions of the disc than the European one of 2003 and the two American ones are not supported yet (see README).
- On weak graphics Modern can still get less smooth where a lot is going on (see README).
- On Windows it was tried on Windows 11 only.
- Not every way through every level was compared with the original, with the American discs only a few places.
- Not every language of our own menu lines and of the setup was checked by a native speaker.

## 0.1.1

- The American edition, *Goin' Quackers*, works, too, from both of its discs. It plays as it is on the disc, with its own title picture, its own camera on the map, and with one of its bugs: after a jump cuts short the chattering of Donald's teeth where he is afraid, that sound is missing once.
- **Modern:** a pause on the plates of a world. Escape or Start halts the game there: RESUME, OPTIONS or TO THE MENU. The game itself has a menu only in the house. It can be turned off under OPTIONS, MORE.
- **Modern:** speech is easier to understand. While somebody speaks, effects such as the machines in the house get quieter now, too, not only the music, and lines that were recorded quietly are raised. In `settings.txt` this is `clear_speech`.
- Between two levels the picture stands still for a much shorter moment, because the files of the next level are read beforehand.
- **Modern:** no waiting before a level any more: it begins as soon as it is loaded. If you want to look at the pictures there, choose how long they stay under OPTIONS, MORE, LOADING PICTURES.
- **Modern:** the round shadow below Donald and others is round, without the faint edge of a square, and lies whole on plates, steps and edges instead of sinking into them.
- **Modern:** at the sides of a wide picture, stars, lives, milkshakes and checkpoints hardly ever come into view late any more. Some figures, such as butterflies and opponents, still do.

### Known limits

- Things do not appear farther away than in the original. At the far sides of a wide picture a few figures still come into view late, and rarely something shows there for a moment.
- Some figures only wake up when you come close, as in the original.
- On a very wide screen the scenery can end at the far left or right in some places, where the original never showed anything.
- The shadows in the shape of the figures (off at first) are soft, and fall apart on the plates. They are being worked on.
- Other editions of the disc than the European one of 2003 and the two American ones are not supported yet (see README).
- On weak graphics Modern can get less smooth where a lot is going on (see README).
- On Windows it was tried on Windows 11 only.
- Not every way through every level was compared with the original, with the American discs only a few places.
- Not every language of our own menu lines and of the setup was checked by a native speaker.

## 0.1.0

The first release: the whole game, four worlds with their bosses and chases, the map, the films and the credits.

**Original** plays as the game did on the PC. **Modern** adds:

- picture: the size and shape of the window, as many pictures a second as the screen shows, smooth edges, sharp letters, textures without flicker in the distance, shadows in the shape of the figures (off at first: OPTIONS, MORE), counters at the edges
  of a wide picture, and the rooms at its sides are drawn, too
- jumping: a jump pressed a moment before Donald lands counts
- controllers: a new layout, the camera on the right stick, button pictures for Xbox, PlayStation, Nintendo, Steam and other controllers, and the menu opens when the controller is disconnected
- saving: the game saves by itself on the map, and CONTINUE in the main menu goes on with the newest game
- sound: the music gets quieter while somebody speaks, and any number of sounds can be heard at once
- menus: a page MORE with settings; sizes in numbers, full screen and widescreen on the VIDEO page; the picture before a level stays for three seconds, or until you press a button

The setup copies the game from your disc, a disc image or a folder and checks every file. Once it can read the game's menu there, it takes on its look.

Two limits of 0.1.0 are gone since 0.1.1: there was no pause on the plates of a world, and only the European disc of 2003 worked.
