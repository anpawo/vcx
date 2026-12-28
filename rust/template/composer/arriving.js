// The words just dictated: each new or corrected one is swept in from left to right, one after the other. The text area
// cannot animate its letters, so while a word arrives the layer under it draws the text in its place (`drawing.js`).

import { make } from '../dom.js';

export const SWEEP_MS = 420;
// The mask of `.arriving` slides off the word. Run from here: WebKit left the same CSS animation still on a mask it draws
// with a delay.
const SWEEP = [{ webkitMaskPosition: '100% 0', opacity: 0 }, { webkitMaskPosition: '0 0', opacity: 1 }];
const FADE = [{ opacity: 0 }, { opacity: 1 }];
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const STAGGER_MS = 70;
// A pass's words have all set off before the next pass, half a second later.
const SPREAD_MS = 350;

// Each word of the last passes, placed from `origin`; `born` is when its sweep starts.
let words = [];
let origin = 0;
let written = '';

// A word is the same one with another ending mark or capital.
const key = word => word.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '') || word;

// The pairs of the longest run of words both lists share, in order: `kept[i]` is the old word the new one `i` was.
function keptWords(old, now) {
  const length = Array.from({ length: old.length + 1 }, () => new Array(now.length + 1).fill(0));
  for (let i = old.length - 1; i >= 0; i -= 1) {
    for (let j = now.length - 1; j >= 0; j -= 1) length[i][j] = old[i].key === now[j].key ? length[i + 1][j + 1] + 1 : Math.max(length[i + 1][j], length[i][j + 1]);
  }
  const kept = [];
  for (let i = 0, j = 0; i < old.length && j < now.length;) {
    if (old[i].key === now[j].key) kept[j++] = old[i++];
    else if (length[i + 1][j] >= length[i][j + 1]) i += 1;
    else j += 1;
  }
  return kept;
}

// A word holds the blank after it, so the line under both comes with it. A pass wrote `shown` at `start` of `text`; its first `settled` characters are not corrected any more.
export function arrive(text, start, shown, settled) {
  const now = performance.now();
  const next = [...shown.matchAll(/(\S+)\s*/g)].map(match => ({ key: key(match[1]), start: match.index, end: match.index + match[0].length }));
  const kept = keptWords(words.filter(word => word.start >= 0), next);
  const fresh = next.filter((word, at) => !kept[at]);
  const step = Math.min(STAGGER_MS, SPREAD_MS / fresh.length);
  next.forEach((word, at) => { word.born = kept[at] ? kept[at].born : now + fresh.indexOf(word) * step; });
  const leaving = words.filter(word => word.start < 0 && word.born + SWEEP_MS > now);
  words = [...leaving, ...next].map(word => ({ ...word, start: word.start - settled, end: word.end - settled }));
  origin = start + settled;
  written = text;
}

export function forget() {
  words = [];
}

// The words still arriving in `text`, none once anything else changed it: his typing shows the whole text at once.
export function arriving(text) {
  if (text !== written) return [];
  const now = performance.now();
  return words.filter(word => word.born + SWEEP_MS > now).map(word => ({ at: origin + word.start, end: origin + word.end, age: now - word.born }));
}

// `text` from `from` to `to` as nodes, its arriving words each in a span that goes on with its sweep.
export function sweep(text, from, to, arrivals) {
  const nodes = [];
  let at = from;
  for (const word of arrivals.filter(word => word.at >= from && word.end <= to)) {
    const node = make('span', 'arriving', text.slice(word.at, word.end));
    node.animate(reduced.matches ? FADE : SWEEP, { duration: SWEEP_MS, easing: 'ease-out', delay: -word.age, fill: 'both' });
    nodes.push(text.slice(at, word.at), node);
    at = word.end;
  }
  nodes.push(text.slice(at, to));
  return nodes;
}
