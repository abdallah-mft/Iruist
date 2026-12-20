// Shared by desk.js and bubble.js: connection, ePTZ math, drawing, control panel.

import { t as tr, LANGS, setLang } from '/i18n.js';

/** Set by the app on the page's <html>: a few labels differ on Linux. */
const linux = document.documentElement.dataset.os === 'linux';

export const MAX_ZOOM = 8;

// ---------- connection ----------

/** Auto-reconnecting WebSocket with server clock sync. */
export function connect(role, { onText, onBin, onOpen, onClose, query = '' }) {
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  // `query` may be a function: re-read on every reconnect (pairing adds a token or code).
  const url = () => `${proto}://${location.host}/ws?role=${role}${typeof query === 'function' ? query() : query}`;
  const conn = { ws: null, offsetUs: null, rttMs: null, samples: [] };
  let backoff = 300;
  let pingTimer = null;

  function open() {
    const ws = new WebSocket(url());
    ws.binaryType = 'arraybuffer';
    conn.ws = ws;
    ws.onopen = () => {
      backoff = 300;
      conn.samples = [];
      ping();
      clearInterval(pingTimer);
      pingTimer = setInterval(ping, 2000);
      onOpen && onOpen();
    };
    ws.onmessage = (e) => {
      if (typeof e.data === 'string') {
        let m;
        try { m = JSON.parse(e.data); } catch { return; }
        if (m.t === 'pong') return onPong(m);
        onText && onText(m);
      } else {
        onBin && onBin(e.data);
      }
    };
    ws.onclose = () => {
      clearInterval(pingTimer);
      onClose && onClose();
      if (conn.stopped) return;
      setTimeout(open, backoff);
      backoff = Math.min(backoff * 2, 3000);
    };
    ws.onerror = () => ws.close();
  }

  function ping() { conn.send({ t: 'ping', c: performance.now() * 1000 }); }

  function onPong(m) {
    const c1 = performance.now() * 1000;
    const rtt = c1 - m.c;
    conn.samples.push({ rtt, off: m.s - (m.c + rtt / 2) });
    if (conn.samples.length > 8) conn.samples.shift();
    const best = conn.samples.reduce((a, b) => (b.rtt < a.rtt ? b : a));
    conn.offsetUs = best.off;
    conn.rttMs = rtt / 1000;
  }

  /** Close for good (no reconnect). */
  conn.stop = () => { conn.stopped = true; if (conn.ws) conn.ws.close(); };
  conn.isOpen = () => conn.ws && conn.ws.readyState === 1;
  conn.send = (obj) => { if (conn.isOpen()) conn.ws.send(JSON.stringify(obj)); };
  conn.sendBin = (buf) => { if (conn.isOpen()) conn.ws.send(buf); };
  conn.buffered = () => (conn.ws ? conn.ws.bufferedAmount : 0);
  /** Local performance clock (us) -> server clock (us). 0 when unknown. */
  conn.serverUs = (perfUs) => (conn.offsetUs == null ? 0 : Math.max(0, Math.round(perfUs + conn.offsetUs)));
  open();
  return conn;
}

// ---------- color looks (same math as crates/desktop/src/effects.rs) ----------

const LOOKS = {
  warm: [1.05, [1.07, 1.0, 0.88], (x) => x],
  cool: [1.0, [0.92, 1.0, 1.08], (x) => x],
  mono: [0, [1, 1, 1], sCurve(0.25)],
  film: [0.82, [1.04, 1.0, 0.93], (x) => 0.05 + 0.9 * sCurve(0.3)(x)],
  vivid: [1.35, [1, 1, 1], sCurve(0.15)],
};
function sCurve(k) { return (x) => x + k * (x * x * (3 - 2 * x) - x); }

/** Canvas filter for the preview so it matches the virtual camera ('none' when off). */
export function lookFilter(look) {
  const l = LOOKS[look];
  if (!l) return 'none';
  const id = 'look-' + look;
  if (!document.getElementById(id)) {
    const [sat, gain, curve] = l;
    const W = [0.2126, 0.7152, 0.0722];
    const rows = [0, 1, 2].map((c) => [0, 1, 2].map((j) => gain[c] * ((1 - sat) * W[j] + sat * (c === j ? 1 : 0))).concat([0, 0]).join(' '));
    const table = Array.from({ length: 17 }, (_, i) => Math.min(1, Math.max(0, curve(i / 16))).toFixed(4)).join(' ');
    const ns = 'http://www.w3.org/2000/svg';
    let svg = document.getElementById('looks');
    if (!svg) {
      svg = document.createElementNS(ns, 'svg');
      svg.id = 'looks';
      svg.setAttribute('width', '0'); svg.setAttribute('height', '0');
      svg.style.position = 'absolute';
      document.body.append(svg);
    }
    const f = document.createElementNS(ns, 'filter');
    f.id = id;
    f.setAttribute('color-interpolation-filters', 'sRGB');
    f.innerHTML = `<feColorMatrix type="matrix" values="${rows.join(' ')} 0 0 0 1 0"/><feComponentTransfer>${['R', 'G', 'B'].map((c) => `<feFunc${c} type="table" tableValues="${table}"/>`).join('')}</feComponentTransfer>`;
    svg.append(f);
  }
  return `url(#${id})`;
}

/** A picture file as the background message: tag 9, width, height, BGR (cover-fit to 1280x720). */
export async function backgroundMessage(file) {
  const W = 1280, H = 720;
  const bmp = await createImageBitmap(file);
  const c = document.createElement('canvas');
  c.width = W; c.height = H;
  const ctx = c.getContext('2d');
  const k = Math.max(W / bmp.width, H / bmp.height);
  ctx.drawImage(bmp, (W - bmp.width * k) / 2, (H - bmp.height * k) / 2, bmp.width * k, bmp.height * k);
  const rgba = ctx.getImageData(0, 0, W, H).data;
  const out = new Uint8Array(9 + W * H * 3);
  out[0] = 9;
  new DataView(out.buffer).setUint32(1, W, true);
  new DataView(out.buffer).setUint32(5, H, true);
  for (let i = 0, o = 9; i < rgba.length; i += 4, o += 3) {
    out[o] = rgba[i + 2]; out[o + 1] = rgba[i + 1]; out[o + 2] = rgba[i];
  }
  return out.buffer;
}

// ---------- ePTZ (port of crates/eptz) ----------

export function clampVp(v) {
  const ez = Math.min(MAX_ZOOM, Math.max(1, Number.isFinite(v.ez) ? v.ez : 1));
  const half = 0.5 / ez;
  const c = (x) => (Number.isFinite(x) ? Math.min(1 - half, Math.max(half, x)) : 0.5);
  return { ez, cx: c(v.cx), cy: c(v.cy) };
}

/** Output-space vector -> source-space vector (undo flip, mirror, rotation). */
export function toSource(o, x, y) {
  if (o.flip) y = -y;
  if (o.mirror) x = -x;
  switch (((o.rot % 360) + 360) % 360) {
    case 90: return [y, -x];
    case 180: return [-x, -y];
    case 270: return [-y, x];
    default: return [x, y];
  }
}

/** Drag by (dx, dy) pixels on a w x h view. Content follows the finger. */
export function dragVp(v, dx, dy, w, h, o) {
  const [sx, sy] = toSource(o, dx / w, dy / h);
  const c = clampVp(v);
  return clampVp({ ez: c.ez, cx: c.cx - sx / c.ez, cy: c.cy - sy / c.ez });
}

/** Zoom by `f` keeping the point under (ax, ay) (view fractions) fixed. */
export function zoomAt(v, f, ax, ay, o) {
  const c = clampVp(v);
  const [ox, oy] = toSource(o, ax - 0.5, ay - 0.5);
  const px = c.cx + ox / c.ez, py = c.cy + oy / c.ez;
  const z = Math.min(MAX_ZOOM, Math.max(1, c.ez * f));
  return clampVp({ ez: z, cx: px - ox / z, cy: py - oy / z });
}

/** Ease displayed viewport toward target (critically-damped-ish lerp). */
export function easeVp(cur, target, dt) {
  const a = 1 - Math.exp(-dt / 0.06);
  const lz = Math.log(cur.ez) + (Math.log(target.ez) - Math.log(cur.ez)) * a;
  return clampVp({ ez: Math.exp(lz), cx: cur.cx + (target.cx - cur.cx) * a, cy: cur.cy + (target.cy - cur.cy) * a });
}

/** Draw `src` with crop -> rotate -> mirror -> flip, filling W x H. */
// WebKitGTK (Linux) ignores the source rectangle when drawing a VideoFrame and always draws
// the whole picture, so zoom showed "2.0x" over an unzoomed preview. There, copy the frame to
// a canvas first (one full-size blit) and crop from that. Chromium (WebView2) crops directly.
const cropBroken = !/Chrome\//.test(navigator.userAgent);
let cropCanvas = null;
function cropSource(src, sw, sh, cropping) {
  if (!cropping || !cropBroken || typeof VideoFrame === 'undefined' || !(src instanceof VideoFrame)) return src;
  if (!cropCanvas) cropCanvas = document.createElement('canvas');
  if (cropCanvas.width !== sw || cropCanvas.height !== sh) { cropCanvas.width = sw; cropCanvas.height = sh; }
  cropCanvas.getContext('2d', { alpha: false }).drawImage(src, 0, 0, sw, sh);
  return cropCanvas;
}

export function drawView(ctx, src, sw, sh, vp, o, W, H, grid) {
  ctx.fillStyle = '#000';
  ctx.fillRect(0, 0, W, H);
  if (!src || !sw || !sh) return;
  const v = clampVp(vp);
  const cw = sw / v.ez, ch = sh / v.ez;
  const sx = v.cx * sw - cw / 2, sy = v.cy * sh - ch / 2;
  const swap = (((o.rot % 360) + 360) % 360) % 180 !== 0;
  const ax = swap ? ch : cw, ay = swap ? cw : ch;
  const k = Math.min(ax / W, ay / H);
  ctx.save();
  ctx.translate(W / 2, H / 2);
  ctx.scale(o.mirror ? -1 : 1, o.flip ? -1 : 1);
  ctx.rotate((o.rot * Math.PI) / 180);
  ctx.drawImage(cropSource(src, sw, sh, cw < sw || ch < sh), sx, sy, cw, ch, -cw / k / 2, -ch / k / 2, cw / k, ch / k);
  ctx.restore();
  if (grid) {
    ctx.strokeStyle = 'rgba(255,255,255,0.35)';
    ctx.lineWidth = Math.max(1, W / 960);
    ctx.beginPath();
    for (const f of [1 / 3, 2 / 3]) {
      ctx.moveTo(W * f, 0); ctx.lineTo(W * f, H);
      ctx.moveTo(0, H * f); ctx.lineTo(W, H * f);
    }
    ctx.stroke();
  }
}

/**
 * Inverse of drawView: a point on the view (px, from top-left of a W x H view) to frame
 * coordinates (0..1 of the source picture). Used for tap-to-focus.
 */
export function viewToFrame(px, py, W, H, sw, sh, vp, o) {
  const v = clampVp(vp);
  const cw = sw / v.ez, ch = sh / v.ez;
  const sx = v.cx * sw - cw / 2, sy = v.cy * sh - ch / 2;
  const swap = (((o.rot % 360) + 360) % 360) % 180 !== 0;
  const k = Math.min((swap ? ch : cw) / W, (swap ? cw : ch) / H);
  let dx = (px - W / 2) * (o.mirror ? -1 : 1), dy = (py - H / 2) * (o.flip ? -1 : 1);
  const a = (-o.rot * Math.PI) / 180;
  const x = dx * Math.cos(a) - dy * Math.sin(a), y = dx * Math.sin(a) + dy * Math.cos(a);
  return { x: (sx + cw / 2 + x * k) / sw, y: (sy + ch / 2 + y * k) / sh };
}

export const orientationOf = (s) => ({ rot: s.rot | 0, mirror: !!s.mirror, flip: !!s.flip });

/** Pointer gestures on an element: 1-finger/mouse drag pans, pinch/wheel zooms, double-tap recenters. */
export function attachGestures(el, getState, set) {
  const pts = new Map();
  let pinch = null;
  let lastTap = 0;
  let pending = null;
  const flush = () => { if (pending) { set(pending); pending = null; } };
  const queue = (vp) => { const first = !pending; pending = vp; if (first) requestAnimationFrame(flush); };
  const cur = () => {
    const s = getState();
    return pending ? { ...pending } : { ez: s.ez, cx: s.cx, cy: s.cy };
  };

  el.addEventListener('pointerdown', (e) => {
    el.setPointerCapture(e.pointerId);
    pts.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pts.size === 2) {
      const [a, b] = [...pts.values()];
      pinch = { d: Math.hypot(a.x - b.x, a.y - b.y) };
    }
    const now = performance.now();
    if (pts.size === 1 && now - lastTap < 300) queue({ ez: 1, cx: 0.5, cy: 0.5 });
    lastTap = now;
  });
  el.addEventListener('pointermove', (e) => {
    const p = pts.get(e.pointerId);
    if (!p) return;
    const r = el.getBoundingClientRect();
    const o = orientationOf(getState());
    if (pts.size === 1) {
      queue(dragVp(cur(), e.clientX - p.x, e.clientY - p.y, r.width, r.height, o));
    }
    p.x = e.clientX; p.y = e.clientY;
    if (pts.size === 2 && pinch) {
      const [a, b] = [...pts.values()];
      const d = Math.hypot(a.x - b.x, a.y - b.y);
      const mx = ((a.x + b.x) / 2 - r.left) / r.width, my = ((a.y + b.y) / 2 - r.top) / r.height;
      if (pinch.d > 0) queue(zoomAt(cur(), d / pinch.d, mx, my, o));
      pinch.d = d;
    }
  });
  const up = (e) => { pts.delete(e.pointerId); if (pts.size < 2) pinch = null; };
  el.addEventListener('pointerup', up);
  el.addEventListener('pointercancel', up);
  el.addEventListener('wheel', (e) => {
    e.preventDefault();
    const r = el.getBoundingClientRect();
    queue(zoomAt(cur(), Math.exp(-e.deltaY * 0.0015), (e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height, orientationOf(getState())));
  }, { passive: false });
}

// ---------- icons (lucide geometry, 24 grid) ----------

const ICON_PATHS = {
  crosshair: '<circle cx="12" cy="12" r="9"/><path d="M12 3v4M12 17v4M3 12h4M17 12h4"/>',
  lens: '<path d="M4 8h3l2-3h6l2 3h3v11H4z"/><circle cx="12" cy="13" r="3.5"/>',
  switch: '<path d="M4 9h13l-3-3M20 15H7l3 3"/>',
  torch: '<path d="M8 3h8v4l-2 3v11h-4V10L8 7z"/><path d="M12 14v2"/>',
  moon: '<path d="M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z"/>',
  sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>',
  bubble: '<circle cx="11" cy="13" r="7"/><circle cx="18.5" cy="5.5" r="2.5"/>',
  sliders: '<path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M20 18h0"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="18" cy="18" r="2"/>',
  x: '<path d="M6 6l12 12M18 6 6 18"/>',
  folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  reset: '<path d="M4 12a8 8 0 1 0 2.4-5.7"/><path d="M4 4v4h4"/>',
  bug: '<rect x="7.5" y="7.5" width="9" height="12" rx="4.5"/><path d="M9.5 7.5a2.5 2.5 0 0 1 5 0"/><path d="M4 12h3.5M16.5 12H20M5 7.5l2.5 2M19 7.5l-2.5 2M5 18l2.5-2M19 18l-2.5-2"/>',
  download: '<path d="M12 4v11"/><path d="m7 10 5 5 5-5"/><path d="M4.5 19.5h15"/>',
  pip: '<rect x="2.5" y="4.5" width="19" height="15" rx="2.5"/><circle cx="16" cy="14.5" r="3"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  image: '<rect x="3" y="4" width="18" height="16" rx="2.5"/><circle cx="9" cy="10" r="1.8"/><path d="m21 16-4.5-4.5L7 20"/>',
  mark: '<rect x="3" y="3" width="18" height="18" rx="4.5"/><circle cx="11" cy="13" r="4"/><circle cx="17.5" cy="6.5" r="0.6" fill="currentColor"/>',
};
export function icon(name) {
  const t = document.createElement('template');
  t.innerHTML = `<svg class="i" viewBox="0 0 24 24" aria-hidden="true">${ICON_PATHS[name] || ''}</svg>`;
  return t.content.firstChild;
}

// ---------- control panel ----------

const WB_PRESETS = [
  ['auto', 'Auto'], ['2800', 'Tungsten'], ['4000', 'Fluorescent'],
  ['5500', 'Daylight'], ['6500', 'Cloudy'], ['7500', 'Shade'], ['manual', 'Custom'],
];

const TEXT_ATTRS = new Set(['title', 'aria-label', 'alt', 'placeholder']);

export function h(tag, attrs = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'class') el.className = v;
    else if (v !== undefined && v !== null && v !== false) el.setAttribute(k, v === true ? '' : TEXT_ATTRS.has(k) ? tr(v) : v);
  }
  // Text children are interface text: shown in the chosen language.
  for (const k of kids.flat()) if (k != null) el.append(typeof k === 'string' ? tr(k) : k);
  return el;
}

const fmtShutter = (v) => { if (!(v > 0)) return tr('Auto'); const s = v * 1e-4; return s >= 0.5 ? `${s.toFixed(1)}s` : `1/${Math.round(1 / s)}`; };
const fill = (input) => {
  const min = +input.min, max = +input.max;
  input.style.setProperty('--p', `${max > min ? ((+input.value - min) / (max - min)) * 100 : 0}%`);
};

/**
 * Build the settings panel. `send(patch)` applies a change.
 * Returns update(state, caps) to refresh values without stealing an active drag.
 */
export function buildPanel(root, send, { role, raw = () => {}, rawBin = () => {} }) {
  let state = {}, caps = null, capsKey = '', outputs = [], autostart = false;
  let pair = { code: '', required: true, count: 0 };
  const pairCode = h('b', { class: 'paircode' }, '');
  const forgetBtn = h('button', { type: 'button', class: 'btn ghost', title: 'Every phone has to enter a code again on Wi-Fi', onclick: () => { if (confirm(tr('Forget all paired phones? They will need the code again on Wi-Fi.'))) raw({ t: 'forgetPhones' }); } }, icon('x'), 'Forget paired phones');
  const verText = h('span', { class: 'ver' }, '');
  const checkBtn = h('button', { type: 'button', class: 'btn ghost', title: 'Ask GitHub for a newer version now', onclick: () => raw({ t: 'checkUpdate' }) }, icon('download'), 'Check for updates');
  function showVersion(v, check, upd) {
    const said = { checking: 'checking...', current: 'up to date', offline: 'could not reach GitHub', newer: upd ? `${upd.version} is out` : '' }[check] || '';
    verText.textContent = v ? `Iruist ${v}${said ? ' · ' + said : ''}` : '';
    checkBtn.disabled = check === 'checking';
  }
  function showPair() {
    pairCode.textContent = pair.required ? (pair.code || '').replace(/(\d{3})(\d{3})/, '$1 $2') : 'Off';
    forgetBtn.lastChild.textContent = `Forget paired phones (${pair.count || 0})`;
    forgetBtn.disabled = !pair.count;
  }
  const live = new Map();
  let dragging = null;
  const pendingSend = new Map();
  const sendThrottled = (k, v) => {
    const first = !pendingSend.has(k);
    pendingSend.set(k, v);
    if (first) setTimeout(() => { send({ [k]: pendingSend.get(k) }); pendingSend.delete(k); }, 33);
  };

  function slider(key, label, min, max, step, fmt = (v) => v, opts = {}) {
    const log = opts.log && min > 0;
    const toPos = (v) => (log ? Math.log(v) : v);
    const fromPos = (p) => (log ? Math.exp(p) : p);
    const val = h('span', { class: 'val' });
    const input = h('input', { type: 'range', min: toPos(min), max: toPos(max), step: log ? 'any' : step, 'aria-label': label });
    const read = () => { let v = fromPos(+input.value); if (!log && step >= 1) v = Math.round(v); if (log && step >= 1) v = Math.round(v); return v; };
    const end = () => { if (dragging === key) dragging = null; };
    input.addEventListener('pointerdown', () => (dragging = key));
    input.addEventListener('pointerup', end);
    input.addEventListener('pointercancel', end);
    input.addEventListener('input', () => { const v = read(); val.textContent = fmt(v); fill(input); sendThrottled(key, v); });
    input.addEventListener('change', () => { end(); send({ [key]: read() }); });
    live.set(key, {
      set: (v) => {
        if (dragging === key || v == null || !Number.isFinite(+v)) return;
        input.value = toPos(Math.min(max, Math.max(min, +v)));
        val.textContent = fmt(+v);
        fill(input);
      },
      enable: (on) => (input.disabled = !on),
    });
    return h('label', { class: 'row' }, h('span', { class: 'lbl' }, label), input, val);
  }

  /** A switch row. `sub` is an optional one-line explanation under the label. */
  function toggle(id, label, onChange, sub) {
    const input = h('input', { type: 'checkbox', class: 'switch', role: 'switch', 'aria-label': label });
    input.addEventListener('change', () => (onChange ? onChange(input.checked) : send({ [id]: input.checked })));
    live.set(id + '#t', { set: (v) => (input.checked = !!v) });
    return h('label', { class: 'row toggle' }, h('span', { class: 'lbl' }, label, sub ? h('small', {}, sub) : ''), input);
  }

  function select(id, label, options, onChange) {
    const sel = h('select', { 'aria-label': label }, options.map(([v, t]) => h('option', { value: v }, t)));
    sel.addEventListener('change', () => (onChange ? onChange(sel.value) : send({ [id]: sel.value })));
    live.set(id + '#s', { set: (v) => { if (v != null && [...sel.options].some((o) => o.value === String(v))) sel.value = String(v); } });
    return h('label', { class: 'row' }, h('span', { class: 'lbl' }, label), sel);
  }

  function segmented(id, label, options, onPick) {
    const btns = options.map(([v, t]) => h('button', { type: 'button', onclick: () => onPick(v) }, t));
    live.set(id + '#g', { set: (cur) => btns.forEach((b, i) => b.classList.toggle('on', String(options[i][0]) === String(cur))) });
    return h('div', { class: 'row' }, h('span', { class: 'lbl' }, label), h('div', { class: 'seg' }, btns));
  }

  function langPicker() {
    const sel = h('select', { 'aria-label': 'Language', onchange: () => setLang(sel.value) },
      h('option', { value: 'auto' }, 'System language'), LANGS.map(([c, n]) => { const o = document.createElement('option'); o.value = c; o.textContent = n; return o; }));
    sel.value = localStorage.lang || 'auto';
    return h('label', { class: 'row' }, h('span', { class: 'lbl' }, 'Language'), sel);
  }

  const group = (title, ...rows) => h('section', { class: 'group' }, h('h3', {}, title), ...rows);

  function render() {
    root.replaceChildren();
    const t = (caps && caps.track) || {};
    const devices = (caps && caps.devices) || [];
    const modes = (caps && caps.modes) || [];

    // Profiles: one click sets several camera settings at once.
    const PROFILE_KEYS = ['width', 'height', 'fps', 'bitrate', 'ev', 'iso', 'shutter', 'focus', 'wb', 'kelvin', 'flicker', 'ois', 'eis', 'nr', 'sharp', 'fpsLock', 'abr', 'autoframe'];
    const pickMode = (maxH, fps) => modes.filter((m) => m.h <= maxH && m.fps === fps).sort((a, b) => b.h - a.h)[0];
    const best = (fps) => modes.filter((m) => m.fps === fps).sort((a, b) => b.h - a.h)[0];
    const has = (list, v) => Array.isArray(list) && list.includes(v);
    const builtIn = [];
    if (modes.length) {
      const maxBr = (caps && caps.maxBitrate) || 40000;
      const m1080 = pickMode(1080, 30) || modes[0];
      const meeting = { width: m1080.w, height: m1080.h, fps: m1080.fps, bitrate: Math.min(maxBr, 8000), fpsLock: true, iso: 0, shutter: 0 };
      if (has(t.noiseReduction, 'fast')) meeting.nr = 'fast';
      if (t.faces) meeting.autoframe = true;
      const top = best(60) || best(30) || modes[0];
      const recording = { width: top.w, height: top.h, fps: top.fps, fpsLock: true, autoframe: false, iso: 0, shutter: 0,
        bitrate: Math.min(maxBr, top.w >= 3840 ? 50000 : top.w >= 2560 ? 30000 : top.fps > 30 ? 20000 : 14000) };
      if (has(t.noiseReduction, 'hq')) recording.nr = 'hq';
      if (has(t.edge, 'hq')) recording.sharp = 'hq';
      const low = { width: m1080.w, height: m1080.h, fps: 30, fpsLock: false, iso: 0, shutter: 0, bitrate: Math.min(maxBr, 10000) };
      if (has(t.noiseReduction, 'hq')) low.nr = 'hq';
      builtIn.push(['Meeting', meeting], ['Recording', recording], ['Low light', low]);
    }
    const plist = h('div', { class: 'presets' });
    live.set('profiles#p', {
      set: (items) => {
        plist.replaceChildren(
          ...builtIn.map(([name, p]) => h('span', { class: 'preset' }, h('button', { type: 'button', title: `Apply ${name}`, onclick: () => send(p) }, name))),
          ...(items || []).map((p, i) => h('span', { class: 'preset' },
            h('button', { type: 'button', title: `Apply ${p.name}`, onclick: () => send(p.v) }, p.name),
            h('button', { type: 'button', class: 'x', title: tr('Delete {0}', p.name), onclick: () => send({ profiles: (state.profiles || []).filter((_, j) => j !== i) }) }, icon('x')))));
      },
    });
    const pname = h('input', { type: 'text', maxlength: 24, placeholder: 'Profile name', 'aria-label': 'Profile name' });
    const psave = () => {
      const list = state.profiles || [];
      if (list.length >= 12) return;
      const v = {};
      for (const k of PROFILE_KEYS) if (k in state) v[k] = state[k];
      send({ profiles: [...list, { name: (pname.value.trim() || `Profile ${list.length + 1}`).slice(0, 24), v }] });
      pname.value = '';
    };
    pname.addEventListener('keydown', (e) => { if (e.key === 'Enter') psave(); });
    root.append(group('Profiles', plist,
      h('div', { class: 'preset-new' }, pname, h('button', { type: 'button', class: 'btn', onclick: psave }, icon('plus'), 'Save current')),
      h('div', { class: 'row btns' }, h('button', {
        type: 'button', class: 'btn ghost', title: 'Exposure, focus, white balance, image, framing and orientation back to automatic',
        onclick: () => { if (confirm(tr('Reset exposure, focus, white balance, image and framing to automatic?'))) send({ reset: true }); },
      }, icon('reset'), 'Reset picture settings')),
      h('p', { class: 'hint' }, 'Settings are also remembered for each phone')));

    // Lens
    const cam = [];
    if (devices.length > 1) cam.push(select('deviceId', 'Lens', devices.map((d) => [d.id, d.label])));
    if (t.zoom) cam.push(slider('zoom', 'Optical zoom', t.zoom.min, t.zoom.max, t.zoom.step || 0.1, (v) => (+v).toFixed(1) + 'x'));
    if (t.torch) cam.push(toggle('torch', 'Flashlight'));
    if (cam.length) root.append(group('Lens', ...cam));

    // Framing (ePTZ)
    const list = h('div', { class: 'presets' });
    live.set('presets#p', {
      set: (items) => {
        list.replaceChildren(...(items || []).map((p, i) =>
          h('span', { class: 'preset' },
            h('button', { type: 'button', title: `Go to ${p.name}`, onclick: () => send({ ez: p.ez, cx: p.cx, cy: p.cy, ...(p.deviceId && p.deviceId !== state.deviceId ? { deviceId: p.deviceId } : {}) }) }, p.name),
            h('button', { type: 'button', class: 'x', title: tr('Delete {0}', p.name), onclick: () => send({ presets: (state.presets || []).filter((_, j) => j !== i) }) }, icon('x')))));
      },
    });
    const nameInput = h('input', { type: 'text', maxlength: 24, placeholder: 'Preset name', 'aria-label': 'Preset name' });
    const save = () => {
      const presets = state.presets || [];
      if (presets.length >= 16) return;
      const name = (nameInput.value.trim() || `Shot ${presets.length + 1}`).slice(0, 24);
      send({ presets: [...presets, { name, ez: state.ez, cx: state.cx, cy: state.cy, deviceId: state.deviceId }] });
      nameInput.value = '';
    };
    nameInput.addEventListener('keydown', (e) => { if (e.key === 'Enter') save(); });
    root.append(group('Framing',
      slider('ez', 'Zoom', 1, MAX_ZOOM, 0.01, (v) => (+v).toFixed(1) + 'x', { log: true }),
      // The desk has Recenter under the preview already.
      ...(role === 'phone' ? [h('div', { class: 'row btns' }, h('button', { type: 'button', class: 'btn', onclick: () => send({ ez: 1, cx: 0.5, cy: 0.5 }) }, icon('crosshair'), 'Recenter'))] : []),
      ...(t.faces ? [toggle('autoframe', 'Auto-framing', null, 'Keeps your face in the shot')] : []),
      list,
      h('div', { class: 'preset-new' }, nameInput, h('button', { type: 'button', class: 'btn', onclick: save }, icon('plus'), 'Save shot')),
      h('p', { class: 'hint' }, role === 'phone' ? 'Drag to pan, pinch to zoom, double-tap to recenter' : 'Drag to pan, scroll to zoom, double-click to recenter, click to focus')));

    // Exposure
    const ex = [];
    if (t.exposureCompensation) {
      const c = t.exposureCompensation;
      ex.push(slider('ev', 'Exposure', c.min, c.max, c.step || 0.1, (v) => (v > 0 ? '+' : '') + (+v).toFixed(1)));
    }
    if (t.exposureMode && t.exposureMode.includes('manual')) ex.push(toggle('aeLock', 'Lock exposure'));
    if (t.iso) {
      ex.push(toggle('iso', 'Auto ISO', (on) => send({ iso: on ? 0 : Math.round(Math.sqrt(t.iso.min * t.iso.max)) })));
      ex.push(slider('iso', 'ISO', Math.max(1, t.iso.min), t.iso.max, 1, (v) => (v > 0 ? Math.round(v) : tr('Auto')), { log: true }));
    }
    if (t.exposureTime) {
      ex.push(toggle('shutter', 'Auto shutter', (on) => send({ shutter: on ? 0 : Math.min(t.exposureTime.max, 333) })));
      ex.push(slider('shutter', 'Shutter', Math.max(t.exposureTime.min, 1), t.exposureTime.max, 1, fmtShutter, { log: true }));
    }
    if (ex.length) root.append(group('Exposure', ...ex));

    // Focus
    if (t.focusMode && t.focusMode.includes('manual') && t.focusDistance) {
      const fd = t.focusDistance;
      root.append(group('Focus',
        toggle('focus', 'Autofocus', (on) => send({ focus: on ? 'auto' : 'manual', focusDistance: state.focusDistance ?? fd.min })),
        slider('focusDistance', 'Distance', fd.min, fd.max, fd.step || 0.01, (v) => (+v).toFixed(2) + (fd.unit || ''))));
    }

    // White balance
    if (t.whiteBalanceMode && t.colorTemperature) {
      const ct = t.colorTemperature;
      root.append(group('White balance',
        select('wb', 'Mode', WB_PRESETS, (v) => {
          if (v === 'auto') send({ wb: 'auto' });
          else if (v === 'manual') send({ wb: 'manual' });
          else send({ wb: 'manual', kelvin: +v });
        }),
        slider('kelvin', 'Temperature', ct.min, ct.max, ct.step || 50, (v) => Math.round(v) + 'K')));
    }

    // Image: flicker, stabilization, noise reduction, sharpness
    const NAMES = { auto: 'Auto', 50: '50 Hz (Europe, Africa, Asia)', 60: '60 Hz (Americas)', off: 'Off', fast: 'Fast', hq: 'High quality' };
    const im = [];
    if (t.antibanding) im.push(select('flicker', 'Anti-flicker', t.antibanding.map((v) => [v, NAMES[v] || v])));
    if (t.ois) im.push(toggle('ois', 'Optical stabilization'));
    if (t.eis) im.push(toggle('eis', 'Digital stabilization'));
    if (t.noiseReduction) im.push(select('nr', 'Noise reduction', t.noiseReduction.map((v) => [v, NAMES[v] || v])));
    if (t.edge) im.push(select('sharp', 'Sharpness', t.edge.map((v) => [v, NAMES[v] || v])));
    if (im.length) root.append(group('Image', ...im, t.eis ? h('p', { class: 'hint' }, 'Digital stabilization crops a little and adds a frame of delay') : ''));

    // Quality
    const q = [];
    if (modes.length) {
      q.push(select('mode', 'Resolution', modes.map((m) => [`${m.w}x${m.h}@${m.fps}`, `${m.h}p · ${m.fps} fps`]), (v) => {
        const [wh, fps] = v.split('@'); const [w, hh] = wh.split('x');
        send({ width: +w, height: +hh, fps: +fps });
      }));
    }
    q.push(slider('bitrate', 'Bitrate', 1000, (caps && caps.maxBitrate) || 40000, 500, (v) => (v / 1000).toFixed(1) + ' Mb'));
    if (caps && caps.native) {
      q.push(toggle('abr', 'Adapt to Wi-Fi', null, 'Lowers the bitrate when the link is weak'));
      q.push(toggle('fpsLock', 'Keep full frame rate', null, 'Turn off for a brighter picture in the dark'));
    }
    if (caps && caps.codecs && caps.codecs.length > 1) q.push(segmented('codec', 'Codec', caps.codecs.map((c) => [c, c.toUpperCase()]), (v) => send({ codec: v })));
    root.append(group('Quality', ...q));

    // Orientation
    root.append(group('Orientation',
      toggle('upright', 'Keep upright', null, 'Turns the picture with the phone, held sideways or standing up'),
      // A rotation chosen by hand stays: the phone stops turning the picture.
      segmented('rot', 'Rotate', [[0, '0°'], [90, '90°'], [180, '180°'], [270, '270°']], (v) => send({ rot: +v, upright: false })),
      toggle('mirror', 'Mirror'),
      toggle('flip', 'Flip vertical'),
      toggle('grid', 'Thirds grid')));

    if (role === 'desk') {
      const file = h('input', { type: 'file', accept: 'image/*', hidden: true });
      file.addEventListener('change', async () => {
        const f = file.files && file.files[0];
        file.value = '';
        if (!f) return;
        try { rawBin(await backgroundMessage(f)); } catch { alert(tr('That picture could not be opened.')); }
      });
      const rm = h('button', { type: 'button', class: 'btn ghost', onclick: () => rawBin(new Uint8Array([9]).buffer) }, icon('x'), 'Remove picture');
      live.set('bgImage#x', { set: (v) => (rm.hidden = !v) });
      root.append(group('Effects',
        select('look', 'Look', [['none', 'None'], ['warm', 'Warm'], ['cool', 'Cool'], ['mono', 'Black and white'], ['film', 'Film'], ['vivid', 'Vivid']]),
        segmented('bg', 'Background', [['off', 'Off'], ['blur', 'Blur'], ['image', 'Picture']], (v) => (v === 'image' && !state.bgImage ? file.click() : send({ bg: v }))),
        h('div', { class: 'row btns' }, h('button', { type: 'button', class: 'btn', onclick: () => file.click() }, icon('image'), 'Choose picture'), rm, file),
        h('p', { class: 'hint' }, 'The background shows in call apps, not in this preview. It runs on the graphics card when it can')));
    }

    root.append(group('Phone',
      toggle('mic', 'Microphone'),
      ...(caps && caps.native ? [toggle('noise', 'Voice cleanup', null, 'Removes echo and background noise')] : []),
      toggle('stealth', 'Black screen', null, 'Phone screen goes dark, camera keeps running')));

    // This PC: usable even with no phone connected.
    if (role === 'desk') {
      const g = group('This PC',
      ...(outputs.length ? [select('micOut', 'Mic plays into', [['', 'Auto (VB-Cable)'], ...outputs.map((o) => [o, o])])] : []),
      h('div', { class: 'row' }, h('span', { class: 'lbl' }, 'Pairing code'), pairCode),
      toggle('__pair', 'Ask new phones for the code', (on) => raw({ t: 'pairRequired', on }), 'On Wi-Fi only. USB is trusted. Keep this on in public places'),
      h('div', { class: 'row btns' }, forgetBtn),
      langPicker(),
      toggle('__autostart', linux ? 'Start when you log in' : 'Start with Windows', (on) => { try { window.ipc.postMessage(on ? 'autostart:on' : 'autostart:off'); } catch {} }, 'Waits in the tray until a phone connects'),
      h('div', { class: 'row' }, h('span', { class: 'lbl' }, 'Version'), verText),
      h('div', { class: 'row btns' }, checkBtn),
      h('div', { class: 'row btns' }, h('button', { type: 'button', class: 'btn', title: 'Open the folder with the app log, for bug reports', onclick: () => { try { window.ipc.postMessage('logs'); } catch {} } }, icon('folder'), 'Open logs'),
        h('button', { type: 'button', class: 'btn', title: 'Opens a GitHub issue with the version and the end of the log filled in. Addresses and names are masked, and you check it before sending', onclick: () => { try { window.ipc.postMessage('report'); } catch {} } }, icon('bug'), 'Report a problem')),
      ...(linux ? [] : [h('p', { class: 'hint' }, 'Call apps then use the matching input, e.g. "CABLE Output". No virtual cable? Get the free VB-Audio Cable from vb-audio.com')]),
      );
      g.classList.add('pc');
      root.append(g);
    }
  }

  function refresh() {
    const s = state;
    for (const [k, c] of live) {
      const [key, kind] = k.split('#');
      if (kind === 't') {
        if (key === 'iso') c.set(!s.iso);
        else if (key === 'shutter') c.set(!s.shutter);
        else if (key === 'focus') c.set(s.focus !== 'manual');
        else if (key === '__autostart') c.set(autostart);
        else if (key === '__pair') c.set(pair.required);
        else c.set(s[key]);
      } else if (kind === 's') {
        if (key === 'wb') c.set(s.wb === 'auto' ? 'auto' : (WB_PRESETS.some(([v]) => +v === s.kelvin) ? String(s.kelvin) : 'manual'));
        else if (key === 'mode') c.set(`${s.width}x${s.height}@${s.fps}`);
        else c.set(s[key]);
      } else if (kind === 'g') {
        c.set(s[key]);
      } else if (kind === 'p') {
        // Lists rebuild only when they change, not on every pan/zoom update.
        const j = JSON.stringify(s[key] || []);
        if (j !== c.last) { c.last = j; c.set(s[key]); }
      } else {
        c.set(s[key]);
        if (c.enable) {
          if (key === 'iso') c.enable(!!s.iso);
          if (key === 'shutter') c.enable(!!s.shutter);
          if (key === 'focusDistance') c.enable(s.focus === 'manual');
          if (key === 'kelvin') c.enable(s.wb === 'manual');
        }
      }
    }
  }

  return {
    /** Audio outputs on this PC, for the mic picker (desk only). */
    setAutostart(on) { autostart = !!on; refresh(); },
    /** Pairing state from `info`: code shown on the PC, required, paired count. */
    setPair(p) { if (p) { pair = p; showPair(); refresh(); } },
    /** App version and the result of the last update check (desk only). */
    setVersion(v, check, upd) { showVersion(v, check, upd); },
    setOutputs(list) {
      const next = Array.isArray(list) ? list : [];
      if (JSON.stringify(next) !== JSON.stringify(outputs)) { outputs = next; live.clear(); render(); refresh(); }
    },
    update(newState, newCaps) {
      if (newState) state = newState;
      if (newCaps !== undefined) {
        const key = JSON.stringify(newCaps);
        if (key !== capsKey) { caps = newCaps; capsKey = key; live.clear(); render(); }
      }
      if (!root.childElementCount) render();
      refresh();
    },
  };
}

/** Readout values in one format. */
export function readout(s) {
  const on = s && s.streaming;
  return {
    res: on && s.width ? `${s.width}×${s.height}` : '—',
    fps: on ? (s.fps || 0).toFixed(1) : '—',
    rate: on ? `${((s.kbps || 0) / 1000).toFixed(1)} Mb/s` : '—',
    lat: on && s.latency ? `${Math.round(s.latency)} ms` : '—',
    link: s && s.link ? s.link : '—',
  };
}

export function fmtStats(s) {
  if (!s || !s.streaming) return [];
  const r = readout(s);
  return [r.res, `${r.fps} fps`, r.rate, r.lat, r.link];
}


/**
 * WebCodecs H.264 receiver shared by the desk preview and the camera bubble.
 * Keeps only the newest frame, waits for keyframes after any gap, never builds latency.
 */
/**
 * Event-driven drawing: `draw(now)` runs on the next animation frame after `kick()`, and keeps
 * running only while it returns true (an easing view). No busy 60 fps loop when idle.
 * Also redraws ~2 s after the last kick, so "no video" overlays appear when frames stop.
 */
export function drawLoop(draw) {
  let raf = 0, stale = 0;
  const run = (now) => { raf = 0; if (draw(now)) kick(); };
  const kick = () => {
    if (!raf) raf = requestAnimationFrame(run);
    clearTimeout(stale);
    stale = setTimeout(() => { if (!raf) raf = requestAnimationFrame(run); }, 2100);
  };
  addEventListener('resize', kick);
  document.addEventListener('visibilitychange', kick);
  kick();
  return kick;
}

/**
 * Pause this page's video while it is hidden (minimized window), resume with a fresh decoder.
 * The app also calls window.__iruistHidden(bool) from the native side, since a minimized
 * WebView does not always report document.hidden.
 */
export function pauseWhenHidden(conn, video) {
  let nativeHidden = false, paused = false;
  const apply = () => {
    const hide = nativeHidden || document.hidden;
    if (hide === paused) return;
    paused = hide;
    conn.send({ t: 'video', on: !hide });
    if (!hide) video.reset();
  };
  document.addEventListener('visibilitychange', apply);
  window.__iruistHidden = (h) => { nativeHidden = !!h; apply(); };
  // After a reconnect the server starts with video on: restate a pause.
  return () => { if (paused) conn.send({ t: 'video', on: false }); };
}

/** NAL units of an Annex B access unit, start codes and trailing zero bytes cut off. */
function nalUnits(u) {
  const out = [];
  let start = -1;
  for (let i = 0; i + 2 < u.length; i++) {
    if (u[i] !== 0 || u[i + 1] !== 0) continue;
    const sc = u[i + 2] === 1 ? 3 : (u[i + 2] === 0 && i + 3 < u.length && u[i + 3] === 1 ? 4 : 0);
    if (!sc) continue;
    if (start >= 0) out.push(u.subarray(start, i));
    start = i + sc;
    i += sc - 1;
  }
  if (start >= 0) out.push(u.subarray(start));
  return out.map((n) => { let e = n.length; while (e > 0 && n[e - 1] === 0) e--; return n.subarray(0, e); }).filter((n) => n.length);
}

/** AVCDecoderConfigurationRecord (avcC) for one SPS and one PPS. */
function avcC(sps, pps) {
  const d = new Uint8Array(11 + sps.length + pps.length);
  d.set([1, sps[1], sps[2], sps[3], 0xff, 0xe1, sps.length >> 8, sps.length & 255]);
  d.set(sps, 8);
  const o = 8 + sps.length;
  d.set([1, pps.length >> 8, pps.length & 255], o);
  d.set(pps, o + 3);
  return d;
}

/** NAL units with 4-byte big-endian lengths, as AVC wants; SPS, PPS and AUD stay in avcC. */
function lengthPrefixed(units) {
  const keep = units.filter((n) => { const t = n[0] & 31; return t !== 7 && t !== 8 && t !== 9; });
  const out = new Uint8Array(keep.reduce((a, n) => a + 4 + n.length, 0));
  const dv = new DataView(out.buffer);
  let o = 0;
  for (const n of keep) { dv.setUint32(o, n.length); out.set(n, o + 4); o += 4 + n.length; }
  return out;
}

const sameBytes = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);

/** `onFrame` runs for every decoded frame (pages redraw only then). */
export function createVideo(conn, onFrame) {
  // `hw`: ask for the GPU decoder. Dropped for good when the engine has none and says so
  // (WebKitGTK without a hardware decoder rejects the hint instead of ignoring it).
  let codec = null, decoder = null, waitingKey = true, frame = null, lastAt = 0, hw = true;
  // WebKitGTK (Linux) decodes H.264 without a `description` as AVC, not Annex B as the spec
  // says, and GStreamer refuses it ("H.264 AVC caps, but no codec_data"): a black preview.
  // There, give it an avcC built from the keyframe's SPS/PPS and length-prefixed NAL units.
  // Chromium (WebView2) takes Annex B as sent.
  const avcMode = () => /^avc1\./.test(codec || '') && !/Chrome\//.test(navigator.userAgent);
  let desc = null; // the avcC the decoder runs with, in AVC mode
  function reset() {
    if (decoder && decoder.state !== 'closed') { try { decoder.close(); } catch {} }
    decoder = null;
    waitingKey = true;
    desc = null;
    if (!codec || !('VideoDecoder' in window)) return;
    // AVC mode configures on the first keyframe, once its SPS/PPS are known.
    if (avcMode()) { conn.send({ t: 'kf' }); return; }
    configure(undefined);
  }
  /** Start a decoder; `description` (avcC) switches it to length-prefixed AVC input. */
  function configure(description) {
    if (decoder && decoder.state !== 'closed') { try { decoder.close(); } catch {} }
    decoder = null;
    const dec = new VideoDecoder({
      output: (f) => { if (frame) frame.close(); frame = f; lastAt = performance.now(); onFrame && onFrame(); },
      error: (e) => {
        if (decoder !== dec) return;
        if (hw && e && e.name === 'NotSupportedError') hw = false;
        setTimeout(() => { if (decoder === dec) { reset(); conn.send({ t: 'kf' }); } }, 100);
      },
    });
    const base = { codec, optimizeForLatency: true, ...(description ? { description } : {}) };
    try {
      dec.configure({ ...base, ...(hw ? { hardwareAcceleration: 'prefer-hardware' } : {}) });
    } catch {
      try { dec.configure(base); } catch { return; }
    }
    decoder = dec;
    if (!description) conn.send({ t: 'kf' });
  }
  return {
    setCodec(c) { if (c !== codec) { codec = c; reset(); } },
    reset,
    clear() { if (frame) { frame.close(); frame = null; } onFrame && onFrame(); },
    get frame() { return frame; },
    get lastAt() { return lastAt; },
    push(buf) {
      if (buf.byteLength < 11) return;
      const u8 = new Uint8Array(buf);
      if (u8[0] !== 1) return;
      const key = (u8[1] & 1) === 1;
      if (!key && (!decoder || decoder.state !== 'configured' || waitingKey)) return;
      let data = u8.subarray(10);
      if (avcMode() && 'VideoDecoder' in window) {
        const units = nalUnits(data);
        if (key) {
          const sps = units.find((n) => (n[0] & 31) === 7), pps = units.find((n) => (n[0] & 31) === 8);
          const d = sps && pps ? avcC(sps, pps) : null;
          if (d && !(desc && sameBytes(d, desc) && decoder && decoder.state === 'configured')) { desc = d; configure(d); }
        }
        data = lengthPrefixed(units);
      }
      if (!decoder || decoder.state !== 'configured') return;
      if (waitingKey && !key) return;
      waitingKey = false;
      if (decoder.decodeQueueSize > 3) { waitingKey = true; conn.send({ t: 'kf' }); return; }
      const ts = Number(new DataView(buf).getBigUint64(2));
      try {
        decoder.decode(new EncodedVideoChunk({ type: key ? 'key' : 'delta', timestamp: ts, data }));
      } catch { waitingKey = true; }
    },
  };
}
