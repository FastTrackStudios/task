//! The line a to-do is added on: its words are read as they are typed (title,
//! tags, contexts, project, priority, due, estimate, repeat) and what was
//! understood shows as chips before it is added. A `+project` there is none
//! by shows as a new one, and is made with the to-do.

use dioxus::prelude::*;
use kit::environment::use_environment;
use lucide_dioxus::{FolderPlus, Hash, Plus};
use project::ProjectId;

use crate::board::{due_pill, estimate_word, priority_word, repeat_words};

/// What the quick-add line understood, as chips (nothing for plain words).
pub fn preview_chips(draft: &capture_parser::Draft) -> Vec<String> {
    let mut chips = Vec::new();
    chips.extend(draft.tags.iter().map(|tag| format!("#{tag}")));
    chips.extend(draft.contexts.iter().map(|context| format!("@{context}")));
    chips.extend(draft.projects.iter().map(|project| format!("+{project}")));
    if let Some(priority) = draft.priority {
        chips.push(format!("!{}", priority_word(priority)));
    }
    if let Some(due) = draft.due {
        chips.push(format!("due {}", kit::format::date_short(due)));
    }
    if let Some(estimate) = draft.estimate {
        chips.push(format!("~{}", estimate_word(estimate)));
    }
    if let Some(repeat) = &draft.repeat {
        chips.push(repeat_words(&repeat.rule));
    }
    chips
}

/// The project these words name that there is none of yet: adding the to-do
/// makes it. Nothing when any project they name is known, because that is the
/// one the to-do goes in.
pub fn unknown_project(draft: &capture_parser::Draft, known: &[(ProjectId, String)]) -> Option<String> {
    if capture_parser::infer_project(&draft.projects, known).is_some() {
        return None;
    }
    draft.projects.first().map(|name| name.trim().to_string())
}

/// The `+project` being typed at the end of `text`, without its `+`.
fn half_typed(text: &str) -> Option<&str> {
    let last = text.rsplit(char::is_whitespace).next()?;
    last.strip_prefix('+')
}

/// The projects that finish the `+project` being typed, up to five, the ones
/// that start with it first.
pub fn completions(text: &str, known: &[(ProjectId, String)]) -> Vec<String> {
    let Some(typed) = half_typed(text).map(str::to_lowercase) else {
        return Vec::new();
    };
    let mut hits: Vec<&String> = known
        .iter()
        .map(|(_, name)| name)
        .filter(|name| name.to_lowercase().contains(&typed))
        .collect();
    if hits.iter().any(|name| name.to_lowercase() == typed) {
        return Vec::new();
    }
    hits.sort_by_key(|name| !name.to_lowercase().starts_with(&typed));
    hits.into_iter().take(5).cloned().collect()
}

/// `text` with its half-typed `+project` replaced by the whole of `name`.
pub fn completed(text: &str, name: &str) -> String {
    let kept = half_typed(text).map_or(text, |typed| &text[..text.len() - typed.len() - 1]);
    format!("{kept}[[{name}]] ")
}

const CHIP: &str = "inline-flex min-w-0 max-w-[16rem] items-center gap-1 rounded-full px-2 py-0.5 text-xs leading-4";

/// The add line. `on_add` says whether the words were taken; they stay where
/// they are when not.
#[component]
pub(crate) fn QuickAdd(names: Vec<(ProjectId, String)>, on_add: Callback<String, bool>) -> Element {
    let environment = use_environment();
    let mut text = use_signal(String::new);
    let today = environment.today();
    let words = text();
    let has_words = !words.trim().is_empty();
    let draft = capture_parser::parse(&words, today);
    let unknown = unknown_project(&draft, &names);
    let due = draft.due.map(|due| due_pill(due, today, false));
    // The project and the date are drawn on their own.
    let chips: Vec<String> = preview_chips(&draft)
        .into_iter()
        .filter(|chip| !chip.starts_with('+') && !chip.starts_with("due "))
        .collect();
    let project = capture_parser::infer_project(&draft.projects, &names)
        .and_then(|id| names.iter().find(|(known, _)| *known == id).map(|(_, name)| name.clone()));
    let offered = completions(&words, &names);
    let understood = has_words && (!chips.is_empty() || due.is_some() || project.is_some() || unknown.is_some() || !offered.is_empty());
    let submit = use_callback(move |()| {
        let words = text.peek().trim().to_string();
        if !words.is_empty() && on_add.call(words) {
            text.set(String::new());
        }
    });
    rsx! {
        div { class: "flex flex-col gap-2",
            div { class: "flex items-center gap-2 rounded-xl border border-border bg-card pl-3 pr-1 transition-colors focus-within:border-primary/50",
                span { class: "shrink-0 text-muted-foreground", Plus { size: 18 } }
                input {
                    class: "h-12 min-w-0 flex-1 bg-transparent text-[16px] text-foreground outline-none placeholder:text-muted-foreground md:h-10 md:text-[14px]",
                    r#type: "text",
                    autocomplete: "off",
                    enterkeyhint: "done",
                    aria_label: "Add a to-do",
                    placeholder: "Add: call Ana friday !high",
                    "data-todo-add": "true",
                    value: "{text}",
                    oninput: move |event| text.set(event.value()),
                    onkeydown: move |event: KeyboardEvent| {
                        if event.key() == Key::Named(NamedKey::Enter) && !event.is_composing() {
                            event.prevent_default();
                            submit.call(());
                        }
                    },
                }
                if has_words {
                    button {
                        r#type: "button",
                        class: "flex h-11 shrink-0 items-center rounded-lg px-3.5 text-[15px] font-semibold text-primary transition-colors hover:bg-primary/10 active:bg-primary/10 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:h-8 md:text-[13px]",
                        onclick: move |_| submit.call(()),
                        "Add"
                    }
                }
            }
            if understood {
                div { class: "flex flex-wrap items-center gap-1.5 px-1",
                    if let Some((label, tone)) = due {
                        span { class: "{CHIP} {tone}", "{label}" }
                    }
                    if let Some(project) = project {
                        span { class: "{CHIP} bg-primary/10 text-foreground/85",
                            span { class: "shrink-0 text-primary", Hash { size: 11 } }
                            span { class: "truncate", "{project}" }
                        }
                    }
                    if let Some(name) = unknown {
                        span { class: "{CHIP} border border-dashed border-primary/50 text-foreground/85",
                            span { class: "shrink-0 text-primary", FolderPlus { size: 11 } }
                            span { class: "truncate", "New project: {name}" }
                        }
                    }
                    for chip in chips {
                        span { key: "{chip}", class: "{CHIP} bg-muted text-muted-foreground", span { class: "truncate", "{chip}" } }
                    }
                    for name in offered {
                        button {
                            key: "+{name}",
                            r#type: "button",
                            class: "inline-flex min-h-11 min-w-0 max-w-[16rem] items-center gap-1.5 rounded-full border border-border px-3 text-[14px] text-foreground transition-colors hover:bg-accent active:bg-foreground/[0.06] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:min-h-7 md:px-2.5 md:text-xs",
                            // The field keeps the keyboard.
                            onpointerdown: move |event: PointerEvent| event.prevent_default(),
                            onmousedown: move |event: MouseEvent| event.prevent_default(),
                            onclick: {
                                let name = name.clone();
                                move |_| {
                                    let next = completed(&text.peek(), &name);
                                    text.set(next);
                                }
                            },
                            span { class: "shrink-0 text-primary", Hash { size: 12 } }
                            span { class: "truncate", "{name}" }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Vec<(ProjectId, String)> {
        ["House", "Going Home", "Album"]
            .map(|name| (ProjectId(name.to_lowercase()), name.to_string()))
            .to_vec()
    }

    fn draft(words: &str) -> capture_parser::Draft {
        capture_parser::parse(words, "2026-12-11".parse().expect("a date"))
    }

    #[test]
    fn a_project_there_is_none_of_is_offered_as_new() {
        assert_eq!(unknown_project(&draft("Paint +Garage"), &known()).as_deref(), Some("Garage"));
        assert_eq!(unknown_project(&draft("Paint +house"), &known()), None);
        assert_eq!(
            unknown_project(&draft("Paint +garage +house"), &known()),
            None,
            "it goes in the one there is"
        );
        assert_eq!(unknown_project(&draft("Paint"), &known()), None);
    }

    #[test]
    fn a_half_typed_project_is_finished_by_name() {
        assert_eq!(completions("Paint +ho", &known()), ["House", "Going Home"]);
        assert_eq!(completions("Paint +house", &known()), Vec::<String>::new(), "it is whole");
        assert!(completions("Paint +ho now", &known()).is_empty(), "only the one being typed");
        assert!(completions("Paint", &known()).is_empty());
        let whole = completed("Paint +ho", "Going Home");
        assert_eq!(whole, "Paint [[Going Home]] ");
        assert_eq!(draft(&whole).projects, ["Going Home"]);
    }

    #[test]
    fn a_repeat_shows_as_words() {
        assert!(preview_chips(&draft("Water plants every monday")).contains(&"every Mon".to_string()));
    }
}
