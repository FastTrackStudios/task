//! The input cut into words that know where they stood, and which of them a
//! pass has read; and the small readers every phrase is made of.
//!
//! A phrase reader (`clock`, `length`, `repeat`) takes a text and reads from
//! its **start**: it gives what it found with the text left after it, or none.
//! It knows nothing of the words before it, nor of who asks.

use alloc::{vec, vec::Vec};

use crate::{Piece, PieceKind};

/// What people write directly after a date or a time that is not part of it
/// (`tomorrow,` `3pm:`).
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
    /// Beside each word: whether a pass has read it.
    read: Vec<bool>,
    pieces: Vec<Piece>,
}

impl<'a> Words<'a> {
    pub(crate) fn new(source: &'a str) -> Words<'a> {
        let tokens = tokenize(source);
        Words {
            source,
            read: vec![false; tokens.len()],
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
        let unread = ahead.take_while(|read| !**read).count();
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

    /// The words from `first` up to the byte `to` were read, as one piece.
    pub(crate) fn read_to(&mut self, kind: PieceKind, first: usize, to: usize) {
        let Some(from) = self.get(first).map(|word| word.from) else {
            return;
        };
        let ahead = self.read.iter_mut().zip(&self.tokens).skip(first);
        for (read, _) in ahead.take_while(|(_, word)| word.from < to) {
            *read = true;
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

/// How long the token `text` starts with is: to the next space, or to its
/// `]]` when it starts with a bracket.
fn token_length(text: &str) -> usize {
    if text.starts_with('[') {
        return text.find("]]").map_or(text.len(), |close| close + 2);
    }
    text.find(char::is_whitespace).unwrap_or(text.len())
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
