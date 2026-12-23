// The open Sessions block's projects, each one framed block: where the cards the first column does not show go, and the
// frames. A project shown there grows to the right, then up; the others take the room left.

// The frame's blank around its cards. A name has a blank above it: the frame starts that much lower, so most of it is
// between the blocks, which stand as far apart as the narrow list spaces them.
const FRAME_PAD_PX = 5;
const NAME_PAD_PX = -9;
const FRAME_GAP_PX = 14;
const FRAME_RADIUS_PX = 12;
// How far above the columns a frame may start before the block's title hides it.
const FRAME_TOP_PX = -11;
// A project's two parts read as one block when their frames share at least this much of their side.
const JOINED_PX = 2 * FRAME_RADIUS_PX;

const padAbove = named => (named ? NAME_PAD_PX : FRAME_PAD_PX);
// From the bottom of one block's cards to the top of the next one's.
const gapAbove = named => FRAME_PAD_PX + FRAME_GAP_PX + padAbove(named);

// `project` over `span` columns, its name above the first one.
function shape({ name, cards }, span, tallOf) {
  const each = Math.ceil(cards.length / span);
  const under = name ? tallOf({ name, cards: cards.slice(0, 1) }) - tallOf({ name: '', cards: cards.slice(0, 1) }) : 0;
  const parts = Array.from({ length: Math.ceil(cards.length / each) }, (_, at) => ({ name: at ? '' : name, cards: cards.slice(at * each, (at + 1) * each), down: at ? under : 0 }));
  return { parts, named: Boolean(name), tall: Math.max(...parts.map(part => part.down + tallOf(part))) };
}

// Never a long row: a block is at least as many cards tall as it is wide.
const maySpan = (count, span, free) => span <= free && Math.ceil(count / span) >= span;

// Each project's other cards beside those `shown`, from their bottom up, none over another. Null when they do not all
// fit in `room` still touching their own.
function beside(growing, shown, room, tallOf) {
  const blocks = growing.map(({ project, span }) => {
    const own = shown[project.shownAt];
    const block = shape({ name: own.named ? '' : project.name, cards: project.cards }, span, tallOf);
    const top = block.tall <= own.bottom - own.cards ? own.cards : own.bottom - block.tall;
    return { ...block, top, column: 0, shownAt: project.shownAt };
  }).sort((a, b) => a.shownAt - b.shownAt);
  let limit = room;
  for (const block of blocks.toReversed()) {
    block.top = Math.min(block.top, limit - block.tall);
    limit = block.top - gapAbove(block.named);
  }
  let floor = 0;
  for (const block of blocks) {
    block.top = Math.max(block.top, floor);
    block.bottom = block.top + block.tall;
    const own = shown[block.shownAt];
    if (block.bottom > room || Math.min(block.bottom, own.bottom) - Math.max(block.top, own.top) < JOINED_PX) return null;
    floor = block.bottom + gapAbove(false);
  }
  return blocks;
}

// The projects the first column shows part of, grown; those that cannot be beside their own cards are left `apart`.
function grow(projects, shown, { free, room, tallOf }) {
  const growing = projects.map(project => ({ project, span: 1 })), apart = [];
  while (growing.length) {
    const blocks = beside(growing, shown, room, tallOf);
    if (blocks) return { blocks, apart };
    const tallestFirst = [...growing].sort((a, b) => b.project.cards.length / b.span - a.project.cards.length / a.span);
    const wider = tallestFirst.find(({ project, span }) => maySpan(project.cards.length, span + 1, free));
    if (wider) wider.span += 1;
    else apart.push(...growing.splice(growing.indexOf(tallestFirst[0]), 1).map(({ project }) => project));
  }
  return { blocks: [], apart };
}

// `block` in the leftmost place free of those `taken`, null when there is none.
function spotFor(project, taken, { free, room, tallOf }) {
  let best = null;
  for (let span = 1; maySpan(project.cards.length, span, free); span += 1) {
    const block = shape(project, span, tallOf), wide = block.parts.length;
    for (let column = 0; column + wide <= free; column += 1) {
      const over = taken.filter(each => each.column < column + wide && column < each.column + each.parts.length);
      const tops = [0, ...over.map(each => each.bottom + gapAbove(block.named))].sort((a, b) => a - b);
      const top = tops.find(top => top + block.tall <= room && over.every(each => top >= each.bottom + gapAbove(block.named) || top + block.tall + gapAbove(each.named) <= each.top));
      if (top === undefined) continue;
      if (!best || column + wide < best.column + best.parts.length) best = { ...block, column, top, bottom: top + block.tall };
      break;
    }
  }
  return best;
}

function fill(projects, taken, space) {
  const blocks = [];
  for (const project of projects) {
    const block = spotFor(project, [...taken, ...blocks], space);
    if (!block) return null;
    blocks.push(block);
  }
  return blocks;
}

const columnsOf = blocks => Math.max(0, ...blocks.map(block => block.column + block.parts.length));

// Where every card of `projects` goes, in at most `free` columns right of those `shown`: `room` tall, taller by
// `tallerBy` until they fit.
export function placeBlocks(projects, shown, { free, room, tallOf, tallerBy }) {
  for (;; room += tallerBy) {
    const space = { free, room, tallOf };
    const { blocks, apart } = grow(projects.filter(project => project.shownAt >= 0), shown, space);
    const others = projects.filter(project => project.shownAt < 0 || apart.includes(project));
    const tallestFirst = [...others].sort((a, b) => tallOf({ ...b, under: '' }) - tallOf({ ...a, under: '' }));
    const filled = [others, tallestFirst].map(order => fill(order, blocks, space)).filter(Boolean).sort((a, b) => columnsOf(a) - columnsOf(b))[0];
    if (filled) return [...blocks, ...filled];
  }
}

// The line around `points`, its corners rounded.
function rounded(points) {
  const toward = (from, to, by) => {
    const far = Math.hypot(to[0] - from[0], to[1] - from[1]);
    return [0, 1].map(axis => from[axis] + (to[axis] - from[axis]) * by / far);
  };
  const line = points.map((point, at) => {
    const before = points.at(at - 1), after = points[(at + 1) % points.length];
    const radius = Math.min(FRAME_RADIUS_PX, ...[before, after].map(other => Math.hypot(other[0] - point[0], other[1] - point[1]) / 2));
    return `${toward(point, before, radius)} Q${point} ${toward(point, after, radius)}`;
  });
  return `M${line.join(' L')} Z`;
}

const boxPoints = ({ left, right, top, bottom }) => [[left, top], [right, top], [right, bottom], [left, bottom]];

// Around `own` in the first column and `grown` beside it, the step between them on the side of the one that sticks out.
function joinedPoints(own, grown) {
  const step = (side, sticksOut) => (own[side] === grown[side] ? [] : (x => [[x, own[side]], [x, grown[side]]])(sticksOut ? own.right : grown.left));
  return [[own.left, own.top], ...step('top', own.top < grown.top), [grown.right, grown.top],
    [grown.right, grown.bottom], ...step('bottom', own.bottom > grown.bottom).toReversed(), [own.left, own.bottom]];
}

export function drawFrames(shown, blocks, { width, height, firstWidth, leftOf, columnWidth }) {
  const around = ({ top, bottom, named }, left, right) => ({ left: left - FRAME_PAD_PX, right: right + FRAME_PAD_PX, top: Math.max(FRAME_TOP_PX, top - padAbove(named)), bottom: bottom + FRAME_PAD_PX });
  const boxOf = block => around(block, leftOf(block.column), leftOf(block.column + block.parts.length - 1) + columnWidth);
  const lines = shown.map((own, at) => {
    const grown = blocks.find(block => block.shownAt === at), box = around(own, 0, firstWidth);
    return grown ? joinedPoints(box, boxOf(grown)) : boxPoints(box);
  });
  lines.push(...blocks.filter(block => block.shownAt === undefined).map(block => boxPoints(boxOf(block))));
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.classList.add('bar-frames');
  svg.setAttribute('aria-hidden', 'true');
  Object.assign(svg.style, { width: `${width}px`, height: `${height}px` });
  svg.append(...lines.map(points => {
    const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    path.setAttribute('d', rounded(points));
    return path;
  }));
  return svg;
}
