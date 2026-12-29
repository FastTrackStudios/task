//! The input cut into words that know where they stood, and which of them a
//! pass has read; and the small readers every phrase is made of.
//!
//! A phrase reader (`clock`, `length`, `repeat`) takes a text and reads from
//! its **start**: it gives what it found with the text left after it, or none.
//! It knows nothing of the words before it, nor of who asks.

use alloc::{string::String, vec, vec::Vec};

use crate::{Piece, PieceKind};

/// What people write directly after a date, a time or a mark that is not part
/// of it (`tomorrow,` `3pm:` `@home.`).
pub(crate) const PUNCTUATION: [char; 6] = [',', ';', ':', '.', '!', '?'];

/// More words than any phrase has, so that looking ahead from every word stays
/// quick on a long text.
const LONGEST_PHRASE: usize = 16;

/// One word, and its byte range in the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    pub(crate) text: &'a str,
    pub(crate) from: usize,
    pub(crate) to: usize,
}

impl<'a> Token<'a> {
    /// The word without the punctuation after it.
    pub(crate) fn bare(&self) -> &'a str {
        self.text.trim_end_matches(PUNCTUATION)
    }

    /// Whether it is `word`, in any case, with nothing after it.
    pub(crate) fn is(&self, word: &str) -> bool {
        self.text.eq_ignore_ascii_case(word)
    }
}

/// The input's words, each read by at most one pass, and the pieces read.
pub(crate) struct Words<'a> {
    source: &'a str,
    tokens: Vec<Token<'a>>,
    /// Beside each word a pass has read: as what, and up to which byte. The
    /// rest of it is punctuation.
    read: Vec<Option<(PieceKind, usize)>>,
    pieces: Vec<Piece>,
}

impl<'a> Words<'a> {
    pub(crate) fn new(source: &'a str) -> Words<'a> {
        let tokens = tokenize(source);
        Words {
            source,
            read: vec![None; tokens.len()],
            tokens,
            pieces: Vec::new(),
        }
    }

    pub(crate) fn indices(&self) -> core::ops::Range<usize> {
        0..self.tokens.len()
    }

    /// The word at `index`, read or not.
    pub(crate) fn get(&self, index: usize) -> Option<Token<'a>> {
        self.tokens.get(index).copied()
    }

    /// The word just before `index`, read or not.
    pub(crate) fn before(&self, index: usize) -> Option<Token<'a>> {
        self.get(index.checked_sub(1)?)
    }

    /// The words from `index` on, up to the first that has been read: a phrase
    /// never reaches across one, so no two pieces overlap.
    pub(crate) fn unread_from(&self, index: usize) -> &[Token<'a>] {
        let ahead = self.read.iter().skip(index).take(LONGEST_PHRASE);
        let unread = ahead.take_while(|read| read.is_none()).count();
        self.tokens.get(index..index + unread).unwrap_or_default()
    }

    /// The same stretch as [`Words::unread_from`], as it stands in the input.
    pub(crate) fn text_from(&self, index: usize) -> &'a str {
        match self.unread_from(index) {
            [first, .., last] => &self.source[first.from..last.to],
            [only] => only.text,
            [] => "",
        }
    }

    /// Where the word just before `index` is, when it is one of `connectors`
    /// and still unread: it leaves the title with what it introduced.
    pub(crate) fn connector_before(&self, index: usize, connectors: &[&str]) -> Option<usize> {
        let before = index.checked_sub(1)?;
        let word = self.unread_from(before).first()?;
        connectors.iter().any(|connector| word.is(connector)).then_some(before)
    }

    /// Whether the word at `index` was read as a `kind`.
    pub(crate) fn is_read_as(&self, index: usize, kind: PieceKind) -> bool {
        self.read.get(index).copied().flatten().is_some_and(|(read, _)| read == kind)
    }

    /// The last word before `index` that nothing has read.
    pub(crate) fn unread_before(&self, index: usize) -> Option<usize> {
        self.read.get(..index)?.iter().rposition(Option::is_none)
    }

    /// Whether no word of the title is left in the sentence after `index`.
    pub(crate) fn ends_sentence(&self, index: usize) -> bool {
        let mut last = index;
        while let Some(word) = self.get(last) {
            if word.text.ends_with(['.', '!', '?']) {
                return true;
            }
            last += 1;
            if !self.unread_from(last).is_empty() {
                return false;
            }
        }
        true
    }

    /// The words from `first` up to the byte `to` were read, as one piece.
    pub(crate) fn read_to(&mut self, kind: PieceKind, first: usize, to: usize) {
        let Some(from) = self.get(first).map(|word| word.from) else {
            return;
        };
        let ahead = self.read.iter_mut().zip(&self.tokens).skip(first);
        for (read, word) in ahead.take_while(|(_, word)| word.from < to) {
            *read = Some((kind, to.min(word.to)));
        }
        self.pieces.push(Piece { kind, from, to });
    }

    /// The words `first` to `last` were read, as one piece that leaves out the
    /// punctuation after the last.
    pub(crate) fn read_words(&mut self, kind: PieceKind, first: usize, last: usize) {
        if let Some(word) = self.get(last) {
            self.read_to(kind, first, word.from + word.bare().len());
        }
    }

    /// The word at `index` leaves the title with something read further on: it
    /// is no piece of its own.
    pub(crate) fn leave_out(&mut self, index: usize, kind: PieceKind) {
        if let (Some(read), Some(word)) = (self.read.get_mut(index), self.tokens.get(index)) {
            *read = Some((kind, word.to));
        }
    }

    /// The words nothing read, one space between them. Punctuation after
    /// something read goes to the word before it when the sentence goes on:
    /// "Return the books @errands, then rest" is "Return the books, then rest".
    pub(crate) fn title(&self) -> String {
        let mut title = String::new();
        let mut punctuation = "";
        for (word, read) in self.tokens.iter().zip(&self.read) {
            if let Some((_, end)) = read {
                punctuation = &self.source[*end..word.to];
                continue;
            }
            if !title.is_empty() {
                if !title.ends_with(PUNCTUATION) {
                    title.push_str(punctuation);
                }
                title.push(' ');
            }
            title.push_str(word.text);
            punctuation = "";
        }
        title
    }

    /// What was read, in the order it stands in the input.
    pub(crate) fn into_pieces(self) -> Vec<Piece> {
        let mut pieces = self.pieces;
        pieces.sort_by_key(|piece| piece.from);
        pieces
    }
}

/// Whitespace-separated, but `[[Multi Word]]` is one token.
fn tokenize(source: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(gap) = source[at..].find(|c: char| !c.is_whitespace()) {
        let from = at + gap;
        let to = from + token_length(&source[from..]);
        out.push(Token {
            text: &source[from..to],
            from,
            to,
        });
        at = to;
    }
    out
}

/// How long the token `text` starts with is: to the next space, except that a
/// link opened in it goes on to its `]]`, spaces and all.
fn token_length(text: &str) -> usize {
    let space = text.find(char::is_whitespace).unwrap_or(text.len());
    let Some(open) = text[..space].find("[[") else {
        return space;
    };
    let Some(link) = text[open..].find("]]") else {
        return space;
    };
    let close = open + link + 2;
    let rest = &text[close..];
    let after = if open == 0 {
        // Only its punctuation, so that `[[One]][[Two]]` is two projects.
        rest.trim_start_matches(PUNCTUATION)
    } else {
        rest.trim_start_matches(|c: char| !c.is_whitespace())
    };
    text.len() - after.len()
}

// ── reading from a text's start ─────────────────────────────────────────

/// Whether a phrase can end here: at a space or the end of the text, with or
/// without punctuation before it. `3pm-ish` and `3pm@x.com` do not end at `m`.
pub(crate) fn is_ended(rest: &str) -> bool {
    rest.trim_start_matches(PUNCTUATION).chars().next().is_none_or(char::is_whitespace)
}

/// The next word, letters and digits only, past any space; and what follows.
/// None at punctuation, so a comma always ends a phrase.
pub(crate) fn next_word(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start();
    let end = text.find(|c: char| !c.is_alphanumeric()).unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

/// What follows `word`, when that is the next word, in any case.
pub(crate) fn after_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let (next, rest) = next_word(text)?;
    next.eq_ignore_ascii_case(word).then_some(rest)
}

/// The digits the text starts with (perhaps none), and what follows.
pub(crate) fn digits(text: &str) -> (&str, &str) {
    text.split_at(text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len()))
}

/// The letters the text starts with (perhaps none), and what follows.
pub(crate) fn letters(text: &str) -> (&str, &str) {
    text.split_at(text.find(|c: char| !c.is_alphabetic()).unwrap_or(text.len()))
}
