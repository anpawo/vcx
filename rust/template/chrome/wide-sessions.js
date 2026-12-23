// ⌘ tapped twice: the Sessions block grows sideways over the window. The rows in sight stay in the first column, every other session, of any desktop, appears
// beside them, each project one framed block (session-blocks.js); a card brings its window up. It leaves its place in the left column while it is wide, so nothing else moves.

import { $, make } from '../dom.js';
import { fadeRows, readRows, seenShare } from './column-flow.js';
import { drawFrames, placeBlocks } from './session-blocks.js';
import { groupNode } from './session-group.js';
import { REDUCED_MOTION_MS, shown } from './state.js';

const GROW_MS = 280;
// Closing, it lets the columns' rows fade before it shuts over them.
const CLOSE_AFTER_MS = 80;
// Its fill and shadow come softly; closing, they go as it shrinks and are gone once it stops.
const TINT_MS = 260;
const EASING = 'cubic-bezier(.16, 1, .3, 1)';
const COLUMN_PX = 220;
const COLUMN_GAP_PX = 14;
// The panel's side padding and borders.
const FRAME_PX = 22;
// How much taller the columns get at each try when the window has no room for all of them side by side.
const TALLER_BY_PX = 40;
// `kept`: the cards in sight when it opened, top to bottom, with which names above them were, the first row's place in
// the list being `top`. `lower`: how much further down the block goes to show the last one whole. `across`: its columns' width.
const wide = { open: false, scroll: 0, motion: null, tint: null, kept: [], top: 0, lower: 0, across: 0 };
// A box WebKit lays out on a fraction of a pixel is still whole.
const WHOLE = .98;
const EDGE_PX = 1;
// A card cut at the list's bottom is still one he sees from this share of it.
const PART_SEEN = .2;
// The rows' heights add up to at most this much more than they take.
const ROUNDING_PX = 2;

export const sessionsWide = () => wide.open;

// Its place's height, which it keeps but for a last card to show whole. Models under it is pushed to the bottom of the column.
function placeHeight() {
  const left = $('side-left');
  return $('models').offsetTop - (parseFloat(getComputedStyle(left).rowGap) || 0);
}

// What a column holds without scrolling.
function columnRoom(bar) {
  const tasks = $('tasks');
  const under = parseFloat(getComputedStyle(tasks).paddingBottom) || 0;
  return tasks.getBoundingClientRect().bottom - under - (bar.getBoundingClientRect().top + tasks.scrollTop);
}

// What the first column holds from its first row, which may stand higher than a column starts: the list was scrolled.
const keptRoom = () => $('tasks').clientHeight - wide.top + ROUNDING_PX;

// Whether the first column takes the card: it starts in sight and enough of it shows, or its name does.
const staysInPlace = ({ box }, list, named) => box.top >= list.top - EDGE_PX && (named || seenShare(box) >= PART_SEEN);

function keep(rows) {
  const list = $('tasks').getBoundingClientRect();
  wide.kept = [];
  let name = false, sub = false, first = null, last = null;
  for (const row of rows) {
    const { node, box } = row;
    if (node.matches('.bar-frames')) continue;
    if (!node.matches('.card')) {
      if (seenShare(box) < WHOLE) continue;
      if (node.matches('.bar-head')) name = true;
      else sub = true;
      first ??= box;
    } else if (staysInPlace(row, list, name || sub)) {
      first ??= box;
      last = box;
      wide.kept.push({ id: node.dataset.id, name, sub });
      name = sub = false;
    }
  }
  wide.top = first ? first.top - list.top : 0;
  const under = parseFloat(getComputedStyle($('tasks')).paddingBottom) || 0;
  wide.lower = last ? Math.max(0, Math.ceil(last.bottom + under - list.bottom)) : 0;
}

// What stays in the first column: the cards that were in sight, with only the names that were. In a window made
// shorter since, the last ones leave until the rest fits.
function keptPieces(projects, room, gap, tallOf, leadOf) {
  const pieces = () => projects.flatMap(project => {
    const kept = wide.kept.filter(({ id }) => project.cards.some(card => card.node.dataset.id === id));
    const cards = project.cards.filter(card => kept.some(({ id }) => id === card.node.dataset.id));
    if (!cards.length) return [];
    const { sub } = cards[0];
    const labelled = kept.some(each => each.sub && project.cards.find(card => card.node.dataset.id === each.id).sub === sub);
    return [{ name: kept.some(each => each.name) ? project.name : '', cards, under: labelled ? '' : sub }];
  });
  const tall = all => all.reduce((sum, piece) => sum + gap + tallOf(piece), -gap);
  let kept = pieces();
  while (kept.length && wide.kept.length > 1 && tall(kept) - leadOf(kept[0]) > room) {
    wide.kept.pop();
    kept = pieces();
  }
  return kept;
}

const firstRow = column => column.querySelector('.bar-head, .bar-sub, .card');

// The first column's width: the narrow list's, so its cards keep theirs.
const firstWidth = () => $('side-left').clientWidth - FRAME_PX;

// The rows kept from the narrow list, every one on the pixel it was on.
function drawInSight(bar, pieces, measured) {
  const tasks = $('tasks'), column = make('div', 'bar-column in-sight');
  column.style.width = `${firstWidth()}px`;
  column.append(...pieces.map(groupNode));
  bar.replaceChildren(column, measured);
  const top = firstRow(column).getBoundingClientRect().top + tasks.scrollTop - tasks.getBoundingClientRect().top;
  column.style.marginTop = `${wide.top - top}px`;
  return column;
}

// Where each project of the first column stands in `bar`.
function boxesOf(bar, column) {
  const from = bar.getBoundingClientRect().top;
  return [...column.children].map(group => ({
    top: group.getBoundingClientRect().top - from,
    cards: group.querySelector('.card').getBoundingClientRect().top - from,
    bottom: group.getBoundingClientRect().bottom - from,
    named: Boolean(group.querySelector('.bar-head')),
  }));
}

// The projects drawn in `bar`, each one block in its frame: the first column as it was in sight, a project's other
// cards beside those it shows there, then the projects it shows nothing of. When the window has no room for them all
// the columns get taller and the block scrolls.
export function drawColumns(bar, projects) {
  $('session').style.height = `${Math.min(placeHeight() + wide.lower, $('side-left').clientHeight)}px`;
  const listGap = parseFloat(getComputedStyle($('session')).getPropertyValue('--list-gap'));
  const measured = make('div', 'bar-column');
  measured.style.width = `${COLUMN_PX}px`;
  bar.replaceChildren(measured);
  const known = new Map();
  const tallOf = piece => {
    const key = JSON.stringify([piece.name, piece.under, piece.cards.map(card => card.node.dataset.id)]);
    if (!known.has(key)) {
      measured.replaceChildren(groupNode(piece));
      known.set(key, measured.offsetHeight);
    }
    return known.get(key);
  };
  // The blank a piece has above its first row.
  const leadOf = piece => {
    measured.replaceChildren(groupNode(piece));
    return firstRow(measured).getBoundingClientRect().top - measured.getBoundingClientRect().top;
  };
  const room = Math.max(TALLER_BY_PX, columnRoom(bar));
  let first = keptPieces(projects, keptRoom(), listGap, tallOf, leadOf);
  const stays = new Set(first.flatMap(piece => piece.cards));
  const rest = projects.map(({ name, cards }) => ({ name, cards: cards.filter(card => !stays.has(card)), shownAt: first.findIndex(piece => cards.includes(piece.cards[0])) })).filter(project => project.cards.length);
  const across = innerWidth - 2 * $('side-left').offsetLeft - FRAME_PX;
  const columnsIn = width => Math.max(0, Math.floor((width + COLUMN_GAP_PX) / (COLUMN_PX + COLUMN_GAP_PX)));
  const start = first.length ? firstWidth() + COLUMN_GAP_PX : 0;
  const free = columnsIn(across - start);
  // A window one column wide lists them under those in sight.
  const stacked = first.length && !free;
  if (stacked) first = [...first, ...rest];
  const column = first.length ? drawInSight(bar, first, measured) : null;
  const shown = column ? boxesOf(bar, column) : [];
  const blocks = stacked ? [] : placeBlocks(rest, shown, { free: Math.max(1, free), room, tallOf, tallerBy: TALLER_BY_PX });
  const leftOf = at => start + at * (COLUMN_PX + COLUMN_GAP_PX);
  const nodes = blocks.flatMap(block => block.parts.map((part, at) => {
    const node = make('div', 'bar-column');
    Object.assign(node.style, { left: `${leftOf(block.column + at)}px`, top: `${block.top + part.down}px`, width: `${COLUMN_PX}px` });
    node.append(groupNode(part));
    return node;
  }));
  const last = Math.max(-1, ...blocks.map(block => block.column + block.parts.length - 1));
  wide.across = last < 0 ? firstWidth() : leftOf(last) + COLUMN_PX;
  const bottom = Math.max(0, ...[...shown, ...blocks].map(each => each.bottom));
  const frames = drawFrames(shown, blocks, { width: wide.across, height: bottom, firstWidth: firstWidth(), leftOf, columnWidth: COLUMN_PX });
  bar.style.height = `${bottom}px`;
  bar.replaceChildren(...(column ? [column] : []), ...nodes, frames);
}

const sizeOf = node => ({ width: `${node.offsetWidth}px`, height: `${node.offsetHeight}px` });

// As wide as its columns, never less than its place.
export function fitWide() {
  if (!wide.open) return;
  const width = Math.max($('side-left').clientWidth, wide.across + FRAME_PX);
  $('tasks').querySelector('.bar').style.width = `${width - FRAME_PX}px`;
  $('session').style.width = `${width}px`;
}

function play(from, to, delay, done) {
  wide.motion?.cancel();
  if (document.hidden) return done?.();
  const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const steps = calm ? [{ opacity: .4 }, { opacity: 1 }] : [from, to];
  const motion = $('session').animate(steps, calm ? { duration: REDUCED_MOTION_MS, easing: EASING } : { duration: GROW_MS, easing: EASING, delay, fill: 'backwards' });
  wide.motion = motion;
  motion.finished.then(() => done?.(), () => {});
}

function look() {
  const { backgroundColor, boxShadow } = getComputedStyle($('session'));
  return { backgroundColor, boxShadow };
}

// From the fill and shadow it had, `before`, to those it has now.
function tint(before) {
  wide.tint?.cancel();
  wide.tint = document.hidden ? null : $('session').animate([before, look()], { duration: TINT_MS, easing: 'ease-in-out' });
}

export function showSessions(open, redraw) {
  if (open === wide.open) return;
  const panel = $('session'), tasks = $('tasks'), from = sizeOf(panel), rows = readRows(), before = look();
  wide.motion?.cancel();
  delete panel.dataset.closing;
  if (open) {
    wide.scroll = tasks.scrollTop;
    keep(rows);
  }
  wide.open = open;
  panel.toggleAttribute('data-wide', open);
  shown.tasks = shown.taskPlaces = '';
  if (open) {
    redraw();
    fitWide();
    tasks.scrollTop = 0;
    fadeRows(rows);
    tint(before);
    play(from, sizeOf(panel), 0);
    return;
  }
  const bar = tasks.querySelector('.bar');
  for (const node of [panel, bar]) for (const side of ['width', 'height']) node.style.removeProperty(side);
  redraw();
  tasks.scrollTop = wide.scroll;
  const size = sizeOf(panel), to = { ...size, ...look() };
  // Over the window until it is back at its place's size.
  panel.dataset.closing = '';
  Object.assign(panel.style, size);
  // The rows keep their final width while the block shuts over them.
  bar.style.width = `${bar.offsetWidth}px`;
  fadeRows(rows);
  wide.tint?.cancel();
  play({ ...from, ...before }, to, CLOSE_AFTER_MS, () => {
    delete panel.dataset.closing;
    bar.style.removeProperty('width');
    panel.style.removeProperty('width');
    panel.style.removeProperty('height');
  });
}

export function wideSessions(redraw) {
  // A modifier just closed it and is still held: the shortcut it may begin must not open it again.
  let closedByHeld = false;
  const press = event => {
    if (event.type === 'keyup') closedByHeld = false;
    const toggles = window.vcxKeys.is(event, 'sessions');
    if (!toggles && !(wide.open && window.vcxKeys.is(event, 'close'))) {
      // Any other key closes it, ⌘ and the like too, and still acts, so he can type on.
      if (event.type !== 'keydown' || !wide.open) return;
      closedByHeld = window.vcxKeys.isModifier(event);
      window.vcxKeys.endTaps();
      showSessions(false, redraw);
      return;
    }
    event.preventDefault();
    // Escape here closes the block alone: it must not stop the turn too.
    event.stopImmediatePropagation();
    if (!event.repeat && !closedByHeld) showSessions(toggles && !wide.open, redraw);
  };
  for (const type of ['keydown', 'keyup']) addEventListener(type, press, true);
  $('session').addEventListener('mouseleave', () => showSessions(false, redraw));
  document.addEventListener('pointerdown', event => wide.open && !event.target.closest?.('#session') && showSessions(false, redraw), true);
  addEventListener('resize', () => {
    if (!wide.open) return;
    shown.tasks = shown.taskPlaces = '';
    redraw();
  });
}
