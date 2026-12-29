// A ⌘ click on an answer band reads it aloud (`vcx-app/src/speech.rs`), any click on it then stops it.

import { post } from './page.js';

const BARE_ADDRESS = /\bhttps?:\/\/\S+/g;
let clicks = 0;
let said = null;

function words(band) {
  const copy = band.cloneNode(true);
  copy.querySelector('.task-label')?.remove();
  return copy.textContent.replace(BARE_ADDRESS, '').replace(/\s+/g, ' ').trim();
}

function mark(next) {
  said?.band.classList.remove('saying');
  said = next;
  said?.band.classList.add('saying');
}

// ⌘ held, for the bands' cursor and wash. The pointer tells it too: a ⌘ pressed or let go in another app sends no key here.
const commandHeld = held => document.documentElement.classList.toggle('command-held', held);
for (const type of ['keydown', 'keyup', 'pointermove']) document.addEventListener(type, event => commandHeld(event.metaKey), true);
window.addEventListener('blur', () => commandHeld(false));

export function sayBand(band, commanded) {
  if (said?.band === band) {
    post({ type: 'speak', id: said.id });
    mark(null);
    return;
  }
  if (!commanded) return;
  const text = words(band);
  if (!text) return;
  mark({ band, id: ++clicks });
  post({ type: 'speak', id: clicks, text });
}

export function speechOver(message) {
  if (said?.id === message.id) mark(null);
}
