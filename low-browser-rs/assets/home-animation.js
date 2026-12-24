/* Render ONLY native-normalized PNG frames. Inactive/reduced-motion/Potato
   homes never run an animation timer, even if the engine leaves JS alive. */
(() => {
  'use strict';
  const image = document.getElementById('home-animated-frame');
  const data = document.getElementById('home-animation-data');
  if (!image || !data) return;
  let frames;
  try { frames = JSON.parse(data.textContent); } catch (_) { return; }
  if (!Array.isArray(frames) || frames.length < 2 || frames.length > 24 ||
      frames.some(f => !Array.isArray(f) || typeof f[0] !== 'string' ||
      !f[0].length || !/^[A-Za-z0-9+/]+={0,2}$/.test(f[0]) ||
      !Number.isInteger(f[1]) || f[1] < 100 || f[1] > 10000)) return;
  let allowed = false, timer = null, index = 0;
  let reduced;
  try { reduced = matchMedia('(prefers-reduced-motion: reduce)'); } catch (_) { return; }
  function active() {
    return allowed && !document.hidden && document.hasFocus() && !reduced.matches;
  }
  function show(i) { image.src = 'data:image/png;base64,' + frames[i][0]; }
  function stop() {
    if (timer !== null) clearTimeout(timer);
    timer = null;
    if (index !== 0) {index = 0;show(0);}
  }
  function schedule() {
    if (!active()) {stop();return;}
    if (timer !== null) return;
    timer = setTimeout(() => {
      timer = null;
      if (!active()) {stop();return;}
      index = (index + 1) % frames.length;
      show(index);
      schedule();
    }, frames[index][1]);
  }
  // The trusted native owner is the only activation path; first frame is
  // otherwise static. Repeated state notifications do not restart a timer.
  window.lowHomeMotion = permit => {
    allowed = permit === true;
    if (active()) schedule(); else stop();
  };
  document.addEventListener('visibilitychange', () => {if (active()) schedule();else stop();});
  window.addEventListener('focus', schedule);
  window.addEventListener('blur', stop);
  window.addEventListener('pagehide', () => {allowed=false;stop();});
  if (typeof reduced.addEventListener === 'function') reduced.addEventListener('change', () => {if (active()) schedule();else stop();});
  else if (typeof reduced.addListener === 'function') reduced.addListener(() => {if (active()) schedule();else stop();});
})();
