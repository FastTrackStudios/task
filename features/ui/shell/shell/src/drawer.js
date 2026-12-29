// A phone's drawer: a swipe right that begins at the left edge asks for it
// (`true`), a swipe left while it is up puts it away (`false`). Only the edge,
// because the screens have sideways swipes of their own (the calendar's days,
// a card in the inbox). Measured here, so a finger that moves costs the app
// one message and not one for every pixel.
const EDGE = 28;
const FAR = 70;
const old = window.__taskDrawer || [];
for (const [name, act] of old) window.removeEventListener(name, act);
let from = null;
const start = (event) => {
  const touch = event.touches[0];
  const up = !!document.querySelector('[data-drawer]');
  const dialog = !up && [...document.querySelectorAll('[role="dialog"], [aria-modal="true"]')].some((at) => at.getClientRects().length > 0);
  const ours = event.touches.length === 1 && window.innerWidth < 768 && !dialog && (up || touch.clientX <= EDGE);
  from = ours ? { x: touch.clientX, y: touch.clientY, up } : null;
};
const move = (event) => {
  if (!from) return;
  const touch = event.touches[0];
  const along = (touch.clientX - from.x) * (from.up ? -1 : 1);
  const across = Math.abs(touch.clientY - from.y);
  if (across > 24 && across > along) {
    from = null;
  } else if (along >= FAR) {
    const open = !from.up;
    from = null;
    dioxus.send(open);
  }
};
const listeners = [['touchstart', start], ['touchmove', move]];
for (const [name, act] of listeners) window.addEventListener(name, act, { passive: true });
window.__taskDrawer = listeners;
await new Promise(() => {});
