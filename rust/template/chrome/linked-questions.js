// The question each linked session's last reply ended on, over the status line until he answers it (26/12: "I can know
// about it except by clicking, not good"); a click opens that session's chat.

import { $, make } from '../dom.js';
import { state } from './state.js';
import { openChat } from './linked-chat.js';

const GROW_MS = 240;
const REDUCED_MOTION_MS = 100;
const nodes = new Map();

export function linkedQuestions() {
  const list = make('section');
  list.id = 'linked-questions';
  list.ariaLabel = 'Questions from linked sessions';
  return list;
}

function slide(node, opening) {
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const shut = still ? { opacity: 0 } : { opacity: 0, height: '0px', marginBottom: '0px' };
  const open = still ? { opacity: 1 } : { opacity: 1, height: `${node.offsetHeight}px`, marginBottom: getComputedStyle(node).marginBottom };
  return node.animate(opening ? [shut, open] : [open, shut], { duration: still ? REDUCED_MOTION_MS : GROW_MS, easing: 'ease-out' });
}

function bandFor(session) {
  const node = make('div', 'linked-question');
  const card = make('div', 'card react');
  card.role = 'button';
  card.tabIndex = 0;
  const head = make('div', 'head');
  head.append(make('i'), make('b'), make('span', '', 'Answer ›'));
  card.append(head, make('div', 'prose'));
  card.addEventListener('click', event => { if (!event.target.closest('a')) openChat(session.id); });
  card.addEventListener('keydown', event => {
    if (event.target !== card || !['Enter', ' '].includes(event.key)) return;
    event.preventDefault();
    openChat(session.id);
  });
  node.append(card);
  $('linked-questions').append(node);
  return node;
}

function drawBand(session) {
  let node = nodes.get(session.id);
  const added = !node;
  if (added) nodes.set(session.id, node = bandFor(session));
  node.querySelector('b').textContent = session.name;
  if (node.question !== session.question) {
    node.question = session.question;
    node.querySelector('.prose').innerHTML = session.question;
  }
  if (added) slide(node, true);
}

export function drawLinkedQuestions() {
  const asking = (state.linkedSessions || []).filter(session => session.question);
  for (const [id, node] of nodes) {
    if (asking.some(session => session.id === id)) continue;
    nodes.delete(id);
    node.inert = true;
    slide(node, false).finished.then(() => node.remove());
  }
  asking.forEach(drawBand);
}

export function questionsDump() {
  return [...nodes.values()].map(node => ({ name: node.querySelector('b').textContent, text: node.querySelector('.prose').textContent.trim() }));
}
