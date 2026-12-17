// Floating camera bubble: an always-on-top self view of the Iruist camera.
// The native window is frameless and transparent; this page draws the shape,
// and asks the app (window.ipc) to move or resize the window.
import { connect, createVideo, drawView, easeVp, clampVp, orientationOf } from '/controls.js';

const $ = (s) => document.querySelector(s);
const bub = $('#bub'), canvas = $('#view'), ctx = canvas.getContext('2d', { alpha: false });
const ipc = (m) => { try { window.ipc.postMessage(m); } catch {} };
const MARGIN = 10;
const SHAPES = ['circle', 'square', 'wide'];
const ICONS = {
  circle: '<circle cx="12" cy="12" r="8"/>',
  square: '<rect x="4" y="4" width="16" height="16" rx="4"/>',
  wide: '<rect x="2" y="6" width="20" height="12" rx="3"/>',
};

let shape = SHAPES.includes(localStorage.bubbleShape) ? localStorage.bubbleShape : 'circle';
let mirror = localStorage.bubbleMirror === '1';
let state = { ez: 1, cx: 0.5, cy: 0.5 };
let shown = { ez: 1, cx: 0.5, cy: 0.5 };
let streaming = false;
let box = { x: 0, y: 0, w: 100, h: 100 };

const conn = connect('desk', { onText, onBin: (b) => video.push(b), onClose: () => { streaming = false; video.clear(); } });
const video = createVideo(conn);

function onText(m) {
  if (m.t === 'state') state = m.v;
  else if (m.t === 'codec') video.setCodec(m.v);
  else if (m.t === 'resync') video.reset();
  else if (m.t === 'phone' && !m.connected) { streaming = false; video.clear(); }
  else if (m.t === 'stats') streaming = !!m.v.streaming;
}

// ---------- shape and layout ----------

/** Wobbly closed outline (marker style), deterministic per size so it does not shimmer. */
function outline(x, y, w, h, r, seed) {
  let s = seed;
  const n = () => { s = (s * 16807) % 2147483647; return ((s / 2147483647) - 0.5) * 2.2; };
  if (shape === 'circle') {
    const cx = x + w / 2, cy = y + h / 2, rr = w / 2, steps = 28;
    let d = '';
    for (let i = 0; i <= steps; i++) {
      const a = (i / steps) * Math.PI * 2 + 0.2;
      const q = rr + (i === steps ? 0 : n());
      d += `${i ? 'L' : 'M'}${(cx + q * Math.cos(a)).toFixed(1)} ${(cy + q * Math.sin(a)).toFixed(1)}`;
    }
    return d + 'Z';
  }
  const l = x, t = y, rt = x + w, b = y + h;
  return `M${l + r + n()} ${t + n()}Q${(l + rt) / 2} ${t + n()} ${rt - r} ${t + n()}Q${rt + n()} ${t + n()} ${rt + n()} ${t + r}` +
    `Q${rt + n()} ${(t + b) / 2} ${rt + n()} ${b - r}Q${rt + n()} ${b + n()} ${rt - r} ${b + n()}` +
    `Q${(l + rt) / 2} ${b + n()} ${l + r} ${b + n()}Q${l + n()} ${b + n()} ${l + n()} ${b - r}` +
    `Q${l + n()} ${(t + b) / 2} ${l + n()} ${t + r}Q${l + n()} ${t + n()} ${l + r + 3} ${t + n()}`;
}

function layout() {
  const W = innerWidth, H = innerHeight;
  let w, h;
  if (shape === 'wide') { w = Math.min(W - 2 * MARGIN, (H - 2 * MARGIN) * 16 / 9); h = w * 9 / 16; }
  else { w = h = Math.min(W, H) - 2 * MARGIN; }
  box = { x: (W - w) / 2, y: (H - h) / 2, w, h };
  bub.className = 'bub ' + shape;
  Object.assign(bub.style, { width: `${w}px`, height: `${h}px` });
  const r = shape === 'circle' ? w / 2 : shape === 'square' ? w * 0.22 : 18;
  const ring = $('#ring');
  ring.setAttribute('width', W); ring.setAttribute('height', H);
  $('#ring1').setAttribute('d', outline(box.x + 1, box.y + 1, w - 2, h - 2, r, 7));
  $('#ring2').setAttribute('d', outline(box.x + 1, box.y + 1, w - 2, h - 2, r, 11));
  const live = $('#live');
  const k = shape === 'circle' ? 0.146 : 0.04;
  Object.assign(live.style, { left: `${box.x + w * (1 - k) - 14}px`, top: `${box.y + h * k}px` });
  const bar = $('#bar');
  bar.style.top = `${box.y + h - 48 - (shape === 'circle' ? h * 0.06 : 4)}px`;
  bar.style.transform = `translateX(-50%) scale(${Math.min(1, w / 230)})`;
  const grip = $('#grip');
  const g = shape === 'circle' ? 0.12 : 0.0;
  Object.assign(grip.style, { left: `${box.x + w * (1 - g) - 24}px`, top: `${box.y + h * (1 - g) - 24}px` });
  $('#shape').innerHTML = `<svg viewBox="0 0 24 24">${ICONS[shape]}</svg>`;
  $('#mirror').classList.toggle('on', mirror);
}
addEventListener('resize', () => { layout(); fitLater(); });

/** After a free resize, snap the window to the shape's aspect. */
let fitTimer = 0;
function fitLater() {
  clearTimeout(fitTimer);
  fitTimer = setTimeout(() => setSide(shape === 'wide' ? innerWidth - 2 * MARGIN : Math.min(innerWidth, innerHeight) - 2 * MARGIN), 350);
}
function setSide(side) {
  const s = Math.round(Math.max(110, Math.min(1200, side)));
  const w = s + 2 * MARGIN, h = (shape === 'wide' ? Math.round(s * 9 / 16) : s) + 2 * MARGIN;
  if (Math.abs(w - innerWidth) > 1 || Math.abs(h - innerHeight) > 1) ipc(`size:${w}:${h}`);
}
const side = () => (shape === 'wide' ? box.w : Math.min(box.w, box.h));

// ---------- interaction ----------

bub.addEventListener('mousedown', (e) => { if (e.button === 0 && e.detail === 1) ipc('drag'); });
bub.addEventListener('dblclick', () => setSide(side() < 300 ? 380 : 220));
addEventListener('wheel', (e) => { e.preventDefault(); setSide(side() * (e.deltaY < 0 ? 1.1 : 1 / 1.1)); }, { passive: false });
$('#grip').addEventListener('mousedown', (e) => { e.stopPropagation(); ipc('resize'); });
$('#bigger').onclick = () => setSide(side() * 1.2);
$('#smaller').onclick = () => setSide(side() / 1.2);
$('#close').onclick = () => ipc('close');
$('#mirror').onclick = () => { mirror = !mirror; localStorage.bubbleMirror = mirror ? '1' : '0'; layout(); };
$('#shape').onclick = () => {
  const s = side();
  shape = SHAPES[(SHAPES.indexOf(shape) + 1) % SHAPES.length];
  localStorage.bubbleShape = shape;
  layout();
  setSide(shape === 'wide' ? s * 1.5 : shape === 'circle' ? s / 1.5 : s);
};
addEventListener('keydown', (e) => { if (e.key === 'Escape') ipc('close'); });

// ---------- drawing ----------

let last = performance.now();
function draw(now) {
  requestAnimationFrame(draw);
  const dpr = Math.min(2, devicePixelRatio || 1);
  const W = Math.max(1, Math.round(box.w * dpr)), H = Math.max(1, Math.round(box.h * dpr));
  if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
  shown = easeVp(shown, clampVp(state), Math.min(0.1, (now - last) / 1000));
  last = now;
  const f = video.frame;
  const fresh = f && now - video.lastAt < 2000;
  const o = orientationOf(state);
  drawView(ctx, fresh ? f : null, f && f.displayWidth, f && f.displayHeight, shown, { ...o, mirror: o.mirror !== mirror }, W, H, false);
  $('#wait').hidden = !!fresh;
  $('#live').hidden = !(fresh && streaming);
}

layout();
fitLater();
requestAnimationFrame(draw);
