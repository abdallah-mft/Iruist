// Floating camera bubble: plain always-on-top video of the Iruist camera.
// The window is transparent; the page draws the circle (or rounded square) with smooth
// edges. Left-drag moves it, right-drag scales it (around its center), like CameraThing.
import { drawLoop, pauseWhenHidden, connect, createVideo, drawView, easeVp, clampVp, orientationOf, lookFilter } from '/controls.js';
import { initLang } from '/i18n.js';

await initLang();

const $ = (s) => document.querySelector(s);
const bub = $('#bub'), canvas = $('#view'), ctx = canvas.getContext('2d', { alpha: true });
const ipc = (m) => { try { window.ipc.postMessage(m); } catch {} };

let shape = localStorage.bubbleShape === 'square' ? 'square' : 'circle';
let mirror = localStorage.bubbleMirror === '1';
const RINGS = ['', '#FFFFFF', '#CFCAFF', '#FAE3AE', '#9CC7A4', '#0B0F1D'];
let ring = RINGS.includes(localStorage.bubbleRing) ? localStorage.bubbleRing : '';
let lz = 1; // bubble-only zoom (mouse wheel), on top of the camera framing
let state = { ez: 1, cx: 0.5, cy: 0.5 };
let shown = { ez: 1, cx: 0.5, cy: 0.5 };
let dirty = true; // something to draw: new frame, view change, resize

const conn = connect('desk', {
  onText(m) {
    if (m.t === 'state') { state = m.v; dirty = true; kick(); }
    else if (m.t === 'codec') video.setCodec(m.v);
    else if (m.t === 'resync') video.reset();
    else if (m.t === 'phone' && !m.connected) { video.clear(); dirty = true; }
  },
  onBin: (b) => video.push(b),
  onOpen: () => restatePause && restatePause(),
  onClose: () => { video.clear(); dirty = true; },
});
let restatePause = null;
const video = createVideo(conn, () => kick && kick());
restatePause = pauseWhenHidden(conn, video);

// ---------- shape ----------

function applyShape() {
  dirty = true;
  if (kick) kick();
  $('#shape').innerHTML = shape === 'square'
    ? '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8"/></svg>'
    : '<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="4"/></svg>';
  ipc(`shape:${shape}`);
}

// ---------- mouse: left-drag moves, right-drag scales ----------

let scaling = null, pendingSide = 0;
bub.addEventListener('pointerdown', (e) => {
  if (e.target.closest('button')) return;
  if (e.button === 0) { ipc('drag'); return; }
  if (e.button !== 2) return;
  bub.setPointerCapture(e.pointerId);
  scaling = { x: e.screenX, y: e.screenY, side: innerWidth };
  bub.style.cursor = 'nwse-resize';
});
bub.addEventListener('pointermove', (e) => {
  if (!scaling) return;
  // Drag right or down to grow, left or up to shrink.
  const d = (e.screenX - scaling.x + e.screenY - scaling.y) * 0.8;
  const side = Math.round(scaling.side + d);
  if (!pendingSide) requestAnimationFrame(() => { ipc(`scale:${pendingSide}`); pendingSide = 0; });
  pendingSide = side;
});
const endScale = (e) => {
  if (!scaling) return;
  scaling = null;
  bub.style.cursor = '';
  try { bub.releasePointerCapture(e.pointerId); } catch {}
};
bub.addEventListener('pointerup', endScale);
bub.addEventListener('pointercancel', endScale);
addEventListener('contextmenu', (e) => e.preventDefault());
addEventListener('keydown', (e) => {
  if (e.key === 'Escape') ipc('close');
  else if (e.key === '+' || e.key === '=') ipc(`scale:${Math.round(innerWidth * 1.1)}`);
  else if (e.key === '-') ipc(`scale:${Math.round(innerWidth / 1.1)}`);
});

$('#close').onclick = () => ipc('close');
$('#ring').onclick = () => { ring = RINGS[(RINGS.indexOf(ring) + 1) % RINGS.length]; localStorage.bubbleRing = ring; dirty = true; kick(); };

// Wheel zooms the bubble view only; double-click resets it.
let tipTimer = 0;
function tip(text) {
  const t = $('#tip'); t.textContent = text; t.hidden = false;
  clearTimeout(tipTimer); tipTimer = setTimeout(() => { t.hidden = true; }, 900);
}
addEventListener('wheel', (e) => {
  e.preventDefault();
  lz = Math.min(4, Math.max(1, lz * (e.deltaY < 0 ? 1.12 : 1 / 1.12)));
  if (lz < 1.02) lz = 1;
  tip(`${lz.toFixed(1)}x`); dirty = true; kick();
}, { passive: false });
bub.addEventListener('dblclick', (e) => { if (!e.target.closest('button')) { lz = 1; tip('1.0x'); dirty = true; kick(); } });
$('#mirror').onclick = () => { mirror = !mirror; localStorage.bubbleMirror = mirror ? '1' : '0'; dirty = true; kick(); };
$('#shape').onclick = () => {
  shape = shape === 'circle' ? 'square' : 'circle';
  localStorage.bubbleShape = shape;
  applyShape();
};

// ---------- drawing: only when there is something new ----------

let last = performance.now(), lastFrame = null, wasFresh = false;
function draw(now) {
  const dt = Math.min(0.1, (now - last) / 1000);
  last = now;
  const target = clampVp(state);
  const moving = Math.abs(shown.ez - target.ez) + Math.abs(shown.cx - target.cx) + Math.abs(shown.cy - target.cy) > 1e-4;
  const f = video.frame;
  const fresh = !!f && now - video.lastAt < 2000;
  const dpr = Math.min(2, devicePixelRatio || 1);
  const W = Math.max(1, Math.round(canvas.clientWidth * dpr)), H = Math.max(1, Math.round(canvas.clientHeight * dpr));
  if (!dirty && !moving && f === lastFrame && fresh === wasFresh && canvas.width === W && canvas.height === H) return false;
  dirty = false; lastFrame = f; wasFresh = fresh;
  shown = easeVp(shown, target, dt);
  if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
  const o = orientationOf(state);
  ctx.clearRect(0, 0, W, H);
  ctx.save();
  ctx.beginPath();
  const pad = 1.5 * dpr; // keep the edge off the window border
  if (shape === 'square') ctx.roundRect(pad, pad, W - 2 * pad, H - 2 * pad, (Math.min(W, H) - 2 * pad) * 0.22);
  else ctx.ellipse(W / 2, H / 2, W / 2 - pad, H / 2 - pad, 0, 0, Math.PI * 2);
  ctx.clip();
  const vp = lz > 1 ? clampVp({ ez: shown.ez * lz, cx: shown.cx, cy: shown.cy }) : shown;
  ctx.filter = lookFilter(state.look);
  drawView(ctx, fresh ? f : null, f && f.displayWidth, f && f.displayHeight, vp, { ...o, mirror: o.mirror !== mirror }, W, H, false);
  ctx.filter = 'none';
  ctx.restore();
  if (ring) {
    const lw = Math.max(2, Math.min(W, H) * 0.018);
    ctx.lineWidth = lw; ctx.strokeStyle = ring;
    ctx.beginPath();
    const p2 = pad + lw / 2;
    if (shape === 'square') ctx.roundRect(p2, p2, W - 2 * p2, H - 2 * p2, (Math.min(W, H) - 2 * p2) * 0.22);
    else ctx.ellipse(W / 2, H / 2, W / 2 - p2, H / 2 - p2, 0, 0, Math.PI * 2);
    ctx.stroke();
  }
  $('#idle').hidden = fresh;
  return moving;
}

let kick = null;
kick = drawLoop(draw);
applyShape();
