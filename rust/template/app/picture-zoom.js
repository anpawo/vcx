// The picture popup's zoom: a pinch, or ⌘ or ⌃ and the wheel, zooms at the pointer; a scroll or a drag moves the picture.

import { $ } from '../dom.js';

const MAX_ZOOM = 10;
// The wheel travel that multiplies the zoom by e, as in the charts (chart/kit.js).
const WHEEL_ZOOM_PX = 100;
// A press that moves less than this is still a click, which copies the picture.
const DRAG_START_PX = 3;

const overlay = $('preview'), image = overlay.querySelector('img');
let zoom = 1, x = 0, y = 0, pinch = 1, drag = null, dragged = false;

// The popup is centred in the window: a side longer than the window moves to its edges, a shorter one stays centred.
function place() {
  const reachX = Math.max(0, (image.offsetWidth * zoom - innerWidth) / 2), reachY = Math.max(0, (image.offsetHeight * zoom - innerHeight) / 2);
  x = Math.max(-reachX, Math.min(reachX, x));
  y = Math.max(-reachY, Math.min(reachY, y));
  image.style.transform = zoom > 1 ? `translate(${x}px, ${y}px) scale(${zoom})` : '';
}

function zoomAt(factor, clientX, clientY) {
  const next = Math.min(MAX_ZOOM, Math.max(1, zoom * factor)), ratio = next / zoom;
  const px = clientX - innerWidth / 2, py = clientY - innerHeight / 2;
  x = px - (px - x) * ratio;
  y = py - (py - y) * ratio;
  zoom = next;
  place();
}

function pan(dx, dy) {
  x += dx;
  y += dy;
  place();
}

export function resetZoom() {
  zoom = 1;
  x = y = 0;
  drag = null;
  dragged = false;
  place();
}

overlay.addEventListener('wheel', event => {
  event.preventDefault();
  if (event.ctrlKey || event.metaKey) zoomAt(Math.exp(-event.deltaY / WHEEL_ZOOM_PX), event.clientX, event.clientY);
  else pan(-event.deltaX, -event.deltaY);
}, { passive: false });

// WebKit hands a trackpad pinch to the page as gesture events, with the scale since the pinch began.
overlay.addEventListener('gesturestart', event => { event.preventDefault(); pinch = 1; });
overlay.addEventListener('gesturechange', event => {
  event.preventDefault();
  zoomAt(event.scale / pinch, event.clientX, event.clientY);
  pinch = event.scale;
});

overlay.addEventListener('mousedown', event => {
  dragged = false;
  if (zoom === 1 || event.button !== 0) return;
  event.preventDefault();
  drag = { x: event.clientX, y: event.clientY };
});
addEventListener('mousemove', event => {
  if (!drag) return;
  const dx = event.clientX - drag.x, dy = event.clientY - drag.y;
  if (!dragged && Math.hypot(dx, dy) < DRAG_START_PX) return;
  dragged = true;
  drag = { x: event.clientX, y: event.clientY };
  pan(dx, dy);
});
addEventListener('mouseup', () => { drag = null; });
// The click that ends a drag neither copies the picture nor closes the popup.
overlay.addEventListener('click', event => {
  if (dragged) event.stopImmediatePropagation();
  dragged = false;
}, true);
addEventListener('resize', place);
