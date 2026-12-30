//! What a key means on the card. Pure, so every key is a test. A key is its
//! name: the character it types, or `Escape`, `Enter`. `held` is a key that
//! is not a plain press: `Ctrl`, `Cmd` or `Alt` is down with it (that is the
//! browser's or the system's shortcut), or it is repeating because a finger
//! stayed on it (one press decides one capture, never the next one too).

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

/// What `key` does on the card at `step`. The first question has keys: `d`
/// do it now, `t` or `p` make a to-do, `w` waiting on someone, `e` an event,
/// `s` or `l` later, `x` delete, space skip (in the deck). The questions
/// after it have one, `Escape`, back to the first: a form never loses a
/// letter. Nothing here for `Escape` on the first question: that one leaves
/// the deck ([`leaves`]).
pub fn pick_for_key(step: Step, key: &str, held: bool, skippable: bool) -> Option<Pick> {
    if held {
        return None;
    }
    match step {
        Step::Decide => match key {
            "d" => Some(Pick::Decide(Quick::DoNow)),
            "p" | "t" => Some(Pick::Go(Step::Shape(Waiting::No))),
            "w" => Some(Pick::Go(Step::Shape(Waiting::Yes))),
            "e" => Some(Pick::Go(Step::Event)),
            "s" | "l" => Some(Pick::Go(Step::Later)),
            "x" => Some(Pick::Decide(Quick::Delete)),
            " " if skippable => Some(Pick::Skip),
            _ => None,
        },
        Step::Later | Step::Shape(_) | Step::Event => (key == "Escape").then_some(Pick::Go(Step::Decide)),
        Step::Doing => None,
    }
}

/// Whether `key` leaves the deck (or the process-now card).
pub fn leaves(key: &str, held: bool) -> bool {
    key == "Escape" && !held
}

/// Whether `key` finishes the form it was pressed in, whatever field has the
/// focus: `Ctrl` or `Cmd` with `Enter`, as in the capture surface.
pub fn finishes(key: &str, command: bool) -> bool {
    key == "Enter" && command
}

/// Whether `step`, reached by a key or by a tap, puts the keyboard in its
/// own first control rather than on the card. By a tap a form never does:
/// on a phone that would raise the keyboard over the form.
pub fn first_control_has_focus(step: Step, by_key: bool) -> bool {
    match step {
        Step::Decide => false,
        Step::Later | Step::Doing => true,
        Step::Shape(_) | Step::Event => by_key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMS: [Step; 4] = [Step::Later, Step::Shape(Waiting::No), Step::Shape(Waiting::Yes), Step::Event];

    #[test]
    fn each_key_on_the_first_question_picks_one_thing() {
        let key = |key: &str| pick_for_key(Step::Decide, key, false, true);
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
    fn a_held_key_or_a_shortcut_decides_nothing() {
        for key in ["d", "t", "w", "e", "s", "x", " "] {
            assert_eq!(pick_for_key(Step::Decide, key, true, true), None, "{key}");
        }
        assert_eq!(pick_for_key(Step::Event, "Escape", true, true), None);
        assert!(!leaves("Escape", true));
    }

    #[test]
    fn space_skips_only_in_the_deck() {
        assert_eq!(pick_for_key(Step::Decide, " ", false, true), Some(Pick::Skip));
        assert_eq!(pick_for_key(Step::Decide, " ", false, false), None);
    }

    #[test]
    fn a_form_never_loses_a_letter() {
        for step in FORMS {
            assert_eq!(pick_for_key(step, "d", false, true), None);
        }
        assert_eq!(pick_for_key(Step::Doing, "d", false, true), None);
    }

    #[test]
    fn escape_goes_back_one_question_then_leaves() {
        for step in FORMS {
            assert_eq!(pick_for_key(step, "Escape", false, true), Some(Pick::Go(Step::Decide)));
        }
        for step in [Step::Decide, Step::Doing] {
            assert_eq!(pick_for_key(step, "Escape", false, true), None, "left to the deck");
        }
        assert!(leaves("Escape", false) && !leaves("x", false));
    }

    #[test]
    fn a_form_is_finished_with_a_command_and_enter() {
        assert!(finishes("Enter", true));
        assert!(!finishes("Enter", false) && !finishes("a", true));
    }

    #[test]
    fn a_tap_never_raises_the_keyboard() {
        assert!(first_control_has_focus(Step::Event, true));
        assert!(!first_control_has_focus(Step::Event, false));
        assert!(!first_control_has_focus(Step::Shape(Waiting::Yes), false));
        assert!(
            first_control_has_focus(Step::Later, false),
            "a button takes the focus without a keyboard"
        );
        assert!(!first_control_has_focus(Step::Decide, true), "the card has the letters");
    }
}
