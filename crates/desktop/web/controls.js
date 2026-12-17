// Shared by phone.js and desk.js: connection, ePTZ math, drawing, control panel.

export const MAX_ZOOM = 8;

// ---------- connection ----------

/** Auto-reconnecting WebSocket with server clock sync. */
export function connect(role, { onText, onBin, onOpen, onClose, query = '' }) {
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  const url = `${proto}://${location.host}/ws?role=${role}${query}`;
  const conn = { ws: null, offsetUs: null, rttMs: null, samples: [] };
  let backoff = 300;
  let pingTimer = null;

  function open() {
    const ws = new WebSocket(url);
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

  conn.isOpen = () => conn.ws && conn.ws.readyState === 1;
  conn.send = (obj) => { if (conn.isOpen()) conn.ws.send(JSON.stringify(obj)); };
  conn.sendBin = (buf) => { if (conn.isOpen()) conn.ws.send(buf); };
  conn.buffered = () => (conn.ws ? conn.ws.bufferedAmount : 0);
  /** Local performance clock (us) -> server clock (us). 0 when unknown. */
  conn.serverUs = (perfUs) => (conn.offsetUs == null ? 0 : Math.max(0, Math.round(perfUs + conn.offsetUs)));
  open();
  return conn;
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
  ctx.drawImage(src, sx, sy, cw, ch, -cw / k / 2, -ch / k / 2, cw / k, ch / k);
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

// ---------- control panel ----------

const WB_PRESETS = [
  ['auto', 'Auto'], ['2800', 'Tungsten 2800K'], ['4000', 'Fluorescent 4000K'],
  ['5500', 'Daylight 5500K'], ['6500', 'Cloudy 6500K'], ['7500', 'Shade 7500K'], ['manual', 'Manual'],
];

function h(tag, attrs = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'class') el.className = v;
    else if (v !== undefined && v !== null && v !== false) el.setAttribute(k, v === true ? '' : v);
  }
  for (const k of kids.flat()) if (k != null) el.append(k);
  return el;
}

const fmtShutter = (v) => { const s = v * 1e-4; return s >= 0.5 ? `${s.toFixed(1)}s` : `1/${Math.round(1 / s)}`; };

/**
 * Build the settings panel. `send(patch)` sends {t:'set', v:patch}.
 * Returns update(state, caps, stats) to refresh values.
 */
export function buildPanel(root, send, { role }) {
  let state = {}, caps = null, capsKey = '';
  const live = new Map(); // key -> {set(value)}
  let dragging = null;
  const throttled = new Map();
  const sendThrottled = (k, v) => {
    const first = !throttled.has(k);
    throttled.set(k, v);
    if (first) setTimeout(() => { send({ [k]: throttled.get(k) }); throttled.delete(k); }, 40);
  };

  function slider(key, label, min, max, step, fmt = (v) => v, opts = {}) {
    const log = opts.log && min > 0;
    const toPos = (v) => (log ? Math.log(v) : v);
    const fromPos = (p) => (log ? Math.exp(p) : p);
    const val = h('span', { class: 'val' });
    const input = h('input', { type: 'range', min: toPos(min), max: toPos(max), step: log ? 'any' : step });
    const fix = (p) => { let v = fromPos(+p); if (!log && step >= 1) v = Math.round(v); return v; };
    input.addEventListener('pointerdown', () => (dragging = key));
    input.addEventListener('pointerup', () => (dragging = null));
    input.addEventListener('input', () => { const v = fix(input.value); val.textContent = fmt(v); sendThrottled(key, v); });
    live.set(key, { set: (v) => { if (dragging !== key && v != null) { input.value = toPos(v); val.textContent = fmt(v); } } });
    return h('label', { class: 'row slider' }, h('span', { class: 'lbl' }, label), input, val);
  }

  function toggle(key, label, onChange) {
    const input = h('input', { type: 'checkbox', role: 'switch' });
    input.addEventListener('change', () => (onChange ? onChange(input.checked) : send({ [key]: input.checked })));
    live.set(key + (onChange ? '#t' : ''), { set: (v) => (input.checked = !!v) });
    return h('label', { class: 'row toggle' }, h('span', { class: 'lbl' }, label), input);
  }

  function select(key, label, options, onChange) {
    const sel = h('select', {}, options.map(([v, t]) => h('option', { value: v }, t)));
    sel.addEventListener('change', () => (onChange ? onChange(sel.value) : send({ [key]: sel.value })));
    live.set(key + (onChange ? '#s' : ''), { set: (v) => (sel.value = v ?? '') });
    return h('label', { class: 'row' }, h('span', { class: 'lbl' }, label), sel);
  }

  const btn = (text, onclick, cls = '') => h('button', { class: 'btn ' + cls, onclick }, text);
  const section = (title, ...rows) => h('section', { class: 'card' }, h('h3', {}, title), ...rows);

  function render() {
    root.replaceChildren();
    const t = (caps && caps.track) || {};
    const devices = (caps && caps.devices) || [];
    const modes = (caps && caps.modes) || [];

    // Camera
    const cam = [];
    if (devices.length) cam.push(select('deviceId', 'Lens', devices.map((d) => [d.id, d.label])));
    if (t.torch) cam.push(toggle('torch', 'Flashlight'));
    if (t.zoom) cam.push(slider('zoom', 'Optical zoom', t.zoom.min, t.zoom.max, t.zoom.step || 0.1, (v) => v.toFixed(1) + 'x'));
    if (cam.length) root.append(section('Camera', ...cam));

    // Framing (ePTZ)
    const presets = h('div', { class: 'presets' });
    live.set('presets', {
      set: (list) => {
        presets.replaceChildren(...(list || []).map((p, i) =>
          h('span', { class: 'chip' },
            h('button', { class: 'chip-main', onclick: () => send({ ez: p.ez, cx: p.cx, cy: p.cy, ...(p.deviceId ? { deviceId: p.deviceId } : {}) }) }, p.name),
            h('button', { class: 'chip-x', title: 'Delete', onclick: () => send({ presets: state.presets.filter((_, j) => j !== i) }) }, '×'))));
      },
    });
    root.append(section('Framing',
      slider('ez', 'Zoom', 1, MAX_ZOOM, 0.01, (v) => v.toFixed(2) + 'x', { log: true }),
      h('div', { class: 'row btns' },
        btn('Recenter', () => send({ ez: 1, cx: 0.5, cy: 0.5 })),
        btn('Save preset', () => {
          const name = prompt('Preset name', `Preset ${(state.presets || []).length + 1}`);
          if (!name) return;
          const p = { name: name.slice(0, 24), ez: state.ez, cx: state.cx, cy: state.cy, deviceId: state.deviceId };
          send({ presets: [...(state.presets || []), p].slice(0, 16) });
        })),
      presets,
      h('p', { class: 'hint' }, role === 'phone' ? 'Drag the preview to pan, pinch to zoom, double-tap to recenter.' : 'Drag the preview to pan, scroll to zoom, double-click to recenter.')));

    // Exposure
    const ex = [];
    if (t.exposureCompensation) {
      const c = t.exposureCompensation;
      ex.push(slider('ev', 'Exposure', c.min, c.max, c.step || 0.1, (v) => (v > 0 ? '+' : '') + (+v).toFixed(1) + ' EV'));
    }
    if (t.exposureMode && t.exposureMode.includes('manual')) ex.push(toggle('aeLock', 'AE lock'));
    if (t.iso) {
      ex.push(toggle('iso', 'Auto ISO', (on) => send({ iso: on ? 0 : Math.round(Math.sqrt(t.iso.min * t.iso.max)) })));
      ex.push(slider('iso', 'ISO', t.iso.min, t.iso.max, 1, (v) => (v ? Math.round(v) : 'Auto'), { log: true }));
    }
    if (t.exposureTime) {
      ex.push(toggle('shutter', 'Auto shutter', (on) => send({ shutter: on ? 0 : Math.min(t.exposureTime.max, 333) })));
      ex.push(slider('shutter', 'Shutter', Math.max(t.exposureTime.min, 1), t.exposureTime.max, 1, (v) => (v ? fmtShutter(v) : 'Auto'), { log: true }));
    }
    if (ex.length) root.append(section('Exposure', ...ex));

    // Focus & WB
    const fw = [];
    if (t.focusMode && t.focusMode.includes('manual') && t.focusDistance) {
      fw.push(toggle('focus', 'Autofocus', (on) => send({ focus: on ? 'auto' : 'manual', focusDistance: state.focusDistance ?? t.focusDistance.min })));
      fw.push(slider('focusDistance', 'Focus', t.focusDistance.min, t.focusDistance.max, t.focusDistance.step || 0.01, (v) => (+v).toFixed(2) + ' m'));
    }
    if (t.whiteBalanceMode && t.colorTemperature) {
      fw.push(select('wb', 'White balance', WB_PRESETS, (v) => {
        if (v === 'auto') send({ wb: 'auto' });
        else if (v === 'manual') send({ wb: 'manual' });
        else send({ wb: 'manual', kelvin: +v });
      }));
      const ct = t.colorTemperature;
      fw.push(slider('kelvin', 'Temperature', ct.min, ct.max, ct.step || 50, (v) => Math.round(v) + 'K'));
    }
    if (fw.length) root.append(section('Focus & color', ...fw));

    // Quality
    const q = [];
    if (modes.length) {
      q.push(select('mode', 'Resolution', modes.map((m) => [`${m.w}x${m.h}@${m.fps}`, `${m.h}p ${m.fps} fps`]), (v) => {
        const [wh, fps] = v.split('@'); const [w, hh] = wh.split('x');
        send({ width: +w, height: +hh, fps: +fps });
      }));
    }
    q.push(slider('bitrate', 'Bitrate', 1000, 40000, 500, (v) => (v / 1000).toFixed(1) + ' Mbps'));
    root.append(section('Quality', ...q));

    // Orientation
    root.append(section('Orientation',
      toggle('mirror', 'Mirror'),
      toggle('flip', 'Flip vertical'),
      h('div', { class: 'row btns' },
        btn('Rotate 90°', () => send({ rot: ((state.rot | 0) + 90) % 360 })),
        btn('Rotate 180°', () => send({ rot: ((state.rot | 0) + 180) % 360 }))),
      toggle('grid', 'Rule-of-thirds grid')));

    root.append(section('Audio & power',
      toggle('mic', 'Microphone'),
      toggle('stealth', 'Black screen (battery saver)')));
  }

  function refresh() {
    const s = state;
    for (const [k, c] of live) {
      if (k === 'iso#t') c.set(!s.iso);
      else if (k === 'shutter#t') c.set(!s.shutter);
      else if (k === 'focus#t') c.set(s.focus !== 'manual');
      else if (k === 'wb#s') c.set(s.wb === 'auto' ? 'auto' : (WB_PRESETS.some(([v]) => +v === s.kelvin) ? String(s.kelvin) : 'manual'));
      else if (k === 'mode#s') c.set(`${s.width}x${s.height}@${s.fps}`);
      else c.set(s[k]);
    }
  }

  return {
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

export function fmtStats(s) {
  if (!s) return [];
  const out = [];
  if (s.width) out.push(`${s.width}×${s.height}`);
  out.push(`${(s.fps || 0).toFixed(0)} fps`);
  out.push(`${((s.kbps || 0) / 1000).toFixed(1)} Mbps`);
  if (s.latency) out.push(`${s.latency} ms`);
  if (s.link) out.push(s.link);
  return out;
}
