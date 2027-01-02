// The sessions this one sent to the background, listed in its newest answer, over the band it ends on, with how each
// goes; a click on one opens it in a window. Once all have stopped the core reports them here and the finished ones go.

import { make } from '../dom.js';
import { list } from '../app/page.js';
import { data, rows as drawnRows, shared } from '../app/state.js';
import { post } from './parts.js';
import { state } from './state.js';

const GROW_MS = 240;
const REDUCED_MOTION_MS = 100;
const WORDS = { starting: 'Starting', working: 'Working', silent: 'Gone quiet', restarting: 'Restarting after a crash', awaiting: 'Waiting on something',
  waiting: 'Waiting for you', done: 'Done', crashed: 'Crashed' };
// What needs him comes first.
const FIRST = ['crashed', 'waiting'];
const cards = new Map();
const panel = build();

const rank = ({ state }) => (FIRST.includes(state) ? FIRST.indexOf(state) : FIRST.length);

function build() {
  const node = make('section');
  node.id = 'background';
  node.ariaLabel = 'Background sessions';
  const header = make('header');
  const clear = make('button', 'clear', 'Clear');
  clear.type = 'button';
  clear.ariaLabel = 'Clear the crashed background sessions';
  clear.addEventListener('click', () => post({ type: 'clearBackground' }));
  header.append(make('span', 'title', 'In background'), clear, make('span', 'count'));
  node.append(header, make('div', 'sessions'));
  return node;
}

function newestAnswer() {
  for (let at = shared.ids.length - 1; at >= 0; at--) {
    const row = data.get(shared.ids[at]);
    if (row?.kind === 'assistant' && row.items.some(item => item.endedTurn && item.html)) return row;
  }
  return null;
}

// Called each time the transcript is drawn: an answer drawn again comes without the list.
export function placeBackground() {
  if (!cards.size) return panel.remove();
  const answer = newestAnswer();
  if (!answer) {
    if (list.lastElementChild !== panel) list.append(panel);
    return;
  }
  const prose = [...(drawnRows.get(answer.id)?.querySelectorAll('.answer-item > .prose') || [])].at(-1);
  // Scrolled far away, the answer is not drawn.
  if (!prose) return panel.remove();
  const last = [...prose.children].filter(node => node !== panel).at(-1);
  const band = last?.matches('p.answer:not(.short)') ? last : null;
  if (panel.parentNode !== prose || panel.nextElementSibling !== band) prose.insertBefore(panel, band);
}

function slide(node, opening) {
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const shut = still ? { opacity: 0 } : { opacity: 0, height: '0px' };
  const open = still ? { opacity: 1 } : { opacity: 1, height: `${node.offsetHeight}px` };
  return node.animate(opening ? [shut, open] : [open, shut], { duration: still ? REDUCED_MOTION_MS : GROW_MS, easing: 'ease-out' });
}

function cardFor(session) {
  const card = make('button', 'card');
  card.type = 'button';
  card.append(make('span', 'name'), make('span', 'how'), make('span', 'chevron'));
  card.addEventListener('click', () => post({ type: 'focus', id: session.sessionId, scroll: document.getElementById('tasks').scrollTop }));
  return card;
}

function paint(card, session) {
  const name = session.name || 'New session';
  const how = session.reason ? `${WORDS[session.state]}: ${session.reason}` : WORDS[session.state];
  card.dataset.state = session.state;
  card.querySelector('.name').textContent = name;
  card.querySelector('.how').textContent = how;
  card.ariaLabel = `${name}, ${how}`;
}

function reorder(holder, wanted) {
  const places = [...holder.children].filter(card => !card.inert);
  if (places.every((card, at) => card === wanted[at])) return;
  const tops = new Map(places.map(card => [card, card.offsetTop]));
  holder.append(...wanted);
  if (document.hidden || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  for (const [card, top] of tops) {
    const by = top - card.offsetTop;
    if (by) card.animate([{ transform: `translateY(${by}px)` }, { transform: 'none' }], { duration: GROW_MS, easing: 'ease-out' });
  }
}

function leave(id, card) {
  card.inert = true;
  const gone = () => {
    card.remove();
    if (cards.get(id) === card) cards.delete(id);
    placeBackground();
  };
  if (document.hidden) gone();
  else slide(card, false).finished.then(gone);
}

export function drawBackground() {
  const sessions = [...(state.background || [])].sort((left, right) => rank(left) - rank(right));
  const holder = panel.querySelector('.sessions');
  for (const [id, card] of cards) if (!card.inert && !sessions.some(session => session.sessionId === id)) leave(id, card);
  const added = [];
  for (const session of sessions) {
    let card = cards.get(session.sessionId);
    if (!card || card.inert) {
      cards.set(session.sessionId, card = cardFor(session));
      holder.append(card);
      added.push(card);
    }
    paint(card, session);
  }
  reorder(holder, sessions.map(session => cards.get(session.sessionId)));
  if (sessions.length) panel.querySelector('.count').textContent = sessions.length;
  panel.querySelector('.clear').hidden = !sessions.some(session => session.reported && session.state === 'crashed');
  placeBackground();
  // A covered window draws no frames: a motion there would hold the cards at its first one, blank.
  if (!document.hidden) for (const card of added) slide(card, true);
}

export function backgroundDump() {
  return [...document.querySelectorAll('#background .card:not([inert])')].map(card => ({ name: card.querySelector('.name').textContent, state: card.dataset.state, text: card.querySelector('.how').textContent }));
}
