// Live dictation: the text is written at the caret while he speaks. The sentence being said is corrected at each pass of
// the model (`dictation.rs`), what is finished is his text like any other. "Envoie" said as a sentence of its own sends
// what is before it and goes on listening.

import { $, make } from '../dom.js';
import { icon, input, post } from './layout.js';
import { arrive, forget } from './arriving.js';
import { blocked, dimSend } from './drawing.js';
import { submit } from './sending.js';
import { spokenSend } from './spoken-send.js';
import { applying, placed, revise } from './text.js';
import { chips, shared } from './state.js';

const START_LABEL = 'Dictate';
const STOP_LABEL = 'Stop dictating';
const RING = { spread: 8, waveMs: 1500, gapMs: 500, opacity: 0.55, ease: 'cubic-bezier(.16, 1, .3, 1)' };

const button = make('button', 'b');
button.type = 'button';
button.id = 'dictate';
button.append(icon('M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3z', 'M19 10v2a7 7 0 0 1-14 0v-2', 'M12 19v3'));
$('stop').before(button);

// What waits for the last words before it runs: a send pressed while he was still dictating.
let after = null;
// The composer's text as the last pass left it: anything else in it since is his edit.
let known = '';
// Messages held while he types, so nothing is written into the middle of his word: until TYPING_MS after his last key,
// or the end of an input method's character.
const TYPING_MS = 700;
const COMPOSING_MS = 5000;
let held = [];
let typing = 0;
let ring = null;

function label(text) {
  button.setAttribute('aria-label', text);
}

// The ring of his `aura` template, endless while the microphone listens; at rest while the window is not in front.
function swell() {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const out = `0 0 0 ${RING.spread}px #0000`, cycle = RING.waveMs + RING.gapMs;
  ring = button.animate([
    { boxShadow: `0 0 0 0 rgb(205 66 70 / ${RING.opacity})`, easing: RING.ease }, { boxShadow: out, offset: RING.waveMs / cycle }, { boxShadow: out },
  ], { duration: cycle, iterations: Infinity, pseudoElement: '::after' });
  if (!document.hasFocus()) ring.pause();
}
addEventListener('blur', () => ring?.pause());
addEventListener('focus', () => ring?.play());

function start() {
  const at = input.selectionEnd;
  shared.dictated = { start: at, end: at };
  known = input.value;
  forget();
  dimSend();
  button.classList.add('on');
  label(STOP_LABEL);
  swell();
  post({ type: 'dictateStart' });
}

function stop() {
  button.classList.add('ending');
  post({ type: 'dictateStop' });
}

function toggle() {
  if (!shared.dictated) start();
  else if (!button.classList.contains('ending')) stop();
}

function finish(failed) {
  if (!shared.dictated) return;
  const next = after;
  shared.dictated = after = null;
  held = [];
  clearTimeout(typing);
  typing = 0;
  ring?.cancel();
  ring = null;
  button.classList.remove('on', 'ending');
  label(START_LABEL);
  revise(input.value.length, input.value.length, '');
  if (!failed) next?.();
}

// Runs `then` at once, or after the last words are written when he is dictating.
export function whenWritten(then) {
  if (!shared.dictated) return then();
  after = then;
  if (!button.classList.contains('ending')) stop();
}

// Where his own edit since the last pass left the text being corrected. An edit inside it makes it his: what follows is
// written after it, and the model forgets the words it covers.
function followEdit() {
  const text = input.value, range = shared.dictated;
  if (text === known) return;
  const shorter = Math.min(text.length, known.length), grown = text.length - known.length;
  let from = 0, kept = 0;
  while (from < shorter && text[from] === known[from]) from += 1;
  while (kept < shorter - from && text[text.length - 1 - kept] === known[known.length - 1 - kept]) kept += 1;
  const to = known.length - kept;
  known = text;
  if (from >= range.end && (from > range.start || to > from)) return;
  if (to <= range.start) {
    range.start += grown;
    range.end += grown;
    return;
  }
  range.start = range.end = Math.max(from, range.end + grown);
  post({ type: 'dictateCut' });
}

function write({ settled, live }) {
  followEdit();
  const range = shared.dictated, before = input.value.slice(0, range.start);
  const gap = before && !/\s$/.test(before) ? ' ' : '';
  const finished = settled.trimStart(), text = (settled + live).trimStart();
  const shown = text && gap + text;
  revise(range.start, range.end, shown, () => {
    known = input.value;
    range.end = range.start + shown.length;
    const done = finished ? gap.length + finished.length : 0;
    arrive(known, range.start, shown, done);
    range.start += done;
  });
  if (finished) sendSpoken(range.start - finished.length);
}

// Each prompt he ended with "envoie" in what settled from `from` on leaves; what follows it stays in the composer.
function sendSpoken(from) {
  const range = shared.dictated, order = spokenSend(input.value.slice(0, range.start), from);
  if (!order) return;
  const rest = input.value.slice(order.end), skipped = order.end + rest.length - rest.trimStart().length;
  const prompt = input.value.slice(0, order.start);
  if (blocked() || !prompt.trim()) {
    revise(order.start, order.end, '');
    range.start -= order.end - order.start;
    range.end -= order.end - order.start;
    known = input.value;
    return sendSpoken(order.start);
  }
  const kept = input.value.slice(skipped), keptChips = placed().filter(place => place.at >= skipped);
  const settled = Math.max(0, range.start - skipped), dictated = Math.max(0, range.end - skipped);
  revise(order.start, input.value.length, '');
  submit();
  for (const { token, chip } of keptChips) chips.set(token, chip);
  revise(0, input.value.length, kept);
  Object.assign(range, { start: settled, end: dictated });
  known = input.value;
  forget();
  sendSpoken(0);
}

export function dictationArrived(message) {
  if (!shared.dictated) return;
  if (typing) return void held.push(message);
  if (message.error !== undefined) finish(true);
  else if (message.state === 'done') finish(false);
  else if (message.state === 'loading') label(`Getting the speech model ready, ${Math.round(message.progress * 100)}%`);
  else if (message.state === 'listening') label(STOP_LABEL);
  else write(message);
}

function release() {
  typing = 0;
  for (const message of held.splice(0)) dictationArrived(message);
}

// Before the composer draws the marks: the line under the words being corrected follows his edit.
input.addEventListener('input', event => {
  if (!shared.dictated || applying) return;
  followEdit();
  clearTimeout(typing);
  typing = setTimeout(release, event.isComposing ? COMPOSING_MS : TYPING_MS);
});
button.addEventListener('mousedown', event => event.preventDefault());
button.addEventListener('click', toggle);
addEventListener('keydown', event => {
  const ends = shared.dictated && window.vcxKeys.is(event, 'stop');
  if (event.isComposing || (!ends && !window.vcxKeys.is(event, 'dictate'))) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  if (!event.repeat) toggle();
}, true);
addEventListener('pagehide', () => shared.dictated && stop());
dimSend();
label(START_LABEL);
