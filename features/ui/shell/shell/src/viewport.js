// Keeps the part of the page a person can see on the root element, for
// whatever must stay in it while the on-screen keyboard is up. iOS leaves a
// `fixed` box where it was and lays the keyboard over it, and scrolls the page
// under a focused field; so a sheet pins itself to these instead:
//   --vv-top, --vv-h  the top and the height of what is visible
//   --kb              the keyboard's height (0px when it is down)
//   .kb-open          while it is up
// Runs once for the page, however often the frame is mounted.
(() => {
  const view = window.visualViewport;
  if (window.__taskViewport || !view) return;
  window.__taskViewport = true;
  const root = document.documentElement;
  const set = () => {
    const keyboard = Math.max(0, window.innerHeight - view.height - view.offsetTop);
    root.style.setProperty('--vv-top', view.offsetTop + 'px');
    root.style.setProperty('--vv-h', view.height + 'px');
    root.style.setProperty('--kb', keyboard + 'px');
    root.classList.toggle('kb-open', keyboard > 80);
  };
  view.addEventListener('resize', set);
  view.addEventListener('scroll', set);
  set();
})();
