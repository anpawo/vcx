// One session's card in the Sessions block: its name and how long ago it last changed hands.

import { make } from '../dom.js';
import { barPercent } from './parts.js';

export const TASK_STATES = { working: 'working', ready: 'ready', waiting: 'waiting for you', failed: 'needs attention', pending: 'background agents running', fresh: 'new',
  detached: 'window closed, still running', linked: 'linked sessions working', parked: 'waiting for a reply or a job' };
// Fleet's session tints, pending and failed swapped (a waiting window is orange here), working a red apart from that orange (18/12); fresh has no hue there, grey on this white panel, and detached a darker grey.
// Linked: the window is free while its linked sessions work, in the rule sentence template's violet (17/12: "it should be purple").
const TASK_COLORS = { working: 'rgb(214 40 28)', ready: 'rgb(61 209 89)', waiting: 'rgb(69 158 255)', failed: 'rgb(179 122 255)', pending: 'rgb(255 158 38)',
  fresh: 'rgb(150 150 150)', detached: 'rgb(95 95 95)', linked: 'var(--linked)', parked: 'rgb(255 158 38)' };
const MINUTE_S = 60, HOUR_S = 3600, DAY_S = 86400;
const AGE_TICK_MS = 30_000;

const age = since => {
  const seconds = Date.now() / 1000 - since;
  if (seconds < MINUTE_S) return 'now';
  if (seconds < HOUR_S) return `${Math.floor(seconds / MINUTE_S)} min`;
  return seconds < DAY_S ? `${Math.floor(seconds / HOUR_S)} h` : `${Math.floor(seconds / DAY_S)} d`;
};

export function paintAge(card) {
  const { since } = card.dataset;
  let node = card.querySelector('.age');
  if (!since) return node?.remove();
  if (!node) card.append(node = make('span', 'age'));
  const text = age(Number(since));
  if (node.textContent !== text) node.textContent = text;
}

export function taskCard(entry) {
  const card = make('button', 'card');
  card.type = 'button';
  card.dataset.card = entry.id;
  card.dataset.id = entry.id;
  card.append(make('span', 'name'));
  paintCard(card, entry);
  return card;
}

// A session whose reply ended on "Waiting" has nothing for him to do: it is not shown as free.
const cardState = entry => entry.state === 'ready' && entry.latest?.ending === 'waiting' ? 'parked' : entry.state;

export function paintCard(card, entry) {
  const state = cardState(entry);
  const name = card.querySelector('.name');
  card.dataset.state = state;
  card.style.setProperty('--full', TASK_COLORS[state]);
  card.toggleAttribute('aria-current', Boolean(entry.current));
  card.toggleAttribute('data-loading', entry.progress != null);
  card.style.setProperty('--value', barPercent(entry.progress));
  card.setAttribute('aria-label', `${entry.task}, ${TASK_STATES[state]}`);
  if (name.textContent !== entry.task) name.textContent = entry.task;
  card.dataset.since = entry.latest?.since ?? '';
  paintAge(card);
}

export const paintAges = () => document.querySelectorAll('#tasks .card, #background .head').forEach(paintAge);

setInterval(() => document.hidden || paintAges(), AGE_TICK_MS);
