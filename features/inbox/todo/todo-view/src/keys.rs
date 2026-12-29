//! The keyboard of the to-dos, old Task's: `j` and `k` (or the arrows) walk
//! the rows, `n` goes to the add line, `?` lists the keys, and a key on a
//! focused to-do does what [`crate::board::key_for`] says. One listener for
//! the page rather than one per row, so a key with ctrl, cmd or alt stays the
//! browser's, and a key typed in a field stays a letter.

use dioxus::prelude::*;
use kit::components::Kbd;
use lucide_dioxus::X;

/// Listens for keys, and says `[key, shift, to-do]` for the ones that mean
/// something. It walks the rows itself: that is the page's focus, not state.
const KEYS: &str = r#"
const ac = new AbortController();
if (window.__todoKeys) window.__todoKeys.abort();
window.__todoKeys = ac;
const rows = () => [...document.querySelectorAll('[data-todo-row]')].filter((r) => r.offsetParent !== null);
const rowOf = (el) => (el && el.closest ? el.closest('[data-todo-row]') : null);
const focusRow = (r) => {
  if (!r) return;
  (r.querySelector('[data-row-focus]') || r).focus({ preventScroll: true });
  r.scrollIntoView({ block: 'nearest', inline: 'nearest' });
};
const rowWith = (id) => rows().find((r) => r.dataset.todoRow === id);
document.addEventListener('keydown', (e) => {
  if (!document.querySelector('[data-todos]')) { ac.abort(); return; }
  if (e.defaultPrevented || e.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
  const t = e.target;
  if (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName))) {
    if (e.key === 'Escape' && t.hasAttribute('data-todo-add')) t.blur();
    return;
  }
  if (document.querySelector('[data-todo-help]')) {
    if (e.key === '?' || e.key === 'Escape') { e.preventDefault(); dioxus.send(['?', false, '']); }
    return;
  }
  if (document.querySelector('[data-todo-sheet], [aria-modal="true"], [role="dialog"]')) return;
  const list = rows();
  const cur = rowOf(document.activeElement);
  const i = cur ? list.indexOf(cur) : -1;
  const k = e.key;
  const walk = (by) => {
    if (!list.length) return;
    e.preventDefault();
    const j = i < 0 ? (by > 0 ? 0 : list.length - 1) : Math.min(Math.max(i + by, 0), list.length - 1);
    focusRow(list[j]);
  };
  if (k === 'j' || (k === 'ArrowDown' && cur && !e.shiftKey)) return walk(1);
  if (k === 'k' || (k === 'ArrowUp' && cur && !e.shiftKey)) return walk(-1);
  if (k === '?') { e.preventDefault(); dioxus.send(['?', false, '']); return; }
  if (k === 'n') {
    const add = document.querySelector('[data-todo-add]');
    if (add) { e.preventDefault(); add.focus(); }
    return;
  }
  if (!cur) return;
  const sideways = (k === 'ArrowLeft' || k === 'ArrowRight') && e.shiftKey && cur.hasAttribute('data-board-card');
  if (!sideways && !['x', 's', 'e', 't', 'T', '1', '2', '3', '4'].includes(k)) return;
  e.preventDefault();
  // Completing one moves on down the list; everything else keeps the same
  // to-do in hand, wherever it went.
  const box = cur.querySelector('[role="checkbox"]');
  const completing = k === 'x' && (!box || box.getAttribute('aria-checked') !== 'true');
  const next = completing ? list[i + 1] || list[i - 1] : cur;
  const nextId = next ? next.dataset.todoRow : null;
  dioxus.send([k, e.shiftKey, cur.dataset.todoRow]);
  if (k === 'e' || !nextId) return;
  const lost = () => !document.activeElement || document.activeElement === document.body;
  setTimeout(() => { if (completing || lost()) focusRow(rowWith(nextId)); }, 120);
  setTimeout(() => { if (lost()) focusRow(rowWith(nextId)); }, 700);
}, { signal: ac.signal });
await new Promise((gone) => ac.signal.addEventListener('abort', gone));
"#;

/// Says whether the screen is a phone's: `@phone` and `@computer` work go by
/// it. Like the keys, it ends when another one starts, so visits do not pile
/// up listeners.
const PHONE: &str = r#"
const ac = new AbortController();
if (window.__todoWidth) window.__todoWidth.abort();
window.__todoWidth = ac;
const narrow = window.matchMedia('(max-width: 767px)');
narrow.addEventListener('change', () => {
  if (!document.querySelector('[data-todos]')) { ac.abort(); return; }
  dioxus.send(narrow.matches);
}, { signal: ac.signal });
dioxus.send(narrow.matches);
await new Promise((gone) => ac.signal.addEventListener('abort', gone));
"#;

/// A key that means something, whether shift was held, and the to-do it was
/// pressed on (nothing for a key about the page).
pub(crate) type Pressed = (String, bool, String);

/// Follows the page's keys and its width for as long as the to-dos are on
/// screen. It draws nothing.
#[component]
pub(crate) fn Listen(on_key: EventHandler<Pressed>, on_phone: EventHandler<bool>) -> Element {
    use_effect(move || {
        spawn(async move {
            let mut keys = document::eval(KEYS);
            while let Ok(pressed) = keys.recv::<Pressed>().await {
                on_key.call(pressed);
            }
        });
        spawn(async move {
            let mut width = document::eval(PHONE);
            while let Ok(phone) = width.recv::<bool>().await {
                on_phone.call(phone);
            }
        });
    });
    rsx! {}
}

/// Every key, in the order a person learns them: the keys, what joins them
/// and what they do.
const SHORTCUTS: [(&[&str], &str, &str); 11] = [
    (&["j", "k"], "/", "Next, previous to-do"),
    (&["Enter"], "", "Open it"),
    (&["x"], "", "Complete or reopen"),
    (&["s"], "", "Start or stop the clock"),
    (&["t"], "", "Due today"),
    (&["Shift", "t"], "+", "Due tomorrow"),
    (&["1", "4"], "to", "Priority, critical to low"),
    (&["Shift", "\u{2190} \u{2192}"], "+", "Move a card"),
    (&["Right click"], "", "Everything else"),
    (&["n"], "", "Add a to-do"),
    (&["?"], "", "This list"),
];

/// The keys, on the side of the screen while they are being learned.
#[component]
pub(crate) fn Shortcuts(on_close: EventHandler<()>) -> Element {
    rsx! {
        div {
            role: "dialog",
            aria_label: "Keyboard shortcuts",
            "data-todo-help": "true",
            class: "fixed bottom-4 right-4 z-50 w-80 rounded-xl border border-border bg-popover p-4 text-sm text-popover-foreground shadow-[0_12px_32px_-12px_rgb(0_0_0/0.5)]",
            div { class: "mb-3 flex items-center justify-between",
                h2 { class: "font-medium", "Keyboard shortcuts" }
                button {
                    r#type: "button",
                    class: "tap flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                    aria_label: "Close",
                    onclick: move |_| on_close.call(()),
                    X { size: 15 }
                }
            }
            dl { class: "grid grid-cols-[auto_1fr] items-center gap-x-4 gap-y-2",
                for (keys, joined, what) in SHORTCUTS {
                    dt { key: "{what}", class: "flex items-center gap-1",
                        for (at, key) in keys.iter().enumerate() {
                            if at > 0 {
                                span { class: "text-xs text-muted-foreground", "{joined}" }
                            }
                            Kbd { "{key}" }
                        }
                    }
                    dd { class: "text-muted-foreground", "{what}" }
                }
            }
        }
    }
}
