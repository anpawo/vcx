// The page's time, moved by hand: a hidden window draws no frames, and a frame takes longer to picture than it lasts.
// `demo.step(ms)` runs the timers, the frames and the animations of the next `ms`.
(() => {
  if (window !== top) return;
  const START = Date.now();
  const timers = new Map();
  const motions = new WeakMap();
  let now = 0, last = 0, frames = [];
  const later = (run, wait, every) => {
    timers.set(++last, { run, at: now + Math.max(0, wait || 0), every });
    return last;
  };
  window.setTimeout = (run, wait) => later(run, wait, null);
  window.setInterval = (run, wait) => later(run, wait, Math.max(1, wait || 0));
  window.clearTimeout = window.clearInterval = id => timers.delete(id);
  window.requestAnimationFrame = run => { frames.push({ run, id: ++last }); return last; };
  window.cancelAnimationFrame = id => { frames = frames.filter(frame => frame.id !== id); };
  performance.now = () => now;
  Date.now = () => START + now;
  Object.defineProperty(document, 'hidden', { value: false });
  Object.defineProperty(document, 'visibilityState', { value: 'visible' });

  // An animation first seen now is held, then placed where its own start puts it.
  function animate() {
    for (const motion of document.getAnimations()) {
      if (!motions.has(motion)) {
        if (motion.playState !== 'running') continue;
        motions.set(motion, now);
        motion.pause();
      }
      const at = now - motions.get(motion);
      if (at < motion.effect.getComputedTiming().endTime) {
        motion.currentTime = at;
        continue;
      }
      const ended = motion.onfinish;
      motion.onfinish = null;
      motion.finish();
      ended?.call(motion);
    }
  }

  function step(ms) {
    animate();
    now += ms;
    for (const [id, timer] of [...timers].sort(([, a], [, b]) => a.at - b.at)) {
      if (timer.at > now || !timers.has(id)) continue;
      if (timer.every) timer.at = now + timer.every;
      else timers.delete(id);
      timer.run();
    }
    const due = frames;
    frames = [];
    for (const frame of due) frame.run(now);
    animate();
    caret();
    return now;
  }

  // The composer's caret and the key pressed: a window that is not in front shows neither.
  const BLINK_MS = 500;
  const pen = document.createElement('canvas').getContext('2d');
  const bar = document.createElement('div');
  const badge = document.createElement('div');
  let typedAt = 0;
  Object.assign(bar.style, { position: 'fixed', width: '1.5px', background: 'currentColor', zIndex: 30, pointerEvents: 'none' });
  Object.assign(badge.style, { position: 'fixed', right: '28px', bottom: '28px', minWidth: '64px', padding: '12px 16px', boxSizing: 'border-box', borderRadius: '12px',
    background: 'rgb(30 30 30 / .88)', color: 'white', font: '600 24px -apple-system', textAlign: 'center', zIndex: 60 });
  badge.hidden = true;
  function caret() {
    const input = document.querySelector('form textarea');
    if (!input) return;
    if (!bar.isConnected) document.body.append(bar, badge);
    const box = input.getBoundingClientRect(), style = getComputedStyle(input);
    pen.font = style.font;
    const line = parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.4;
    const flying = document.querySelector('.flying');
    bar.style.visibility = !flying && Math.floor((now - typedAt) / BLINK_MS) % 2 === 0 ? 'visible' : 'hidden';
    bar.style.left = `${box.left + parseFloat(style.paddingLeft) + pen.measureText(input.value).width}px`;
    bar.style.top = `${box.top + parseFloat(style.paddingTop)}px`;
    bar.style.height = `${line}px`;
  }

  function type(text) {
    const input = document.querySelector('form textarea');
    input.focus();
    input.value = text;
    input.setSelectionRange(text.length, text.length);
    input.dispatchEvent(new Event('input', { bubbles: true }));
    typedAt = now;
  }

  function press(key) {
    (document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    typedAt = now;
  }

  function show(key) {
    badge.hidden = !key;
    badge.textContent = key;
  }

  window.demo = { step, type, press, show };
})();
