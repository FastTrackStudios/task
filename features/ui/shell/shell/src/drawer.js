// A phone's drawer: a swipe right that begins at the left edge asks for it
// (`true`), a swipe left while it is up puts it away (`false`). Only the edge,
// because the screens have sideways swipes of their own (the calendar's days,
// a card in the inbox). Measured here, so a finger that moves costs the app
// one message and not one for every pixel. A frame mounted again (another
// sign-in) takes over from the one before it.
if (window.__taskDrawer) window.__taskDrawer.abort();
const mounted = new AbortController();
window.__taskDrawer = mounted;
const EDGE = 28;
const FAR = 70;
let from = null;
const start = (event) => {
  const touch = event.touches[0];
  const up = !!document.querySelector('[data-drawer]');
  const over = '[role="dialog"], [aria-modal="true"], [data-menu-sheet]';
  const dialog = !up && [...document.querySelectorAll(over)].some((at) => at.getClientRects().length > 0);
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
window.addEventListener('touchstart', start, { passive: true, signal: mounted.signal });
window.addEventListener('touchmove', move, { passive: true, signal: mounted.signal });
await new Promise((gone) => mounted.signal.addEventListener('abort', gone));
