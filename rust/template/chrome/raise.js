// What a page does as its window comes up: a covered window draws no frames, so what changed behind the others is
// landed first, and the core brings the window up once it is drawn (`raising.rs`).

import { post } from './parts.js';
import { paintAges } from './session-card.js';

// The motions started while covered would all play at once under his eyes.
function land() {
  paintAges();
  for (const motion of document.getAnimations()) {
    try { motion.finish(); } catch { /* an endless one plays on */ }
  }
}

export function landsOnReturn() {
  document.addEventListener('visibilitychange', () => document.hidden || land());
}

// The second frame starts once the first has been handed to the screen.
export function drawForRaise() {
  land();
  requestAnimationFrame(() => requestAnimationFrame(() => post({ type: 'drawn' })));
}
