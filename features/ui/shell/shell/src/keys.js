// Tells Rust which key was pressed anywhere in the window. What a key means is
// keys.rs's; here is only what must be decided before the browser acts:
// `own` are the keys the table answers (kept from the browser), `anywhere`
// those it answers with a field or a dialog up too. Both lines are written
// above this one from the table. A key a screen took for itself
// (`preventDefault`) is left to it, and typing in a field is not sent at all.
const old = window.__taskKeys;
if (old) window.removeEventListener('keydown', old);
const isField = (at) => !!at && (at.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(at.tagName));
const dialogIsUp = () =>
  [...document.querySelectorAll('[role="dialog"], [aria-modal="true"]')].some((at) => at.getClientRects().length > 0);
const listen = (event) => {
  if (event.defaultPrevented || event.isComposing || event.repeat || !event.key) return;
  const command = event.ctrlKey || event.metaKey;
  const name = (command ? 'mod+' : '') + (command && event.shiftKey ? 'shift+' : '') + event.key.toLowerCase();
  if (command ? !own.includes(name) : event.key.length !== 1) return;
  const field = isField(document.activeElement);
  const dialog = dialogIsUp();
  if ((field || dialog) && !anywhere.includes(name)) return;
  if (!event.altKey && own.includes(name)) event.preventDefault();
  dioxus.send([event.key, command, event.shiftKey, event.altKey, field, dialog, window.innerWidth >= 1024]);
};
window.__taskKeys = listen;
window.addEventListener('keydown', listen);
await new Promise(() => {});
