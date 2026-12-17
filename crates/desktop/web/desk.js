import { connect, buildPanel, drawView, easeVp, clampVp, orientationOf, attachGestures, fmtStats } from '/controls.js';

const $ = (s) => document.querySelector(s);
const canvas = $('#view');
const ctx = canvas.getContext('2d', { alpha: false });

let state = {};
let codec = null;
let decoder = null, waitingKey = true;
let frame = null;
let shownVp = { ez: 1, cx: 0.5, cy: 0.5 };
let phoneConnected = false;
let lastStats = null;

const conn = connect('desk', { onText, onBin, onClose: () => setPhone(false) });
const panel = buildPanel($('#panel'), send, { role: 'desk' });
attachGestures(canvas, () => state, (vp) => send(vp));

function send(patch) {
  Object.assign(state, patch);
  panel.update(state);
  conn.send({ t: 'set', v: patch });
}

function onText(m) {
  switch (m.t) {
    case 'state': state = m.v; panel.update(state); break;
    case 'caps': panel.update(null, m.v); break;
    case 'codec': if (m.v !== codec) { codec = m.v; resetDecoder(); } break;
    case 'phone': setPhone(m.connected, m.link); break;
    case 'stats': renderStats(m.v); break;
    case 'resync': resetDecoder(); break;
    case 'info': {
      $('#url').textContent = (m.v.urls || [])[0] || '';
      $('#qr').src = '/qr.svg?' + Date.now();
      break;
    }
  }
}

function setPhone(on, link) {
  phoneConnected = on;
  $('#connect').hidden = on;
  const p = $('#phone-pill');
  p.textContent = on ? `Phone · ${link || ''}` : 'No phone';
  p.className = 'pill ' + (on ? 'ok' : 'warn');
  if (!on && frame) { frame.close(); frame = null; }
}

function resetDecoder() {
  if (decoder && decoder.state !== 'closed') decoder.close();
  decoder = null;
  waitingKey = true;
  if (!codec || !('VideoDecoder' in window)) return;
  decoder = new VideoDecoder({
    output: (f) => { if (frame) frame.close(); frame = f; },
    error: (e) => { console.warn('decoder', e); setTimeout(() => { resetDecoder(); conn.send({ t: 'kf' }); }, 0); },
  });
  decoder.configure({ codec, optimizeForLatency: true, hardwareAcceleration: 'prefer-hardware' });
  conn.send({ t: 'kf' });
}

function onBin(buf) {
  const u8 = new Uint8Array(buf);
  if (u8[0] !== 1 || !decoder || decoder.state !== 'configured') return;
  const key = (u8[1] & 1) === 1;
  if (waitingKey && !key) return;
  waitingKey = false;
  // Never let the preview build latency: drop to the next keyframe when behind.
  if (decoder.decodeQueueSize > 4) { waitingKey = true; conn.send({ t: 'kf' }); return; }
  const ts = Number(new DataView(buf).getBigUint64(2));
  decoder.decode(new EncodedVideoChunk({ type: key ? 'key' : 'delta', timestamp: ts, data: u8.subarray(10) }));
}

let last = performance.now();
function draw(now) {
  requestAnimationFrame(draw);
  const dpr = devicePixelRatio || 1;
  const r = canvas.getBoundingClientRect();
  const W = Math.round(r.width * dpr), H = Math.round(r.height * dpr);
  if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
  shownVp = easeVp(shownVp, clampVp(state), Math.min(0.1, (now - last) / 1000));
  last = now;
  drawView(ctx, frame, frame && frame.displayWidth, frame && frame.displayHeight, shownVp, orientationOf(state), W, H, state.grid);
}
requestAnimationFrame(draw);

function renderStats(s) {
  lastStats = s;
  $('#stats').textContent = s.streaming ? fmtStats(s).join('  ·  ') : '';
  const v = $('#vcam-pill');
  v.textContent = s.vcam ? (s.vcam_in_use ? 'Camera · in use' : 'Camera · ready') : 'Camera · not installed';
  v.className = 'pill ' + (s.vcam ? 'ok' : 'warn');
  const m = $('#mic-pill');
  m.textContent = s.audio ? `Mic · ${s.audio}` : 'Mic · install VB-Cable';
  m.className = 'pill ' + (s.audio ? 'ok' : 'warn');
  if (!phoneConnected && s.connected) setPhone(true, s.link);
  const ps = s.phone_stats || {};
  const rows = [
    ['Output', `${s.out[0]}×${s.out[1]} virtual camera`],
    ['Latency', s.streaming ? `${s.latency} ms (network+encode ${s.net_ms}, decode ${s.decode_ms}, render ${s.render_ms})` : '—'],
    ['Encoder', ps.codec ? `${ps.codec} ${ps.hw === 'prefer-hardware' ? 'hardware' : 'software'} · ${ps.encFps} fps` : '—'],
    ['Phone battery', ps.battery != null ? `${ps.battery}%${ps.charging ? ' charging' : ''}` : '—'],
    ['Audio buffer', s.audio_ms != null ? `${s.audio_ms} ms` : '—'],
  ];
  $('#detail').replaceChildren(...rows.map(([k, v]) => {
    const d = document.createElement('div');
    d.innerHTML = '<span></span><b></b>';
    d.firstChild.textContent = k; d.lastChild.textContent = v;
    return d;
  }));
}
