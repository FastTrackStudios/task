// Tells Rust which key was pressed anywhere in the window. What a key means is
// keys.rs's; here is only what must be decided before the browser acts. The
// lines above this one are written from its table: `own` are the keys it
// answers (kept from the browser), `anywhere` those it answers with a field or
// a dialog up too, `pairs` its two keys one after the other, and `wait` how
// many milliseconds the first of them is good for. A key a screen took for
// itself (`preventDefault`) is left to it, and typing in a field is not sent.
if (window.__taskKeys) window.__taskKeys.abort();
const mounted = new AbortController();
window.__taskKeys = mounted;
const isField = (at) => !!at && (at.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(at.tagName));
const dialogIsUp = () =>
  [...document.querySelectorAll('[role="dialog"], [aria-modal="true"]')].some((at) => at.getClientRects().length > 0);
const send = (event, command, field, dialog) =>
  dioxus.send([event.key, command, event.shiftKey, event.altKey, field, dialog, window.innerWidth >= 1024]);
let first = null;
// The second of two keys is taken before a screen's own listener reads it: `t`
// is "due today" on a to-do, and `g t` there still means Today.
const second = (event) => {
  if (event.repeat || !first) return;
  const { key, at } = first;
  first = null;
  const plain = !event.ctrlKey && !event.metaKey && !event.altKey;
  if (!plain || Date.now() - at > wait || !pairs.includes(key + ' ' + event.key)) return;
  if (isField(document.activeElement) || dialogIsUp()) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  send(event, false, false, false);
};
const listen = (event) => {
  if (event.defaultPrevented || event.isComposing || event.repeat || !event.key) return;
  const command = event.ctrlKey || event.metaKey;
  const name = (command ? 'mod+' : '') + (command && event.shiftKey ? 'shift+' : '') + event.key.toLowerCase();
  if (command ? !own.includes(name) : event.key.length !== 1) return;
  const field = isField(document.activeElement);
  const dialog = dialogIsUp();
  if ((field || dialog) && !anywhere.includes(name)) return;
  if (!event.altKey && own.includes(name)) event.preventDefault();
  if (!command && !event.altKey && pairs.some((pair) => pair.startsWith(event.key + ' '))) first = { key: event.key, at: Date.now() };
  send(event, command, field, dialog);
};
window.addEventListener('keydown', second, { capture: true, signal: mounted.signal });
window.addEventListener('keydown', listen, { signal: mounted.signal });
await new Promise((gone) => mounted.signal.addEventListener('abort', gone));
