# Changelog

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
