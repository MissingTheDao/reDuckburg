//! What scripts say to the program around the level: where to go next, the settings, and the games that are kept.

use super::*;
use crate::effects::{Answer, Effects, Trembling};
use crate::math::mul;
use crate::session::{Departure, Destination, Game};
use crate::sound::Slider;

/// Bit 6 of the number for procedure 58: it is about something else then. No level does that.
const OTHER_SWITCHES: i8 = 0x40;

impl Machine<'_> {
    pub(super) fn about_menu(&mut self, id: u32, at: usize) -> Result<usize> {
        match id {
            // The wave by which things tremble: how fast it runs, and how far it moves them.
            56 => {
                let (across, at) = self.integer(at)?;
                let (up, next) = self.integer(at)?;
                self.world.effects.wave.speed = [(across as i16).into(), (up as i16).into(), 0];
                Ok(next)
            }
            57 => {
                let (tenths, next) = self.vector(at)?;
                self.world.effects.wave.strength = tenths.map(|x| mul(x, 0.1) as f32);
                Ok(next)
            }
            58 => {
                let (what, next) = self.integer(at)?;
                if what as i8 >= OTHER_SWITCHES {
                    return Err(ScriptError::OutOfRange);
                }
                self.world.effects.trembles = Trembling::from_number(what as u8);
                Ok(next)
            }
            // To another level, with what was reached or with what a kept game brought.
            86 | 87 => {
                let (name, next) = self.text(at)?;
                let name = name.ok_or(ScriptError::MissingPart("name of a level"))?;
                let name = &self.world.effects.texts[name.index()].0;
                if name.contains(&b'$') {
                    // A place in the same level. No level has such a name.
                    return Err(ScriptError::OutOfRange);
                }
                let to = Destination::from_name(name);
                if std::mem::take(&mut self.world.session.begins_anew) {
                    self.world.forget_everything();
                }
                self.world.session.departure = Some(Departure { to, keeps_progress: id == 86 });
                // The last wish counts, see `World::end_after_step`.
                self.world.play.begins_again = false;
                Ok(next)
            }
            // From now on the script moves one limb, or all of them; or the animation again.
            97 | 99 => {
                let (limb, next) = self.integer(at)?;
                let limb = Some(limb as u16).filter(|l| *l != u16::MAX);
                let figure = self.figure_mut(self.me)?;
                let count = figure.limbs.all.len();
                if count != 0 && limb.is_some_and(|l| usize::from(l) >= count) {
                    return Err(ScriptError::OutOfRange);
                }
                figure.hold_limb(limb, id == 97);
                Ok(next)
            }
            // The end of the program. The script itself ends there, too.
            101 => {
                self.world.session.ends_program = true;
                self.asks = run::answer::STOP | run::answer::PAUSE;
                Ok(at)
            }
            // Which language texts and speech are in from now on.
            242 => {
                let (n, next) = self.integer(at)?;
                let language = n as u8;
                if usize::from(language) >= self.world.languages.len() {
                    return Err(ScriptError::OutOfRange);
                }
                self.world.session.language = language;
                self.world.session.language_was_set = true;
                Ok(next)
            }
            // A picture behind everything that stands on the display, by the name of its file; or none again.
            121 => {
                let (name, next) = self.text(at)?;
                let name = name.ok_or(ScriptError::MissingPart("name of a picture"))?;
                self.world.effects.picture_behind = Some(self.world.effects.texts[name.index()].0.clone());
                Ok(next)
            }
            122 => {
                self.world.effects.picture_behind = None;
                Ok(at)
            }
            152 | 153 => {
                let (volume, next) = self.integer(at)?;
                // Below 0 counts as very loud.
                let volume = u8::try_from(volume).unwrap_or(u8::MAX);
                let slider = if id == 152 { Slider::Music } else { Slider::Effects };
                self.world.with_sound(|sound, world| sound.set_slider(slider, volume, world));
                Ok(next)
            }
            343 => {
                let (first, at) = self.integer(at)?;
                let (second, next) = self.integer(at)?;
                self.world.session.notes = [first as u8, second as u8];
                Ok(next)
            }
            // Into two variables of its own.
            344 => {
                for (note, at) in self.world.session.notes.into_iter().zip(at..) {
                    let Op::Variable(i) = self.node(at)?.op else {
                        return Err(ScriptError::Unknown(self.node(at)?.op));
                    };
                    let mut variable = self.world.variable(self.me, i)?.clone();
                    variable.set(Value::Integer(note.into()), self.world)?;
                    self.world.mind_mut(self.me)?.variables[usize::from(i)] = variable;
                }
                Ok(at + 2)
            }
            357 => {
                let (n, next) = self.integer(at)?;
                self.world.session.screen.choose(usize::try_from(n).map_err(|_| ScriptError::OutOfRange)?);
                Ok(next)
            }
            358 => {
                let (percent, next) = self.integer(at)?;
                self.world.session.set_brightness(percent);
                Ok(next)
            }
            427 => {
                self.world.sound.pause();
                Ok(at)
            }
            428 => {
                self.world.sound.resume();
                Ok(at)
            }
            // One text behind the other gives the letters of a third.
            431 => {
                let (first, at) = self.text(at)?;
                let (second, at) = self.text(at)?;
                let (whole, next) = self.text(at)?;
                let [first, second, whole] = [first, second, whole].map(|t| t.ok_or(ScriptError::MissingPart("text")));
                let texts = &mut self.world.effects.texts;
                let letters = [&texts[first?.index()].0[..], &texts[second?.index()].0].concat();
                /// Of the original's room for both, with the 0 behind them.
                const MOST: usize = 256;
                if letters.len() >= MOST {
                    return Err(ScriptError::OutOfRange);
                }
                texts[whole?.index()].0 = letters;
                Ok(next)
            }
            // A game gets the player's letters and how much of it is done.
            432 => {
                let (number, at) = self.integer(at)?;
                let (text, first, at) = self.letters(at)?;
                let (done, next) = self.integer(at)?;
                if number == 0 {
                    self.world.session.game_or_first(0);
                    return Ok(next);
                }
                // The text itself is cut.
                self.world.effects.texts[text.index()].0.truncate(first + Game::LETTERS);
                self.world.session.name_game(number, done).ok_or(ScriptError::OutOfRange)?;
                Ok(next)
            }
            _ => Err(ScriptError::Unknown(Op::Procedure(id))),
        }
    }

    pub(super) fn about_player(&mut self, id: u32, at: usize) -> Step {
        let session = &self.world.session;
        let whole = |n: usize| Value::Integer(n as i32);
        Ok(match id {
            90..=93 => {
                let (number, next) = self.integer(at)?;
                (Value::Integer(self.games(id, number)?.into()), next)
            }
            94 => (Value::Integer(session.game as i32), at),
            // The player's letters are these. Is there a game with them, apart from one?
            95 => {
                let (text, first, at) = self.letters(at)?;
                let letters = self.world.effects.texts[text.index()].0[first..].to_vec();
                let (except, at) = self.integer(at)?;
                // How many games there are, which is known.
                let next = self.eval(at)?.1;
                (whole(self.world.session.take_letters(&letters, except)), next)
            }
            216..=218 => {
                let (number, next) = self.integer(at)?;
                let game = self.world.session.game_or_first(number).ok_or(ScriptError::OutOfRange)?;
                let (which, text) = match id {
                    216 => (Answer::DateOfGame, game.when.text().into_bytes()),
                    217 => (Answer::LettersOfGame, game.letters().to_vec()),
                    _ => (Answer::RestOfGame, game.rest().to_vec()),
                };
                (self.answer_text(which, Some(text)), next)
            }
            // One letter of a text, from 0 on; behind the last one 0. Before the first one are the tags.
            219 => {
                let (text, first, at) = self.letters(at)?;
                let (n, next) = self.integer(at)?;
                let letter = first
                    .checked_add_signed((n as i16).into())
                    .and_then(|n| self.world.effects.texts[text.index()].0.get(n));
                (Value::Integer(letter.map_or(0, |l| (*l as i8).into())), next)
            }
            257 => (Value::Integer(self.world.sound.slider(Slider::Music).into()), at),
            258 => (Value::Integer(self.world.sound.slider(Slider::Effects).into()), at),
            259 => {
                let (number, next) = self.integer(at)?;
                let count = self.world.session.count_kept() as i32;
                let is_named = number <= count && self.world.session.game(number).is_some_and(Game::is_named);
                (whole(is_named.into()), next)
            }
            261 => (whole(session.screen.choice()), at),
            // Keeps the size for the next time, which always works.
            262 => (Value::Integer(1), at),
            263 => {
                let (n, next) = self.integer(at)?;
                let offered = usize::try_from(n).ok().and_then(|n| self.world.session.screen.offered.get(n)?.as_ref());
                (whole(offered.is_some().into()), next)
            }
            264 => (Value::Integer(session.brightness_in_percent()), at),
            265 => {
                let (n, next) = self.integer(at)?;
                let size = usize::try_from(n).ok().and_then(|n| self.world.session.screen.sizes.get(n));
                let text = size.map(|[width, height]| format!("{width}x{height}").into_bytes());
                (self.answer_text(Answer::ScreenSize, text), next)
            }
            266 => {
                let next = self.eval(at)?.1;
                (whole(self.world.session.count_kept()), next)
            }
            _ => return Err(ScriptError::Unknown(Op::Function(id))),
        })
    }

    /// A text, and where its letters begin: behind the tags it starts with.
    fn letters(&mut self, at: usize) -> Result<(Id<Text>, usize, usize)> {
        let (id, next) = self.text(at)?;
        let id = id.ok_or(ScriptError::MissingPart("text"))?;
        let text = &self.world.effects.texts[id.index()].0;
        let mut first = 0;
        while text.get(first) == Some(&b'/') {
            let length = text[first..].iter().skip(1).position(|l| *l == b':').ok_or(ScriptError::OutOfRange)?;
            first += length + 2;
        }
        Ok((id, first, next))
    }

    /// Begins, keeps, loads or deletes a game, and says whether that went well.
    fn games(&mut self, id: u32, mut number: i32) -> Result<bool> {
        let world = &mut *self.world;
        if number == 0 && matches!(id, 91 | 93) {
            world.session.game_or_first(0);
            number = 1;
        }
        // The original finds out by trying. A game can begin even so.
        if !world.session.can_write && matches!(id, 90 | 91 | 93) {
            if id == 90 {
                world.session.begin_unkept(number);
            }
            return Ok(false);
        }
        match id {
            90 => world.session.begin_game(number).ok_or(ScriptError::OutOfRange)?,
            91 => {
                world.note_progress();
                world.session.keep_game(number).ok_or(ScriptError::OutOfRange)?;
            }
            92 if number == 0 => return Ok(false),
            92 => {
                if !world.session.load_game(number) {
                    return Ok(false);
                }
                world.session.was_loaded |= world.go_on();
            }
            _ => world.session.delete_game(number).ok_or(ScriptError::OutOfRange)?,
        }
        Ok(true)
    }

    /// Without new letters the last ones stay.
    fn answer_text(&mut self, which: Answer, letters: Option<Vec<u8>>) -> Value {
        let Effects { texts, answers, .. } = &mut self.world.effects;
        let id = *answers[which as usize].get_or_insert_with(|| {
            texts.push(Text::default());
            Id::new(texts.len() as u32 - 1)
        });
        if let Some(letters) = letters {
            texts[id.index()] = Text(letters);
        }
        Value::Text(Some(id))
    }
}
