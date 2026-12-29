// What runs in the background, under the sessions: one line with how many sessions with no window are in each state. A
// click on it unfolds them, each with how it goes and since when; a click on one opens it in a window.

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
// The states the line counts together, under the first one's colour.
const COUNTED = [['working', 'starting'], ['awaiting', 'silent', 'restarting'], ['waiting'], ['crashed'], ['done']];
const rows = new Map();

const rank = ({ state }) => (FIRST.includes(state) ? FIRST.indexOf(state) : FIRST.length);

// One that reports to no session is an agent's own trial: out of his sight unless it crashed.
const isListed = ({ reportTo, state }) => Boolean(reportTo) || state === 'crashed';

function fold(open) {
  const panel = $('background');
  panel.toggleAttribute('data-open', open);
  panel.querySelector('.line').ariaExpanded = String(open);
  panel.querySelector('.fold').inert = !open;
}

function paintLine(panel, sessions) {
  const counts = COUNTED.map(states => ({ state: states[0], count: sessions.filter(session => states.includes(session.state)).length })).filter(({ count }) => count);
  panel.querySelector('.line .name').textContent = `${sessions.length} in background`;
  panel.querySelector('.line').ariaLabel = `${sessions.length} in background: ${counts.map(({ state, count }) => `${count} ${WORDS[state].toLowerCase()}`).join(', ')}`;
  panel.querySelector('.tallies').replaceChildren(...counts.map(({ state, count }) => {
    const node = make('span', 'tally', String(count));
    node.dataset.state = state;
    return node;
  }));
}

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
  const line = make('button', 'line');
  line.type = 'button';
  line.ariaExpanded = 'false';
  line.append(make('span', 'name'), make('span', 'tallies'), make('span', 'chevron'));
  line.addEventListener('click', () => fold(!panel.hasAttribute('data-open')));
  header.append(line, clear);
  const folded = make('div', 'fold');
  folded.inert = true;
  folded.append(make('div', 'rows'));
  panel.append(header, folded);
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
  const sessions = (state.background || []).filter(isListed).sort((left, right) => rank(left) - rank(right));
  const panel = $('background');
  if (sessions.length) {
    panel.hidden = false;
    paintLine(panel, sessions);
  }
  for (const [id, row] of rows) {
    if (sessions.some(session => session.sessionId === id)) continue;
    rows.delete(id);
    row.inert = true;
    slide(row, false).finished.then(() => {
      row.remove();
      panel.hidden = !rows.size;
      if (panel.hidden) fold(false);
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
  panel.querySelector('.clear').hidden = !sessions.some(session => STOPPED.includes(session.state));
}

export function backgroundDump() {
  return [...document.querySelectorAll('#background .row:not([inert])')].map(row => ({ name: row.querySelector('.name').textContent, state: row.firstChild.dataset.state, text: row.querySelector('.how').textContent }));
}
