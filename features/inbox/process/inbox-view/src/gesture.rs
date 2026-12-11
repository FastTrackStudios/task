//! What a key means on the card. Pure, so every key is a test.

/// Which question the card is asking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// What it is: every outcome, one tap each.
    Decide,
    /// Choosing when it comes back.
    Later,
    /// Shaping the to-do (or the one waiting on someone).
    Shape(Waiting),
    /// Making an event of it.
    Event,
    /// Doing it now: the to-do exists and its clock is running.
    Doing,
}

/// Whether the shaping form is for a to-do waiting on someone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    No,
    Yes,
}

/// A decision taken without asking more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    DoNow,
    Project,
    Done,
    Delete,
}

/// What a key picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Go(Step),
    Decide(Quick),
    Skip,
}

/// What `key` does on the card at `step`. Only the first question has
/// keys: `d` do it now, `t` or `p` make a to-do, `w` waiting on someone,
/// `e` an event, `s` or `l` later, `x` delete, space skip (in the deck).
/// Nothing while the person is typing: the card gives keys only to the
/// first question, so a form never loses a letter.
pub fn pick_for_key(step: Step, key: &str, skippable: bool) -> Option<Pick> {
    if step != Step::Decide {
        return None;
    }
    match key {
        "d" => Some(Pick::Decide(Quick::DoNow)),
        "p" | "t" => Some(Pick::Go(Step::Shape(Waiting::No))),
        "w" => Some(Pick::Go(Step::Shape(Waiting::Yes))),
        "e" => Some(Pick::Go(Step::Event)),
        "s" | "l" => Some(Pick::Go(Step::Later)),
        "x" => Some(Pick::Decide(Quick::Delete)),
        " " if skippable => Some(Pick::Skip),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_on_the_first_question_picks_one_thing() {
        let key = |key: &str| pick_for_key(Step::Decide, key, true);
        assert_eq!(key("d"), Some(Pick::Decide(Quick::DoNow)));
        assert_eq!(key("t"), Some(Pick::Go(Step::Shape(Waiting::No))));
        assert_eq!(key("p"), key("t"));
        assert_eq!(key("w"), Some(Pick::Go(Step::Shape(Waiting::Yes))));
        assert_eq!(key("e"), Some(Pick::Go(Step::Event)));
        assert_eq!(key("l"), Some(Pick::Go(Step::Later)));
        assert_eq!(key("s"), key("l"));
        assert_eq!(key("x"), Some(Pick::Decide(Quick::Delete)));
        assert_eq!(key("q"), None);
    }

    #[test]
    fn space_skips_only_in_the_deck() {
        assert_eq!(pick_for_key(Step::Decide, " ", true), Some(Pick::Skip));
        assert_eq!(pick_for_key(Step::Decide, " ", false), None);
    }

    #[test]
    fn a_form_never_loses_a_letter() {
        for step in [Step::Later, Step::Shape(Waiting::No), Step::Event, Step::Doing] {
            assert_eq!(pick_for_key(step, "d", true), None);
        }
    }
}
