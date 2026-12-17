// Floating camera bubble: plain always-on-top video of the Iruist camera.
// The app cuts the window to the shape (circle, square, 16:9); this page only
// draws video and turns mouse input into move/resize requests (window.ipc).
import { pauseWhenHidden, connect, createVideo, drawView, easeVp, clampVp, orientationOf } from '/controls.js';

const $ = (s) => document.querySelector(s);
const canvas = $('#view'), ctx = canvas.getContext('2d', { alpha: false });
const ipc = (m) => { try { window.ipc.postMessage(m); } catch {} };
const SHAPES = ['circle', 'square', 'wide'];
const EDGE = 12; // px band along the outline that resizes instead of moving

let shape = SHAPES.includes(localStorage.bubbleShape) ? localStorage.bubbleShape : 'circle';
let mirror = localStorage.bubbleMirror === '1';
let state = { ez: 1, cx: 0.5, cy: 0.5 };
let shown = { ez: 1, cx: 0.5, cy: 0.5 };

const conn = connect('desk', {
  onText(m) {
    if (m.t === 'state') state = m.v;
    else if (m.t === 'codec') video.setCodec(m.v);
    else if (m.t === 'resync') video.reset();
    else if (m.t === 'phone' && !m.connected) video.clear();
  },
  onBin: (b) => video.push(b),
  onOpen: () => restatePause && restatePause(),
  onClose: () => video.clear(),
});
let restatePause = null;
const video = createVideo(conn);
restatePause = pauseWhenHidden(conn, video);

// ---------- shape ----------

function applyShape() {
  ipc(`shape:${shape}`);
  fit();
}

/** Keep the window at the shape's aspect: square for circle/square, 16:9 for wide. */
function fit() {
  const W = innerWidth, H = innerHeight;
  const w = shape === 'wide' ? Math.max(W, Math.round(H * 16 / 9)) : Math.max(W, H);
  const h = shape === 'wide' ? Math.round(w * 9 / 16) : w;
  if (Math.abs(w - W) > 1 || Math.abs(h - H) > 1) ipc(`size:${w}:${h}`);
}
let fitTimer = 0;
addEventListener('resize', () => { clearTimeout(fitTimer); fitTimer = setTimeout(fit, 250); });

function scale(k) {
  const w = Math.round(Math.max(120, Math.min(1600, innerWidth * k)));
  ipc(`size:${w}:${shape === 'wide' ? Math.round(w * 9 / 16) : w}`);
}

// ---------- mouse: drag to move, drag the outline to resize, wheel to scale ----------

/** Resize direction for a point, or '' when it is inside (move). */
function edgeAt(x, y) {
  const W = innerWidth, H = innerHeight;
  if (shape === 'circle') {
    const r = Math.min(W, H) / 2, dx = x - W / 2, dy = y - H / 2;
    if (Math.hypot(dx, dy) < r - EDGE) return '';
    const a = (Math.atan2(dy, dx) * 180) / Math.PI; // -180..180, 0 = east, y down
    return ['W', 'NW', 'N', 'NE', 'E', 'SE', 'S', 'SW', 'W'][Math.round((a + 180) / 45)];
  }
  const n = y < EDGE, s = y > H - EDGE, w = x < EDGE, e = x > W - EDGE;
  return (n ? 'N' : s ? 'S' : '') + (w ? 'W' : e ? 'E' : '');
}
const CURSOR = { N: 'ns', S: 'ns', E: 'ew', W: 'ew', NE: 'nesw', SW: 'nesw', NW: 'nwse', SE: 'nwse' };

canvas.addEventListener('mousemove', (e) => {
  const d = edgeAt(e.clientX, e.clientY);
  canvas.style.cursor = d ? `${CURSOR[d]}-resize` : 'move';
});
canvas.addEventListener('mousedown', (e) => {
  if (e.button !== 0 || e.detail > 1) return;
  const d = edgeAt(e.clientX, e.clientY);
  ipc(d ? `resize:${d}` : 'drag');
});
canvas.addEventListener('dblclick', () => scale(innerWidth < 300 ? 1.6 : 1 / 1.6));
addEventListener('wheel', (e) => { e.preventDefault(); scale(e.deltaY < 0 ? 1.1 : 1 / 1.1); }, { passive: false });
addEventListener('contextmenu', (e) => e.preventDefault());
addEventListener('keydown', (e) => {
  if (e.key === 'Escape') ipc('close');
  else if (e.key === '+' || e.key === '=') scale(1.1);
  else if (e.key === '-') scale(1 / 1.1);
});

$('#close').onclick = () => ipc('close');
$('#mirror').onclick = () => { mirror = !mirror; localStorage.bubbleMirror = mirror ? '1' : '0'; };
$('#shape').onclick = () => {
  shape = SHAPES[(SHAPES.indexOf(shape) + 1) % SHAPES.length];
  localStorage.bubbleShape = shape;
  applyShape();
};

// ---------- drawing ----------

let last = performance.now();
function draw(now) {
  requestAnimationFrame(draw);
  const dpr = Math.min(2, devicePixelRatio || 1);
  const W = Math.max(1, Math.round(innerWidth * dpr)), H = Math.max(1, Math.round(innerHeight * dpr));
  if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
  shown = easeVp(shown, clampVp(state), Math.min(0.1, (now - last) / 1000));
  last = now;
  const f = video.frame;
  const fresh = !!f && now - video.lastAt < 2000;
  const o = orientationOf(state);
  drawView(ctx, fresh ? f : null, f && f.displayWidth, f && f.displayHeight, shown, { ...o, mirror: o.mirror !== mirror }, W, H, false);
  $('#idle').hidden = fresh;
}

applyShape();
requestAnimationFrame(draw);
