// The caret of the words being swept in: the text area's own stands after the whole text at once, so while words arrive
// at it, it is hidden and one drawn here travels with the letters that show.

import { make } from '../dom.js';
import { form, input, marks } from './layout.js';

// The last word has no next one to set off when the caret is past it.
const LAST_WORD_MS = 70;
// A word's first letters are too faint to see for this long.
const UNSEEN_MS = 40;
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const caret = make('span', 'caret');
let arrivals = [];

// The unbroken run of arriving words that ends at the caret; none when it stands anywhere else.
function run() {
  if (reduced.matches || document.activeElement !== input || input.selectionStart !== input.selectionEnd) return [];
  let first = arrivals.findIndex(word => word.end === input.selectionEnd);
  if (first < 0) return [];
  const last = first;
  while (first > 0 && !input.value.slice(arrivals[first - 1].end, arrivals[first].at).trim()) first -= 1;
  return arrivals.slice(first, last + 1);
}

// Where the caret is at which time: past each word as the next one sets off, so no letter shows ahead of it; at the next
// line's start without crossing the box.
function stops(words) {
  const box = marks.getBoundingClientRect(), found = [];
  for (const [index, { node, born }] of words.entries()) {
    const lines = node.getClientRects(), from = lines[0], to = lines[lines.length - 1], before = found.at(-1);
    const add = (at, x, line) => found.push({ at, x: x - box.left, y: line.top - box.top + marks.scrollTop });
    if (!before || Math.abs(before.y - (from.top - box.top + marks.scrollTop)) > 1) add(before ? before.at : born, from.left, from);
    add(Math.max((words[index + 1]?.born ?? born + LAST_WORD_MS) + UNSEEN_MS, found.at(-1).at), to.right, to);
  }
  return found;
}

function follow() {
  const words = run();
  form.classList.toggle('carrying', words.length > 0);
  if (!words.length) return caret.remove();
  const path = stops(words), start = path[0].at, duration = path.at(-1).at - start;
  for (const old of caret.getAnimations()) old.cancel();
  marks.append(caret);
  caret.animate(path.map(({ at, x, y }) => ({ offset: (at - start) / duration, translate: `${x}px ${y}px` })), { duration, delay: start - performance.now(), fill: 'both' });
}

// `words` are on screen, each with its node.
export function carry(words) {
  arrivals = words;
  follow();
}

// He may put the caret elsewhere meanwhile, and a pass sets it back after the text is drawn.
document.addEventListener('selectionchange', () => arrivals.length && follow());
for (const change of ['focus', 'blur']) input.addEventListener(change, () => arrivals.length && follow());
