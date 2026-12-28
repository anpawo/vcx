// What runs in the background, under the sessions: each session with no window, how it goes and since when. A click
// opens it in a window.

import { $, make } from '../dom.js';
import { post } from './parts.js';
import { paintAge } from './session-card.js';
import { state } from './state.js';

const GROW_MS = 240;
const REDUCED_MOTION_MS = 100;
const WORDS = { starting: 'Starting', working: 'Working', silent: 'Gone quiet', restarting: 'Restarting after a crash', awaiting: 'Waiting on something',
  waiting: 'Waiting for you', done: 'Done', crashed: 'Crashed' };
// What needs him comes first, in sight whatever the list's height.
const FIRST = ['crashed', 'waiting'];
const STOPPED = ['done', 'crashed'];
const rows = new Map();

const rank = ({ state }) => (FIRST.includes(state) ? FIRST.indexOf(state) : FIRST.length);

export function backgroundPanel() {
  const panel = make('section');
  panel.id = 'background';
  panel.hidden = true;
  panel.ariaLabel = 'Background sessions';
  const header = make('header');
  const clear = make('button', 'clear react', 'Clear');
  clear.type = 'button';
  clear.ariaLabel = 'Clear the finished and crashed background sessions';
  clear.addEventListener('click', () => post({ type: 'clearBackground' }));
  header.append(make('span', 'name', 'BACKGROUND'), clear, make('span', 'count'));
  panel.append(header, make('div', 'rows'));
  return panel;
}

function slide(node, opening) {
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const shut = still ? { opacity: 0 } : { opacity: 0, height: '0px' };
  const open = still ? { opacity: 1 } : { opacity: 1, height: `${node.offsetHeight}px` };
  return node.animate(opening ? [shut, open] : [open, shut], { duration: still ? REDUCED_MOTION_MS : GROW_MS, easing: 'ease-out' });
}

function rowFor(session) {
  const row = make('div', 'row');
  const card = make('button', 'card react');
  card.type = 'button';
  const head = make('span', 'head');
  head.append(make('span', 'name'));
  card.append(head, make('span', 'how'));
  card.addEventListener('click', () => post({ type: 'focus', id: session.sessionId, scroll: $('tasks').scrollTop }));
  row.append(card);
  return row;
}

function paint(row, session) {
  const card = row.firstChild;
  const name = session.name || 'New session';
  const how = session.reason ? `${WORDS[session.state]}: ${session.reason}` : WORDS[session.state];
  card.dataset.state = session.state;
  card.querySelector('.name').textContent = name;
  card.querySelector('.how').textContent = how;
  card.ariaLabel = `${name}, ${how}`;
  const head = card.querySelector('.head');
  head.dataset.since = session.since ?? '';
  paintAge(head);
}

function reorder(list, wanted) {
  const places = [...list.children].filter(row => !row.inert);
  if (places.every((row, at) => row === wanted[at])) return;
  const tops = new Map(places.map(row => [row, row.offsetTop]));
  list.append(...wanted);
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  for (const [row, top] of tops) {
    const by = top - row.offsetTop;
    if (by) row.animate([{ transform: `translateY(${by}px)` }, { transform: 'none' }], { duration: GROW_MS, easing: 'ease-out' });
  }
}

export function drawBackground() {
  const sessions = [...state.background || []].sort((left, right) => rank(left) - rank(right));
  const panel = $('background');
  if (sessions.length) panel.hidden = false;
  for (const [id, row] of rows) {
    if (sessions.some(session => session.sessionId === id)) continue;
    rows.delete(id);
    row.inert = true;
    slide(row, false).finished.then(() => {
      row.remove();
      panel.hidden = !rows.size;
    });
  }
  const list = panel.querySelector('.rows');
  for (const session of sessions) {
    let row = rows.get(session.sessionId);
    const added = !row;
    if (added) {
      rows.set(session.sessionId, row = rowFor(session));
      list.append(row);
    }
    paint(row, session);
    if (added) slide(row, true);
  }
  reorder(list, sessions.map(session => rows.get(session.sessionId)));
  panel.querySelector('.count').textContent = sessions.length || '';
  panel.querySelector('.clear').hidden = !sessions.some(session => STOPPED.includes(session.state));
}

export function backgroundDump() {
  return [...document.querySelectorAll('#background .row:not([inert])')].map(row => ({ name: row.querySelector('.name').textContent, state: row.firstChild.dataset.state, text: row.querySelector('.how').textContent }));
}
