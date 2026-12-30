//! The board as it is drawn: a column per status, side by side, a card
//! dragged between them with a mouse or a pen. Ported from old Task's
//! `kanban.rs`. A finger scrolls the board, one column at a time, and moves a
//! card from its menu; the keyboard moves one with shift and the arrows. What
//! a move does is [`crate::board::moves`].

use dioxus::prelude::*;
use kit::{environment::use_environment, signals::set_if_changed};
use lucide_dioxus::Ellipsis;
use todo::{Status, TodoId};

use crate::{
    board::{Act, Column, Press},
    list::{FactsLine, Hands, Marks, edge, use_hold},
    menu::{MenuAt, Page},
    rows::RowData,
};

/// How many cards a column draws before "Show more".
fn page(column: Column) -> usize {
    match column {
        Column::Done | Column::Cancelled => 20,
        Column::Open | Column::InProgress | Column::Waiting => 40,
    }
}

/// A card being dragged. Each thing has a signal of its own, so a pointer
/// that moves redraws the card in the air and nothing else.
#[derive(Clone, Copy, PartialEq)]
struct Drag {
    press: Signal<Option<Press>>,
    /// The card pressed, to draw under the pointer.
    card: Signal<Option<RowData>>,
    lifted: Signal<bool>,
    over: Signal<Option<Column>>,
    at: Signal<(f64, f64)>,
    /// The click that ends a drag opens nothing.
    swallow_click: Signal<bool>,
}

fn use_drag() -> Drag {
    Drag {
        press: use_signal(|| None),
        card: use_signal(|| None),
        lifted: use_signal(|| false),
        over: use_signal(|| None),
        at: use_signal(|| (0.0, 0.0)),
        swallow_click: use_signal(|| false),
    }
}

impl Drag {
    /// Where the card in the air came from, if one is.
    fn came_from(self) -> Option<Column> {
        if !(self.lifted)() {
            return None;
        }
        self.press.read().as_ref().map(|press| press.from)
    }

    fn pressed(mut self, card: RowData, press: Press) {
        self.at.set((press.x, press.y));
        self.card.set(Some(card));
        self.press.set(Some(press));
    }

    /// The pointer moved over `over`: past a few pixels the card lifts.
    fn moved(mut self, over: Column, x: f64, y: f64) {
        let press = self.press.peek().clone();
        let Some(press) = press else {
            return;
        };
        let lifted = *self.lifted.peek();
        if !lifted {
            if !press.lifted_at(x, y) {
                return;
            }
            self.lifted.set(true);
            self.swallow_click.set(true);
        }
        self.at.set((x, y));
        set_if_changed(&mut self.over, Some(over));
    }

    /// Let go: the card and the column it goes to, if it goes anywhere.
    fn released(self) -> Option<(TodoId, Column)> {
        let press = self.press.peek().clone();
        let (lifted, over) = (*self.lifted.peek(), *self.over.peek());
        self.put_back();
        let press = press?;
        let (_, to) = press.released_over(lifted, over)?;
        Some((press.card, to))
    }

    /// The card is where it was.
    fn put_back(mut self) {
        set_if_changed(&mut self.press, None);
        set_if_changed(&mut self.card, None);
        set_if_changed(&mut self.lifted, false);
        set_if_changed(&mut self.over, None);
    }
}

/// The board.
#[component]
pub(crate) fn Board(columns: Vec<(Column, Vec<RowData>)>) -> Element {
    let drag = use_drag();
    let hold_still = if drag.came_from().is_some() {
        "cursor-grabbing"
    } else {
        "snap-x snap-mandatory"
    };
    rsx! {
        div {
            class: "flex min-h-[55vh] min-w-0 scroll-px-5 select-none gap-4 overflow-x-auto px-5 pb-2 [scrollbar-width:thin] md:-mx-8 md:scroll-px-8 md:gap-3 md:px-8 {hold_still}",
            "data-board": "true",
            // Let go between columns, or off the board: the card goes back.
            onpointerup: move |_| drag.put_back(),
            onpointerleave: move |_| drag.put_back(),
            onpointercancel: move |_| drag.put_back(),
            for (column, cards) in columns {
                ColumnView { key: "{column.label()}", column, cards, drag }
            }
        }
        InTheAir { drag }
    }
}

/// The card in the air, under the pointer.
#[component]
fn InTheAir(drag: Drag) -> Element {
    let card = if (drag.lifted)() { drag.card.read().clone() } else { None };
    let Some(card) = card else {
        return rsx! {};
    };
    let (x, y) = (drag.at)();
    let style = format!("transform: translate({:.0}px, {:.0}px) rotate(1.5deg);", x - 24.0, y - 16.0);
    rsx! {
        div {
            class: "pointer-events-none fixed left-0 top-0 z-50 flex w-64 flex-col gap-1.5 rounded-lg border border-primary/60 bg-card p-2.5 opacity-95 shadow-[0_24px_48px_-12px_rgb(0_0_0/0.7)]",
            style: "{style}",
            aria_hidden: "true",
            span { class: "line-clamp-3 break-words text-sm text-foreground", "{card.title}" }
            div { class: "flex flex-wrap items-center gap-1.5 empty:hidden", Marks { row: card.clone() } }
        }
    }
}

#[component]
fn ColumnView(column: Column, cards: Vec<RowData>, drag: Drag) -> Element {
    let hands = use_context::<Hands>();
    let mut limit = use_signal(|| page(column));
    // A place to drop only for a card from another column.
    let from = drag.came_from();
    let target = from.is_some_and(|from| from != column) && (drag.over)() == Some(column);
    let frame = if target {
        "border-primary/60 bg-primary/5"
    } else {
        "border-border bg-muted/20"
    };
    let count = cards.len();
    let left = count.saturating_sub(limit());
    let more = left.min(page(column));
    rsx! {
        section {
            class: "flex w-[82vw] max-w-xs shrink-0 snap-start flex-col gap-2 rounded-xl transition-colors md:border md:p-2 sm:w-72 xl:w-0 xl:min-w-44 xl:max-w-none xl:flex-1 {frame}",
            "data-column": "{column.label()}",
            onpointermove: move |event: PointerEvent| {
                let at = event.client_coordinates();
                drag.moved(column, at.x, at.y);
            },
            onpointerup: move |event: PointerEvent| {
                // Handled here: the board's own would put it back.
                event.stop_propagation();
                if let Some((id, to)) = drag.released() {
                    hands.act.call((id, Act::To(to)));
                }
            },
            h2 { class: "flex items-center gap-2 px-1 py-1",
                span { class: "size-2 shrink-0 rounded-full {column.dot()}" }
                span { class: "min-w-0 truncate text-[15px] font-semibold text-foreground/50 md:text-xs md:uppercase md:tracking-wider md:text-foreground", "{column.label()}" }
                span { class: "ml-auto text-xs tabular-nums text-muted-foreground", "{count}" }
            }
            if count == 0 || target {
                div {
                    class: if target {
                        "rounded-lg border border-dashed border-primary/60 px-3 py-6 text-center text-xs text-foreground"
                    } else {
                        "rounded-lg border border-dashed border-border/60 px-3 py-6 text-center text-xs text-muted-foreground"
                    },
                    if target { "Move to {column.label()}" } else { "No to-dos" }
                }
            }
            for card in cards.into_iter().take(limit()) {
                CardView { key: "{card.id}", card, column, drag }
            }
            if left > 0 {
                button {
                    r#type: "button",
                    class: "flex min-h-11 items-center justify-center rounded-lg text-[13px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground active:bg-foreground/[0.06] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:min-h-8",
                    onclick: move |_| limit += page(column),
                    "Show {more} more"
                }
            }
        }
    }
}

/// One card. The keyboard treats it as a row that can also move sideways.
#[component]
fn CardView(card: RowData, column: Column, drag: Drag) -> Element {
    let hands = use_context::<Hands>();
    let environment = use_environment();
    let hold = use_hold();
    let mut menu = hands.menu;
    let mut swallow_click = drag.swallow_click;
    let id = card.id.clone();
    let lifted = use_memo({
        let id = card.id.clone();
        move || (drag.lifted)() && drag.press.read().as_ref().is_some_and(|press| press.card == id)
    });
    let look = if lifted() {
        "border-dashed border-border opacity-40"
    } else {
        "cursor-pointer border-border shadow-sm hover:border-primary/50 has-[[data-row-focus]:focus-visible]:border-primary has-[[data-row-focus]:focus-visible]:ring-1 has-[[data-row-focus]:focus-visible]:ring-primary"
    };
    let bar = match edge(card.priority) {
        kit::check::Edge::Critical => "md:border-l-2 md:border-l-rose-400",
        kit::check::Edge::High => "md:border-l-2 md:border-l-amber-400",
        kit::check::Edge::Low | kit::check::Edge::Plain => "",
    };
    let strike = if matches!(card.status, Status::Done | Status::Cancelled) {
        "text-muted-foreground line-through"
    } else {
        "text-foreground"
    };
    let open_menu = use_callback({
        let id = card.id.clone();
        move |at: Option<(f64, f64)>| {
            menu.set(Some(MenuAt {
                id: id.clone(),
                page: Page::Main,
                at,
            }));
        }
    });
    rsx! {
        article {
            class: "group relative flex select-none flex-col gap-1.5 rounded-lg border bg-card p-2.5 pr-11 text-left transition-[border-color,opacity] [-webkit-touch-callout:none] active:bg-accent/40 md:pr-9 {look} {bar}",
            "data-todo-row": "{card.id}",
            "data-board-card": "true",
            onpointerdown: {
                let (hold, environment, card) = (hold.clone(), environment.clone(), card.clone());
                move |event: PointerEvent| {
                    swallow_click.set(false);
                    // A finger scrolls the board, and holds for the menu.
                    if event.pointer_type() == "touch" {
                        hold.down(&environment, move || open_menu.call(None));
                        return;
                    }
                    hold.forget();
                    let at = event.client_coordinates();
                    let press = Press {
                        card: card.id.clone(),
                        from: column,
                        x: at.x,
                        y: at.y,
                    };
                    drag.pressed(card.clone(), press);
                }
            },
            onpointerup: {
                let hold = hold.clone();
                move |_| hold.up()
            },
            onpointercancel: {
                let hold = hold.clone();
                move |_| hold.up()
            },
            oncontextmenu: {
                let hold = hold.clone();
                move |event: MouseEvent| {
                    event.prevent_default();
                    drag.put_back();
                    if !hold.is_held() {
                        let at = event.client_coordinates();
                        open_menu.call(MenuAt::place(at.x, at.y));
                    }
                }
            },
            onclick: {
                let (hold, id) = (hold.clone(), id.clone());
                move |_| {
                    let dragged = *swallow_click.peek();
                    swallow_click.set(false);
                    if !dragged && !hold.swallows() {
                        hands.act.call((id.clone(), Act::Open));
                    }
                }
            },
            button {
                r#type: "button",
                "data-row-focus": "true",
                class: "min-w-0 text-left focus-visible:outline-none",
                aria_keyshortcuts: "Shift+ArrowLeft Shift+ArrowRight",
                span { class: "line-clamp-3 break-words text-[17px] leading-[22px] md:text-sm md:leading-5 {strike}", "{card.title}" }
            }
            FactsLine { row: card.clone() }
            div { class: "hidden flex-wrap items-center gap-x-1.5 gap-y-1 empty:hidden md:flex", Marks { row: card.clone() } }
            // Always there for a finger: the way a card moves without a
            // mouse.
            div { class: "absolute right-1 top-1",
                button {
                    r#type: "button",
                    class: "tap flex size-9 items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground focus-visible:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:size-7 pointer-fine:opacity-0 pointer-fine:group-hover:opacity-100 pointer-fine:group-focus-within:opacity-100",
                    aria_label: "Move or change",
                    aria_haspopup: "menu",
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        let at = event.client_coordinates();
                        open_menu.call(MenuAt::place(at.x, at.y));
                    },
                    Ellipsis { size: 16 }
                }
            }
        }
    }
}
