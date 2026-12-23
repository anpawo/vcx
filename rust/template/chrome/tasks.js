// The task bar: every session, by project.

import { $ } from '../dom.js';
import { TASK_STATES, cardLook, paintCard, taskCard } from './session-card.js';
import { groupNode } from './session-group.js';
import { shown, state } from './state.js';
import { drawColumns, fitWide, sessionsWide } from './wide-sessions.js';

// Projects in the order their first window opened, each keeping its windows' order (18/12: a busy project moving
// under the others reordered the panel under him; reverted).
function groups(entries) {
  const order = [];
  for (const entry of entries) if (!order.includes(entry.group)) order.push(entry.group);
  return order.map(group => ({ group, entries: entries.filter(entry => entry.group === group) }));
}

// Fleet's sub-cards: inside a project, each sub-project's windows under its name, the project's own windows first.
function subgroups(entries) {
  const order = [''];
  for (const entry of entries) if (!order.includes(entry.sub || '')) order.push(entry.sub || '');
  return order.map(sub => ({ sub, entries: entries.filter(entry => (entry.sub || '') === sub) })).filter(part => part.entries.length);
}

export function drawTasks() {
  const entries = (state.tasks || []).filter(entry => TASK_STATES[entry.state] && (sessionsWide() || !entry.elsewhere));
  // The sessions only the wide block shows come after the others, which keep their places.
  entries.sort((a, b) => Boolean(a.elsewhere) - Boolean(b.elsewhere));
  const signature = JSON.stringify(entries);
  if (signature === shown.tasks) return;
  shown.tasks = signature;
  const tasks = $('tasks'), bar = tasks.querySelector('.bar');
  // The same cards in the same places (a state, a name or the current window changed): they are repainted where
  // they stand, so the bar keeps its nodes, its scroll and its scroll bar instead of being rebuilt under the pointer.
  // The wide block's columns are packed by the cards' heights, so there a new look packs them again.
  const grouped = groups(entries);
  const places = JSON.stringify(grouped.flatMap(part => part.entries.map(entry => [entry.id, entry.group, entry.sub || '', sessionsWide() && cardLook(entry)])));
  if (places === shown.taskPlaces) {
    for (const entry of entries) paintCard(bar.querySelector(`.card[data-id="${CSS.escape(entry.id)}"]:not([data-ghost])`), entry);
    return;
  }
  shown.taskPlaces = places;
  $('session').querySelector('header .count').textContent = entries.length ? String(entries.length) : '';
  const projects = grouped.map(({ group, entries }) => ({
    name: grouped.length > 1 ? group.split('/').filter(Boolean).pop() || 'Uncategorized' : '',
    cards: subgroups(entries).flatMap(part => part.entries.map(entry => ({ node: taskCard(entry), sub: part.sub }))),
  }));
  bar.hidden = !entries.length;
  if (sessionsWide()) drawColumns(bar, projects);
  else bar.replaceChildren(...projects.map(groupNode));
  fitWide();
}
