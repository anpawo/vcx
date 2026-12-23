// One session's card in the Sessions block: its name, how long ago it last changed hands, and what it asks or works on.

import { make } from '../dom.js';
import { barPercent } from './parts.js';

export const TASK_STATES = { working: 'working', ready: 'ready', waiting: 'waiting for you', failed: 'needs attention', pending: 'background agents running', fresh: 'new',
  detached: 'window closed, still running', linked: 'linked sessions working' };
// Fleet's session tints, pending and failed swapped (a waiting window is orange here), working a red apart from that orange (18/12); fresh has no hue there, grey on this white panel.
// Linked: the window is free while its linked sessions work, in the rule sentence template's violet (17/12: "it should be purple").
const TASK_COLORS = { working: 'rgb(214 40 28)', ready: 'rgb(61 209 89)', waiting: 'rgb(69 158 255)', failed: 'rgb(179 122 255)', pending: 'rgb(255 158 38)',
  fresh: 'rgb(150 150 150)', detached: 'rgb(150 150 150)', linked: 'var(--linked)' };
const MINUTE_S = 60, HOUR_S = 3600, DAY_S = 86400;
const AGE_TICK_MS = 30_000;

const age = since => {
  const seconds = Date.now() / 1000 - since;
  if (seconds < MINUTE_S) return 'now';
  if (seconds < HOUR_S) return `${Math.floor(seconds / MINUTE_S)} min`;
  return seconds < DAY_S ? `${Math.floor(seconds / HOUR_S)} h` : `${Math.floor(seconds / DAY_S)} d`;
};

// `asks`: its reply ended on a question for him, so it is his turn as much as an approval is. `done`: its task is
// over, a smaller card. `told`: it has a line under its name.
export function cardLook({ state, latest }) {
  if (state === 'ready' && latest?.ending === 'next') return 'asks';
  if (state === 'ready' && latest?.ending === 'done') return 'done';
  return latest?.text ? 'told' : 'plain';
}

function line(card, name, text) {
  let node = card.querySelector(`.${name}`);
  if (!text) return node?.remove();
  if (!node) card.append(node = make('span', name));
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

export function paintCard(card, entry) {
  const name = card.querySelector('.name'), look = cardLook(entry), { text = '', since } = entry.latest ?? {};
  card.dataset.state = entry.state;
  card.dataset.look = look;
  card.style.setProperty('--full', TASK_COLORS[look === 'asks' ? 'waiting' : entry.state]);
  card.toggleAttribute('aria-current', Boolean(entry.current));
  card.toggleAttribute('data-loading', entry.progress != null);
  card.style.setProperty('--value', barPercent(entry.progress));
  card.setAttribute('aria-label', [entry.task, look === 'asks' ? TASK_STATES.waiting : TASK_STATES[entry.state], text].filter(Boolean).join(', '));
  if (name.textContent !== entry.task) name.textContent = entry.task;
  card.dataset.since = since ?? '';
  line(card, 'age', since ? age(since) : '');
  line(card, 'note', look === 'done' ? '' : text);
}

setInterval(() => {
  if (document.hidden) return;
  for (const card of document.querySelectorAll('#tasks .card:not([data-since=""])')) line(card, 'age', age(Number(card.dataset.since)));
}, AGE_TICK_MS);
