//! The words that tell a time or a day from something that only looks like one:
//! `John 3:16`, `Friday Night Lights`, `the sat nav`.
//!
//! Where the words could be either, they stay words: a time nobody read can be
//! set with one more tap, a word taken out of a title is gone.

use crate::words::Words;

/// Words before a clock or a day that make it describe something: "the 3pm
/// call", "my friday list".
pub(crate) const DETERMINERS: [&str; 6] = ["the", "a", "an", "my", "our", "this"];

/// A clock after one of these is no start.
pub(crate) const ENDS: [&str; 5] = ["until", "till", "before", "after", "past"];

/// A day after one of these is not the day it is for.
pub(crate) const NOT_ON: [&str; 3] = ["after", "since", "last"];

/// Lines that put something at another time: only what follows their `to` is
/// the new one.
pub(crate) const MOVING: [&str; 6] = ["move", "change", "push", "reschedule", "switch", "postpone"];

/// Verbs whose `by` is theirs: "drop by tomorrow".
pub(crate) const GOES_BY: [&str; 7] = ["drop", "stop", "come", "swing", "pop", "pass", "go"];

/// What joins two days: "friday or monday".
pub(crate) const JOINERS: [&str; 10] = ["and", "or", "to", "through", "until", "till", "&", "/", "-", "–"];

/// Words a phrase can go on with after a bare number or a day: what follows is
/// not what the number counts.
const GOES_ON: [&str; 27] = [
    "about", "after", "and", "at", "before", "by", "for", "from", "if", "in", "near", "next", "on", "outside", "please", "sharp", "so",
    "then", "this", "to", "today", "tomorrow", "tonight", "tmrw", "until", "with", "or",
];

/// Verbs that take the name of a work.
const TAKES_A_NAME: [&str; 7] = ["watch", "learn", "read", "sing", "listen", "play", "study"];

/// Words with no capital inside a name.
const SMALL: [&str; 7] = ["a", "an", "and", "in", "of", "the", "to"];

/// `black friday`, `good friday`, `blue monday`: days with a name of their own.
const NAMED_DAYS: [&str; 9] = ["black", "good", "ash", "blue", "manic", "ruby", "easter", "palm", "cyber"];

/// What `sat` and `sun` are the first half of.
const COMPOUNDS: [&str; 8] = ["nav", "cream", "screen", "hat", "lounger", "bed", "block", "roof"];

/// Who `sat`, as opposed to when.
const SOMEBODY: [&str; 8] = ["where", "who", "that", "he", "she", "it", "they", "i"];

/// Where in a song or a film a `2:15` is.
const IN_A_WORK: [&str; 11] = [
    "verse", "chorus", "bridge", "intro", "outro", "solo", "song", "track", "mix", "video", "clip",
];

/// What counts with two numbers.
const COUNTED: [&str; 5] = ["bar", "bars", "measure", "verse", "chapter"];

/// The books of the Bible, and their usual short forms.
const BOOKS: [&str; 105] = [
    "genesis",
    "exodus",
    "leviticus",
    "numbers",
    "deuteronomy",
    "joshua",
    "judges",
    "ruth",
    "samuel",
    "kings",
    "chronicles",
    "ezra",
    "nehemiah",
    "esther",
    "job",
    "psalm",
    "psalms",
    "proverbs",
    "ecclesiastes",
    "songs",
    "solomon",
    "isaiah",
    "jeremiah",
    "lamentations",
    "ezekiel",
    "daniel",
    "hosea",
    "joel",
    "amos",
    "obadiah",
    "jonah",
    "micah",
    "nahum",
    "habakkuk",
    "zephaniah",
    "haggai",
    "zechariah",
    "malachi",
    "matthew",
    "mark",
    "luke",
    "john",
    "acts",
    "romans",
    "corinthians",
    "galatians",
    "ephesians",
    "philippians",
    "colossians",
    "thessalonians",
    "timothy",
    "titus",
    "philemon",
    "hebrews",
    "james",
    "peter",
    "jude",
    "revelation",
    "gen",
    "ex",
    "exod",
    "lev",
    "num",
    "deut",
    "josh",
    "judg",
    "chron",
    "neh",
    "esth",
    "ps",
    "prov",
    "eccl",
    "isa",
    "jer",
    "lam",
    "ezek",
    "dan",
    "hos",
    "obad",
    "mic",
    "nah",
    "hab",
    "zeph",
    "hag",
    "zech",
    "mal",
    "matt",
    "mk",
    "lk",
    "jn",
    "rom",
    "cor",
    "gal",
    "eph",
    "phil",
    "col",
    "thess",
    "heb",
    "jas",
    "pet",
    "rev",
    "sam",
    "kgs",
    "chr",
    "tim",
];

/// Whether the words from `first` to `last` are in the name of a work: after a
/// verb that takes one, among words with capitals ("Watch Friday Night
/// Lights"). A single one right after the verb is not ("Read Friday").
pub(crate) fn is_in_name(words: &Words<'_>, first: usize, last: usize) -> bool {
    let has_capital = |index: usize| words.get(index).is_some_and(|word| word.text.starts_with(char::is_uppercase));
    let is_plain = |index: usize| words.get(index).is_some_and(|word| word.bare() == word.text);
    let name_starts = words.is_one_of(0, &TAKES_A_NAME) && first >= 1;
    let goes_on = |index: usize| has_capital(index) || words.is_one_of(index, &SMALL);
    let reaches = (1..=last).all(goes_on) && (1..last).all(is_plain) && (first..=last).all(has_capital);
    // "Midnight Train", "Midnight in Paris".
    let next = last + 1 + usize::from(words.is_one_of(last + 1, &SMALL));
    let has_company = first > 1 || last > first || (is_plain(last) && has_capital(next));
    // A name is short, so this never goes through a long text.
    name_starts && last < 16 && reaches && has_company
}

/// Whether a phrase can end with the word at `last`: what follows does not say
/// that it counts or names something (`3 houses`, `7 main street`).
pub(crate) fn ends_phrase(words: &Words<'_>, last: usize) -> bool {
    let is_closed = words.get(last).is_some_and(|word| word.bare() != word.text);
    let Some(next) = words.unread(last + 1).filter(|_| !is_closed) else {
        return true;
    };
    let is_mark = next.text.starts_with(['#', '@', '+', '!', '~', '[', '(', '-', '–', '—', '&']);
    // "at 3 or 4", "at 3 and 4": two of something.
    let joins_a_number =
        words.is_one_of(last + 1, &["and", "or", "to"]) && words.get(last + 2).is_some_and(|word| word.text.starts_with(char::is_numeric));
    let is_day = time::Weekday::from_word(next.bare()).is_some();
    is_mark || is_day || (words.is_one_of(last + 1, &GOES_ON) && !joins_a_number)
}

/// Whether two numbers with a colon at `index` are a verse, a place in a song
/// or the name of one. `has_day` says a day stands beside them.
pub(crate) fn is_no_clock(words: &Words<'_>, index: usize, last: usize, has_day: bool) -> bool {
    let is_read = words.is_one_of(0, &TAKES_A_NAME);
    if words.follows(index, &COUNTED) || (words.follows(index, &BOOKS) && (is_read || !has_day)) {
        return true;
    }
    let is_in_a_work = words.is_one_of(last + 1, &["into", "of", "mark"])
        || (words.is_one_of(last + 1, &["in"]) && (last + 2..last + 6).any(|at| words.is_one_of(at, &IN_A_WORK)));
    !has_day && (is_in_a_work || (is_read && index == 1))
}

/// Whether the day word at `index` belongs to something with a name of its own.
pub(crate) fn is_no_day(words: &Words<'_>, index: usize) -> bool {
    let is_compound = words.is_one_of(index, &["sat", "sun"]) && words.is_one_of(index + 1, &COMPOUNDS);
    let somebody_sat = words.is_one_of(index, &["sat"]) && (index.saturating_sub(3)..index).any(|at| words.is_one_of(at, &SOMEBODY));
    let describes = words.follows(index, &DETERMINERS) && !ends_phrase(words, index);
    is_compound
        || somebody_sat
        || describes
        || words.follows(index, &NAMED_DAYS)
        || words.follows(index, &NOT_ON)
        || is_in_name(words, index, index)
}
