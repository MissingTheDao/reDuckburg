//! Where the game's texts name keys, so that pictures of buttons can stand there.

use osp_engine::effects::{Instead, Place, Prompts, Wish};
use osp_engine::world::World;

/// Made from the texts by a tool; holds places and no text.
const PLACES: &str = include_str!("prompts.txt");

struct Entry {
    language: usize,
    number: usize,
    length: usize,
    sum: u32,
    places: Vec<Place>,
}

fn place(word: &str) -> Option<Place> {
    let (numbers, mark) = word.split_at_checked(word.len().checked_sub(1)?)?;
    let (from, length) = numbers.split_once('+')?;
    let shows = match mark {
        "j" => Instead::Button(Wish::Jump),
        "h" => Instead::Button(Wish::Hit),
        "c" => Instead::Button(Wish::Confirm),
        "m" => Instead::Button(Wish::Walk),
        "n" => Instead::Nothing,
        "s" => Instead::Space,
        _ => return None,
    };
    Some(Place { from: from.parse().ok()?, length: length.parse().ok()?, shows })
}

fn entry(line: &str) -> Option<Entry> {
    let (head, places) = line.split_once(':')?;
    let mut head = head.split_whitespace().map(str::parse);
    let mut next = || head.next()?.ok();
    let [language, number, length, sum] = [next()?, next()?, next()?, next()?];
    let places = places.split_whitespace().map(place).collect::<Option<_>>()?;
    Some(Entry { language, number, length, sum: sum as u32, places })
}

fn entries() -> impl Iterator<Item = Entry> {
    PLACES.lines().filter(|l| !l.starts_with('#')).map(|l| entry(l).unwrap_or_else(|| panic!("a line of the list of places: {l}")))
}

/// The places in the texts of all languages. A text that is not as the list knows it, as in an edition that nobody has looked at, has none.
pub fn of_the_texts(world: &World) -> Prompts {
    let known = |e: Entry| {
        let id = (*world.languages.get(e.language)?.get(e.number)?)?;
        let text = &world.effects.texts.get(id.index())?.0;
        let sum = text.iter().map(|b| u32::from(*b)).sum::<u32>() & 0xffff;
        (text.len() == e.length && sum == e.sum).then_some((id, e.places))
    };
    entries().filter_map(known).collect()
}

/// How many texts the list has.
pub fn count() -> usize {
    entries().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_come_one_after_the_other() {
        assert!(count() > 200);
        for e in entries() {
            let mut at = 0;
            for p in &e.places {
                assert!(p.from >= at && p.from + p.length <= e.length, "text {} of language {}", e.number, e.language);
                at = p.from + p.length;
            }
            assert!(e.places.iter().any(|p| matches!(p.shows, Instead::Button(_))));
        }
    }
}
