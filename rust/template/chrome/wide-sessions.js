// ⌘ tapped twice: the Sessions block grows sideways over the window. The rows in sight stay in the first column, every other session, of any desktop, appears
// in as few new columns as hold them; a card brings its window up. It leaves its place in the left column while it is wide, so nothing else moves.

import { $, make } from '../dom.js';
import { fadeRows, readRows, seenShare } from './column-flow.js';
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
// `kept`: the cards whole in sight when it opened, top to bottom, with which names above them were, the first row's
// place in the list being `top`.
const wide = { open: false, scroll: 0, motion: null, tint: null, kept: [], top: 0 };
// A box WebKit lays out on a fraction of a pixel is still whole.
const WHOLE = .98;
// The rows' heights add up to at most this much more than they take.
const ROUNDING_PX = 2;

export const sessionsWide = () => wide.open;

// Its place's height, which it keeps: it only grows sideways. Models under it is pushed to the bottom of the column.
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

// A project taller than a column goes on in the next one, under its name again.
function cut({ name, cards }, room, tallOf) {
  const pieces = [];
  for (const card of cards) {
    const longer = { name, cards: [...(pieces.at(-1)?.cards ?? []), card] };
    if (pieces.length && tallOf(longer) <= room) pieces[pieces.length - 1] = longer;
    else pieces.push({ name, cards: [card] });
  }
  return pieces;
}

// Each piece in the first column with room left for it.
function firstFit(pieces, room, gap) {
  const columns = [];
  for (const piece of pieces) {
    const column = columns.find(each => each.tall + gap + piece.tall <= room);
    if (column) column.pieces.push(piece), column.tall += gap + piece.tall;
    else columns.push({ pieces: [piece], tall: piece.tall });
  }
  return columns.map(column => column.pieces);
}

// The same number of columns as `firstFit` needs at best, each piece in the shortest one with room for it.
function evenly(pieces, room, gap) {
  const tallestFirst = [...pieces].sort((a, b) => b.tall - a.tall);
  const fitted = [firstFit(pieces, room, gap), firstFit(tallestFirst, room, gap)].sort((a, b) => a.length - b.length)[0];
  const columns = fitted.map(() => ({ pieces: [], tall: -gap }));
  for (const piece of tallestFirst) {
    const column = columns.reduce((best, each) => (each.tall < best.tall ? each : best));
    if (column.tall + gap + piece.tall > room && column.pieces.length) return fitted;
    column.pieces.push(piece);
    column.tall += gap + piece.tall;
  }
  return columns.map(column => column.pieces);
}

// Each column filled to its end, a project cut wherever that falls: more fits than with whole projects.
function poured(projects, room, gap, tallOf) {
  const columns = [];
  let tall = 0;
  for (const { name, cards } of projects) {
    let piece = null;
    for (const card of cards) {
      const longer = piece && { name, cards: [...piece.cards, card] }, alone = { name, cards: [card] };
      if (piece && tall - tallOf(piece) + tallOf(longer) <= room) {
        tall += tallOf(longer) - tallOf(piece);
        columns.at(-1)[columns.at(-1).length - 1] = piece = longer;
        continue;
      }
      piece = alone;
      if (columns.length && tall + gap + tallOf(alone) <= room) columns.at(-1).push(alone), tall += gap + tallOf(alone);
      else columns.push([alone]), tall = tallOf(alone);
    }
  }
  return columns;
}

function keep(rows) {
  const whole = rows.filter(row => seenShare(row.box) >= WHOLE);
  wide.kept = [];
  let name = false, sub = false, first = null;
  for (const row of whole) {
    const { node, box } = row;
    if (node.matches('.bar-head')) name = true, first ??= box;
    else if (node.matches('.bar-sub')) sub = true, first ??= box;
    else {
      first ??= box;
      wide.kept.push({ id: node.dataset.id, name, sub });
      name = sub = false;
    }
  }
  wide.top = first ? first.top - $('tasks').getBoundingClientRect().top : 0;
}

// What stays in the first column: the cards that were whole in sight, with only the names that were. In a window made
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

// The projects drawn in `bar`: the first column as it was in sight, the rest shared between as few columns as its
// place's height allows. When the window is too narrow for them, projects are cut to
// fill each column, then the columns get taller and the block scrolls.
export function drawColumns(bar, projects) {
  $('session').style.height = `${placeHeight()}px`;
  const listGap = parseFloat(getComputedStyle($('session')).getPropertyValue('--list-gap'));
  const measured = make('div', 'bar-column');
  bar.replaceChildren(measured);
  bar.style.width = `${COLUMN_PX}px`;
  const gap = parseFloat(getComputedStyle(measured).rowGap) || 0;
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
  const across = innerWidth - 2 * $('side-left').offsetLeft - FRAME_PX;
  let room = Math.max(TALLER_BY_PX, columnRoom(bar));
  const first = keptPieces(projects, keptRoom(), listGap, tallOf, leadOf);
  const columnsIn = width => Math.max(0, Math.floor((width + COLUMN_GAP_PX) / (COLUMN_PX + COLUMN_GAP_PX)));
  const most = first.length ? 1 + columnsIn(across - firstWidth() - COLUMN_GAP_PX) : columnsIn(across);
  const stays = new Set(first.flatMap(piece => piece.cards));
  const others = projects.map(({ name, cards }) => ({ name, cards: cards.filter(card => !stays.has(card)) })).filter(piece => piece.cards.length);
  const free = Math.max(1, most - (first.length ? 1 : 0));
  const pack = () => {
    const pieces = others.flatMap(project => cut(project, room, tallOf)).map((piece, at) => ({ ...piece, at, tall: tallOf(piece) }));
    const columns = evenly(pieces, room, gap);
    if (columns.length > free) return poured(others, room, gap, tallOf);
    for (const column of columns) column.sort((a, b) => a.at - b.at);
    return columns.sort((a, b) => a[0].at - b[0].at);
  };
  let columns = pack();
  while (columns.length > free) {
    room += TALLER_BY_PX;
    columns = pack();
  }
  // A window one column wide lists them under those in sight.
  const all = !first.length ? columns : most === 1 ? [[...first, ...columns.flat()]] : [first, ...columns];
  bar.replaceChildren(...all.map(pieces => {
    const column = make('div', 'bar-column');
    column.append(...pieces.map(groupNode));
    return column;
  }));
  if (!first.length) return;
  const column = bar.firstElementChild, tasks = $('tasks');
  column.classList.add('in-sight');
  column.style.width = `${firstWidth()}px`;
  // Every row on the pixel it was on.
  const top = firstRow(column).getBoundingClientRect().top + tasks.scrollTop - tasks.getBoundingClientRect().top;
  column.style.marginTop = `${wide.top - top}px`;
}

const sizeOf = node => ({ width: `${node.offsetWidth}px`, height: `${node.offsetHeight}px` });

// As wide as its columns, never less than its place.
export function fitWide() {
  if (!wide.open) return;
  const columns = [...$('tasks').querySelector('.bar').children];
  const wanted = columns.reduce((sum, column) => sum + COLUMN_GAP_PX + (column.matches('.in-sight') ? firstWidth() : COLUMN_PX), FRAME_PX - COLUMN_GAP_PX);
  const width = Math.max($('side-left').clientWidth, wanted);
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
  for (const node of [panel, bar]) node.style.removeProperty('width');
  panel.style.removeProperty('height');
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
