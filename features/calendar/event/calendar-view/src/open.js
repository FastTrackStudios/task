// Puts a minute of the day where it can be read: `share` of the way down what
// the scroller shows. Sent [minute, share] once, by time_grid.rs.
const [minute, share] = await dioxus.recv();
for (let tries = 0; tries < 40; tries += 1) {
  const scroller = document.querySelector('#calendar-surface [data-scroller]');
  const column = scroller && scroller.querySelector('[data-column]');
  if (column && column.offsetHeight > 0) {
    const head = scroller.querySelector('[data-head]');
    const top = head ? head.offsetHeight : 0;
    const below = parseFloat(getComputedStyle(scroller).scrollPaddingBottom) || 0;
    const seen = scroller.clientHeight - top - below;
    scroller.scrollTop = Math.max(0, (column.offsetHeight * minute) / 1440 - seen * share);
    break;
  }
  await new Promise((done) => setTimeout(done, 50));
}
