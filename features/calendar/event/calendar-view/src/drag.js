// The calendar's pointer. Everything between a press and its release happens
// here, in the page: a copy of what is held is moved by transform, and
// nothing is drawn again underneath. Rust hears one message when it is let go
// (drag.rs reads it, plan.rs says what it means), so a finger costs the app
// nothing while it moves. Keys and sideways swipes are here too: they are the
// same kind of thing, and must not reach a field or a dialog.
//
// What it reads from the page, and nothing else:
//   [data-column][data-day]        a day's 24 hours, drawn to scale
//   [data-key][data-start][data-end]  a block, in minutes of its column's day
//   [data-edge="start|end"]        a block's handles
//   [data-bar]                     a bar over whole days (with data-key)
//   [data-cell][data-day]          a day a bar can be let go on; data-over is
//                                  written on the one under the pointer
//   [data-todo][data-length]       a to-do waiting for a place
//   [data-readonly]                not to be moved
//   [data-pattern="new|todo|time"] hidden, what a new block and the time
//                                  look like; [data-part="title|time"] inside
//   [data-scroller], [data-head]   what scrolls, and what stays on top of it
//   [data-swipe="page|week"], [data-page]
const SNAP = 15; // minutes
const DAY = 1440;
const HOUR = 60;
const HOLD = 300; // ms a finger rests before it lifts
const SLOP = 10; // px a resting finger may wander
const TRAVEL = 4; // px a mouse moves before a click is a drag
const SWIPE = 70; // px sideways that turn the page
const DRIFT = 50; // px a swipe may wander up or down
const DRAWER = 28; // px at the left edge that are the shell's drawer's
const SETTLE = 400; // ms a copy waits for the page to be drawn again
const NEAR = 56; // px from an edge that scroll the page
const FADED = '0.15';

const pause = (ms) => new Promise((done) => setTimeout(done, ms));
let root = null;
for (let tries = 0; tries < 40 && !root; tries += 1) {
  root = document.getElementById('calendar-surface');
  if (!root) await pause(50);
}

if (root) {
  const leave = new AbortController();
  const on = (at, name, act, how = {}) => at.addEventListener(name, act, { ...how, signal: leave.signal });
  const send = (message) => dioxus.send(JSON.stringify(message));
  const all = (what) => [...root.querySelectorAll(what)];
  const clamp = (value, low, high) => Math.min(Math.max(value, low), high);
  const snap = (minute) => Math.round(minute / SNAP) * SNAP;
  const down = (minute, step) => Math.floor(minute / step) * step;
  const inside = (box, x, y) => x >= box.left && x < box.right && y >= box.top && y < box.bottom;
  const calm = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  let held = null; // what the pointer has hold of, lifted or not yet
  let settling = null; // a copy let go of, waiting for the page
  let pressed = null; // the last press that was only a press
  let quiet = 0; // until then a click is the end of a drag

  // "9 – 10:15 AM", as words.rs writes it.
  const clock = (minute) => {
    const at = ((minute % DAY) + DAY) % DAY;
    const [hour, rest] = [Math.floor(at / 60), at % 60];
    return [`${hour % 12 || 12}${rest ? `:${String(rest).padStart(2, '0')}` : ''}`, hour < 12 ? 'AM' : 'PM'];
  };
  const stretch = (start, end) => {
    const [[from, half], [to, other]] = [clock(start), clock(end)];
    return half === other ? `${from} \u2013 ${to} ${other}` : `${from} ${half} \u2013 ${to} ${other}`;
  };

  // ── Where things are ───────────────────────────────────────────────
  const away = (value, low, high) => Math.max(low - value, value - high, 0);
  const nearest = (nodes, x, y) => {
    let best = null;
    for (const node of nodes) {
      const box = node.getBoundingClientRect();
      const far = away(y, box.top, box.bottom - 1) * 10000 + away(x, box.left, box.right - 1);
      if (!best || far < best.far) best = { node, far };
    }
    return best && best.node;
  };
  const columnAt = (x) => {
    const columns = all('[data-column]');
    return nearest(columns, x, columns[0] ? columns[0].getBoundingClientRect().top : 0);
  };
  const minuteAt = (column, y) => {
    const box = column.getBoundingClientRect();
    return ((y - box.top) / box.height) * DAY;
  };
  // The part of the scroller that shows its content: under what stays on
  // top, above the phone's tab bar (its scroll padding).
  const view = () => {
    const scroller = root.querySelector('[data-scroller]');
    if (!scroller) return null;
    const box = scroller.getBoundingClientRect();
    const head = scroller.querySelector('[data-head]');
    return {
      scroller,
      left: box.left,
      right: box.right,
      top: box.top + (head ? head.offsetHeight : 0),
      bottom: box.bottom - (parseFloat(getComputedStyle(scroller).scrollPaddingBottom) || 0),
    };
  };

  // What a press at a point has hold of. The handles are measured, not asked
  // for: a button does not always say which of its parts was pressed.
  const grabbed = (target, x, y) => {
    const chip = target.closest('[data-todo]');
    if (chip) return { kind: 'todo', node: chip };
    let bar = target.closest('[data-bar]');
    if (!bar && target.closest('[data-cell]')) {
      // A finger's tap goes through a month's bars to the day; its hold
      // does not.
      bar = all('[data-bar]').find((node) => inside(node.getBoundingClientRect(), x, y));
    }
    if (bar) return { kind: 'bar', node: bar };
    const block = target.closest('[data-key][data-start]');
    if (block) {
      const edge = [...block.querySelectorAll('[data-edge]')].find((node) => inside(node.getBoundingClientRect(), x, y));
      return { kind: edge ? edge.dataset.edge : 'move', node: block };
    }
    const column = target.closest('[data-column]');
    return column ? { kind: 'new', node: column } : { kind: 'none', node: null };
  };

  // ── Where what is held would go ────────────────────────────────────
  const place = () => {
    const { kind, x, column: home, minute: at, start, end } = held;
    const seen = view();
    if (kind === 'todo') {
      if (!seen || !home || x < seen.left || x >= seen.right || held.y < seen.top || held.y > seen.bottom) return null;
      const column = columnAt(x);
      const from = clamp(snap(minuteAt(column, held.y) - SNAP / 2), 0, Math.max(0, DAY - held.length));
      return { column, start: from, end: from + held.length };
    }
    // Past the edge of the hours it is held at the edge, and never put down
    // at an hour that is out of sight.
    const y = seen ? clamp(held.y, Math.min(seen.top, held.y0), Math.max(seen.bottom, held.y0)) : held.y;
    const column = kind === 'move' ? columnAt(x) : home;
    const travel = minuteAt(column, y) - at;
    const still = Math.abs(travel) < SNAP / 2;
    switch (kind) {
      case 'move': {
        const from = still ? start : clamp(snap(start + travel), Math.min(0, start), DAY - SNAP);
        return { column, start: from, end: from + end - start };
      }
      case 'start':
        return { column, start: still ? start : clamp(snap(start + travel), 0, Math.min(end, DAY) - SNAP), end };
      case 'end':
        return { column, start, end: still ? end : clamp(snap(end + travel), Math.max(start, 0) + SNAP, DAY) };
      default: {
        if (held.touch) {
          // An hour under the finger, longer the way the finger goes.
          return {
            column,
            start: travel < 0 && !still ? clamp(snap(start + travel), 0, start) : start,
            end: travel > 0 && !still ? clamp(snap(end + travel), end, DAY) : end,
          };
        }
        const [first, last] = [down(at, SNAP), clamp(snap(minuteAt(column, y)), 0, DAY)];
        return { column, start: Math.min(first, last), end: Math.max(first + SNAP, last) };
      }
    }
  };

  // ── The copy ───────────────────────────────────────────────────────
  const pattern = (name) => {
    const made = root.querySelector(`[data-pattern="${name}"]`)?.cloneNode(true) ?? document.createElement('div');
    made.removeAttribute('data-pattern');
    made.removeAttribute('hidden');
    return made;
  };
  const bare = (node) => {
    for (const at of [node, ...node.querySelectorAll('*')]) {
      for (const { name } of [...at.attributes]) {
        if (name === 'id' || (name.startsWith('data-') && name !== 'data-part')) at.removeAttribute(name);
      }
    }
    node.setAttribute('aria-hidden', 'true');
    return node;
  };
  const say = (node, part, words) => {
    const at = node && node.querySelector(`[data-part="${part}"]`);
    if (at && at.textContent !== words) at.textContent = words;
    return at;
  };
  const face = (node) => {
    node.style.cssText = 'position:absolute;inset:0;width:auto;height:auto;margin:0;';
    if (!calm) node.style.transition = 'transform 120ms ease-out';
    node.style.boxShadow = '0 14px 34px -10px rgb(0 0 0 / 0.65)';
    return node;
  };
  const fade = (key, value) => {
    for (const node of all('[data-key], [data-todo]')) {
      if (node.dataset.key === key || node.dataset.todo === key) node.style.opacity = value;
    }
  };

  const makeCopy = () => {
    const { kind, node } = held;
    const layer = document.createElement('div');
    layer.style.cssText = 'position:fixed;left:0;top:0;z-index:70;pointer-events:none;will-change:transform;user-select:none;';
    const copy = { layer, flat: null, block: null, pill: null };
    if (kind === 'todo' || kind === 'bar') {
      const box = node.getBoundingClientRect();
      copy.flat = face(bare(node.cloneNode(true)));
      Object.assign(copy, { dx: held.x0 - box.left, dy: held.y0 - box.top, w: box.width, h: box.height });
    }
    if (kind !== 'bar') {
      const like = kind === 'todo' || kind === 'new' ? pattern(kind) : bare(node.cloneNode(true));
      if (kind === 'todo') say(like, 'title', node.dataset.title || node.textContent);
      copy.block = face(like);
      copy.pill = pattern('time');
      copy.pill.style.cssText = 'position:absolute;left:0;top:0;z-index:2;white-space:nowrap;';
    }
    layer.append(...[copy.flat, copy.block, copy.pill].filter(Boolean));
    document.body.append(layer);
    if (held.touch) {
      // Up off the page, to say it has been picked up.
      requestAnimationFrame(() => {
        for (const at of [copy.flat, copy.block]) if (at && !at.style.clipPath) at.style.transform = 'scale(1.03)';
      });
    }
    return copy;
  };
  const show = (node, seen) => {
    if (node) node.style.display = seen ? '' : 'none';
  };
  const lay = (copy, x, y, w, h, eased) => {
    copy.layer.style.transition = eased && !calm ? 'transform 90ms ease-out, height 90ms ease-out' : 'none';
    copy.layer.style.width = `${w}px`;
    copy.layer.style.height = `${h}px`;
    copy.layer.style.transform = `translate3d(${x}px, ${y}px, 0)`;
  };

  // One frame: the copy to where the pointer has taken it.
  const draw = (eased) => {
    const { copy } = held;
    if (held.kind === 'bar') {
      lay(copy, held.x - copy.dx, held.y - copy.dy, copy.w, copy.h, false);
      const cell = nearest(all('[data-cell]'), held.x, held.y);
      if (cell !== held.cell) {
        held.cell?.removeAttribute('data-over');
        cell?.setAttribute('data-over', '');
        held.cell = cell;
      }
      return;
    }
    const to = place();
    const landed = held.place !== undefined && !!held.place === !!to;
    held.place = to;
    show(copy.flat, !to);
    show(copy.block, !!to);
    if (!to) {
      show(copy.pill, false);
      lay(copy, held.x - copy.dx, held.y - copy.dy, copy.w, copy.h, false);
      return;
    }
    const box = to.column.getBoundingClientRect();
    const minute = box.height / DAY;
    const [x, y] = [box.left + 2, box.top + to.start * minute];
    const [w, h] = [box.width - 5, Math.max((to.end - to.start) * minute - 2, 14)];
    lay(copy, x, y, w, h, eased && landed);
    // What is taller than the hours in sight stays under the days above them
    // and over nothing below; its shadow may go a little further.
    const seen = view();
    const over = seen ? Math.max(seen.top - y, 0) : 0;
    const under = seen ? Math.max(y + h - seen.bottom, 0) : 0;
    copy.block.style.clipPath = over || under ? `inset(${over || -40}px -40px ${under || -40}px -40px)` : '';
    // Cut to the hours it cannot be larger than them too.
    if (over || under) copy.block.style.transform = '';
    const words = stretch(to.start, to.end);
    const time = say(copy.block, 'time', words);
    // A finger covers what it holds, and a small block has no room, or was
    // drawn without its time: the time is above it then.
    const outside = held.touch || h < 40 || !time?.offsetWidth;
    show(copy.pill, outside);
    if (outside) {
      if (copy.pill.textContent !== words) copy.pill.textContent = words;
      const [wide, tall] = [copy.pill.offsetWidth, copy.pill.offsetHeight];
      const left = clamp(x + (w - wide) / 2, 8, Math.max(8, window.innerWidth - wide - 8));
      const top = Math.max(y - tall - 8, seen ? seen.top + 6 : 0);
      copy.pill.style.transform = `translate(${left - x}px, ${top - y}px)`;
    }
  };

  // Near the top or the bottom the page goes on under what is held.
  const scroll = (now) => {
    if (held.kind === 'bar' && root.querySelector('[data-column]')) return false;
    const seen = view();
    if (!seen || held.x < seen.left || held.x >= seen.right || (held.kind === 'todo' && !held.place)) return false;
    const [up, low] = [seen.top + NEAR - held.y, held.y - (seen.bottom - NEAR)];
    const deep = Math.max(up, low);
    if (deep <= 0) {
      held.near = 0;
      return false;
    }
    held.near ||= now;
    // Not at once: what is near an edge can be picked up and put down there.
    if (now - held.near < 180) return false;
    const by = (3 + 13 * clamp(deep / NEAR, 0, 1) ** 2) * (up > low ? -1 : 1);
    const before = seen.scroller.scrollTop;
    seen.scroller.scrollTop = before + by * Math.min((now - held.seen) / 16.7, 3);
    return seen.scroller.scrollTop !== before;
  };
  const frame = (now) => {
    if (!held || !held.lifted) return;
    const scrolled = scroll(now);
    held.seen = now;
    if (scrolled || held.moved) {
      held.moved = false;
      draw(!scrolled);
    }
    requestAnimationFrame(frame);
  };

  // ── Picking up and letting go ──────────────────────────────────────
  const lift = () => {
    if (!held || held.lifted || !held.free) return;
    clearTimeout(held.timer);
    settle();
    held.lifted = true;
    held.seen = performance.now();
    try {
      root.setPointerCapture(held.id);
    } catch {
      // Let go in the same moment: the release that follows ends it.
    }
    if (held.kind === 'new') {
      held.start = clamp(down(held.minute, 30), 0, DAY - HOUR);
      held.end = held.start + HOUR;
    }
    held.copy = makeCopy();
    if (held.key) fade(held.key, FADED);
    root.style.cursor = held.kind === 'start' || held.kind === 'end' ? 'ns-resize' : 'grabbing';
    draw(false);
    requestAnimationFrame(frame);
  };

  // The copy goes, and what it was a copy of is seen again.
  const clear = ({ copy, key, cell }) => {
    copy?.layer.remove();
    cell?.removeAttribute('data-over');
    if (key) fade(key, '');
  };
  const settle = () => {
    if (!settling) return;
    const { was, watch, timer } = settling;
    settling = null;
    watch.disconnect();
    clearTimeout(timer);
    clear(was);
  };
  // Held where it was let go until the page has drawn it there, so nothing
  // jumps back in between.
  const wait = (was) => {
    was.cell?.removeAttribute('data-over');
    const watch = new MutationObserver(settle);
    settling = { was, watch, timer: setTimeout(settle, SETTLE) };
    watch.observe(root, { childList: true, subtree: true, attributes: true, characterData: true });
  };
  const drop = () => {
    const was = held;
    held = null;
    if (!was) return null;
    clearTimeout(was.timer);
    if (was.lifted) {
      root.style.cursor = '';
      quiet = performance.now() + 350;
      try {
        root.releasePointerCapture(was.id);
      } catch {
        // Already gone with the pointer.
      }
    }
    return was;
  };
  const cancel = () => {
    const was = drop();
    if (was && was.lifted) clear(was);
  };

  // What to tell Rust, or nothing when it is back where it was.
  const told = (was) => {
    if (was.kind === 'bar') {
      const day = was.cell?.dataset.day;
      return day && was.from && day !== was.from ? { what: 'day', id: was.key, from: was.from, day } : null;
    }
    const to = was.place;
    if (!to) return null;
    const { day } = to.column.dataset;
    const { start, end } = to;
    if (was.kind === 'new') return { what: 'new', day, start, end };
    if (was.kind === 'todo') return { what: 'todo', id: was.key, day, start, end };
    if (to.column === was.column && start === was.start && end === was.end) return null;
    return { what: was.kind, id: was.key, day, start, end };
  };

  // The page that was turned to comes in from the side it was on.
  const turn = (by, week) => {
    quiet = performance.now() + 350;
    send({ what: 'page', by, week });
    const page = root.querySelector('[data-page]');
    if (!page || calm || !page.animate) return;
    const watch = new MutationObserver(() => {
      watch.disconnect();
      page.animate(
        [{ transform: `translateX(${by * 28}px)`, opacity: 0.35 }, { transform: 'none', opacity: 1 }],
        { duration: 180, easing: 'ease-out' },
      );
    });
    watch.observe(root, { childList: true, subtree: true, attributes: true, characterData: true });
    setTimeout(() => watch.disconnect(), SETTLE);
  };

  on(root, 'pointerdown', (event) => {
    if (!event.isPrimary) {
      // A second finger: this is a pinch.
      if (held && !held.lifted) drop();
      return;
    }
    if (event.button !== 0 || !(event.target instanceof Element)) return;
    cancel();
    pressed = null;
    const { target, clientX: x, clientY: y } = event;
    const { kind, node } = grabbed(target, x, y);
    const column = kind === 'todo' ? root.querySelector('[data-column]') : (node?.closest('[data-column]') ?? null);
    const now = {
      kind,
      node,
      column,
      id: event.pointerId,
      touch: event.pointerType !== 'mouse',
      free: kind !== 'none' && !node.hasAttribute('data-readonly'),
      swipe: target.closest('[data-swipe]')?.dataset.swipe,
      key: node?.dataset.key ?? node?.dataset.todo,
      x0: x,
      y0: y,
      x,
      y,
      minute: column ? minuteAt(column, y) : 0,
      start: Number(node?.dataset.start ?? 0),
      end: Number(node?.dataset.end ?? 0),
      length: Number(node?.dataset.length ?? 0) || 30,
      from: kind === 'bar' ? nearest(all('[data-cell]'), x, y)?.dataset.day : undefined,
      lifted: false,
      near: 0,
    };
    held = now;
    if (now.touch && now.free) {
      now.timer = setTimeout(() => {
        if (held === now) lift();
      }, HOLD);
    }
  });
  on(window, 'pointermove', (event) => {
    if (!held || event.pointerId !== held.id) return;
    held.x = event.clientX;
    held.y = event.clientY;
    if (held.lifted) {
      held.moved = true;
      return;
    }
    const [across, along] = [Math.abs(held.x - held.x0), Math.abs(held.y - held.y0)];
    if (!held.touch) {
      if (Math.max(across, along) > TRAVEL) lift();
    } else if (held.kind === 'todo' && along > SLOP && along > across) {
      // The tray scrolls sideways only, so a pull down can mean nothing else.
      lift();
    } else if (Math.max(across, along) > SLOP) {
      clearTimeout(held.timer);
    }
  });
  on(window, 'pointerup', (event) => {
    if (!held || event.pointerId !== held.id) return;
    held.x = event.clientX;
    held.y = event.clientY;
    if (held.lifted) {
      draw(false);
      const was = drop();
      const message = told(was);
      if (message) {
        wait(was);
        send(message);
      } else {
        clear(was);
      }
      return;
    }
    const was = drop();
    const [across, along] = [was.x - was.x0, Math.abs(was.y - was.y0)];
    if (!was.touch) {
      pressed = was;
    } else if (was.swipe && Math.abs(across) >= SWIPE && along <= DRIFT && !(across > 0 && was.x0 <= DRAWER)) {
      turn(across < 0 ? 1 : -1, was.swipe === 'week');
    }
  });
  on(window, 'pointercancel', (event) => {
    if (held && event.pointerId === held.id) cancel();
  });
  // Only the calendar's own hold on the pointer: a finger is held first by the
  // block it landed on, and that one ends in the moment the calendar takes over.
  on(root, 'lostpointercapture', (event) => {
    if (event.target === root && held && held.lifted && event.pointerId === held.id) cancel();
  });
  on(window, 'blur', cancel);
  // A wheel turned under what is held moves the hours it is over.
  on(root, 'scroll', () => { if (held && held.lifted) held.moved = true; }, { capture: true, passive: true });
  // While something is held the page must not scroll under it. Listened to
  // from the start: a listener added once a touch is under way is not asked.
  on(
    root,
    'touchmove',
    (event) => {
      if (held && held.lifted && event.cancelable) event.preventDefault();
    },
    { passive: false },
  );
  on(root, 'contextmenu', (event) => {
    if (held && held.touch) event.preventDefault();
  });
  on(root, 'dragstart', (event) => event.preventDefault());
  // The click a release makes is not a click on what lies there.
  on(
    window,
    'click',
    (event) => {
      if (performance.now() < quiet) {
        event.stopPropagation();
        event.preventDefault();
      }
    },
    { capture: true },
  );
  // A mouse's click on empty time.
  on(root, 'click', () => {
    const was = pressed;
    pressed = null;
    if (was && was.kind === 'new') {
      const start = clamp(down(was.minute, 30), 0, DAY - HOUR);
      send({ what: 'new', day: was.column.dataset.day, start, end: start + HOUR });
    }
  });

  // ── Keys ───────────────────────────────────────────────────────────
  const KEYS = ['t', '1', '2', '3', '4', 'n', 'ArrowLeft', 'ArrowRight'];
  let begun = 0; // when "g" was pressed: the key after it is the shell's
  on(
    window,
    'keydown',
    (event) => {
      if (event.key === 'Escape' && held && held.lifted) {
        event.preventDefault();
        event.stopPropagation();
        cancel();
        return;
      }
      if (event.defaultPrevented || event.isComposing || !event.key) return;
      if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      if (event.target instanceof Element && event.target.closest('input, textarea, select, [contenteditable]')) return;
      const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
      const second = performance.now() - begun < 2000;
      begun = key === 'g' ? performance.now() : 0;
      if (second || !KEYS.includes(key) || held?.lifted) return;
      const dialog = [...document.querySelectorAll('[role="dialog"], [aria-modal="true"]')];
      if (dialog.some((at) => at.getClientRects().length > 0)) return;
      event.preventDefault();
      send({ what: 'key', key });
    },
    { capture: true },
  );

  // Until the calendar is left.
  while ((await dioxus.recv()) !== 'stop') {
    // Nothing else is ever sent.
  }
  cancel();
  settle();
  leave.abort();
}
