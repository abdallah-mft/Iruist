import { connect, buildPanel, drawView, easeVp, clampVp, orientationOf, attachGestures, readout, icon } from '/controls.js';

const $ = (s) => document.querySelector(s);
const canvas = $('#view');
const ctx = canvas.getContext('2d', { alpha: false });

let state = { ez: 1, cx: 0.5, cy: 0.5 };
let codec = null;
let decoder = null, waitingKey = true;
let frame = null, lastFrameAt = 0;
let shownVp = { ez: 1, cx: 0.5, cy: 0.5 };
let phone = { on: false, link: null, name: null };

const conn = connect('desk', { onText, onBin, onClose: () => setPhone(false) });
const panel = buildPanel($('#panel'), send, { role: 'desk' });
attachGestures(canvas, () => state, (vp) => send(vp));
$('#recenter').append(icon('crosshair'), 'Recenter');
$('#recenter').onclick = () => send({ ez: 1, cx: 0.5, cy: 0.5 });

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
    case 'info':
      $('#url').textContent = (m.v.urls || [])[0] || '';
      $('#qr').src = '/qr.svg?' + Date.now();
      break;
  }
}

function setStatus(el, text, kind) {
  el.querySelector('.txt').textContent = text;
  el.querySelector('.dot').className = 'dot' + (kind ? ' ' + kind : '');
}

function setPhone(on, link, name) {
  phone = { on, link: link || phone.link, name: name || phone.name };
  $('#connect').hidden = on;
  setStatus($('#phone'), on ? `${phone.name || 'Phone'} · ${phone.link || ''}` : 'No phone', on ? 'ok' : '');
  if (!on && frame) { frame.close(); frame = null; }
}

function resetDecoder() {
  if (decoder && decoder.state !== 'closed') { try { decoder.close(); } catch {} }
  decoder = null;
  waitingKey = true;
  if (!codec || !('VideoDecoder' in window)) return;
  const dec = new VideoDecoder({
    output: (f) => { if (frame) frame.close(); frame = f; lastFrameAt = performance.now(); },
    error: (e) => {
      console.warn('decoder', e);
      if (decoder === dec) setTimeout(() => { if (decoder === dec) { resetDecoder(); conn.send({ t: 'kf' }); } }, 100);
    },
  });
  try {
    dec.configure({ codec, optimizeForLatency: true, hardwareAcceleration: 'prefer-hardware' });
  } catch {
    try { dec.configure({ codec, optimizeForLatency: true }); } catch (e) { console.warn('decoder config', e); return; }
  }
  decoder = dec;
  conn.send({ t: 'kf' });
}

function onBin(buf) {
  if (buf.byteLength < 11) return;
  const u8 = new Uint8Array(buf);
  if (u8[0] !== 1 || !decoder || decoder.state !== 'configured') return;
  const key = (u8[1] & 1) === 1;
  if (waitingKey && !key) return;
  waitingKey = false;
  // Never let the preview build latency: skip to the next keyframe when behind.
  if (decoder.decodeQueueSize > 3) { waitingKey = true; conn.send({ t: 'kf' }); return; }
  const ts = Number(new DataView(buf).getBigUint64(2));
  try {
    decoder.decode(new EncodedVideoChunk({ type: key ? 'key' : 'delta', timestamp: ts, data: u8.subarray(10) }));
  } catch { waitingKey = true; }
}

let last = performance.now();
function draw(now) {
  requestAnimationFrame(draw);
  if (document.hidden) return;
  const dpr = Math.min(2, devicePixelRatio || 1);
  const r = canvas.getBoundingClientRect();
  const W = Math.max(1, Math.round(r.width * dpr)), H = Math.max(1, Math.round(r.height * dpr));
  if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
  shownVp = easeVp(shownVp, clampVp(state), Math.min(0.1, (now - last) / 1000));
  last = now;
  drawView(ctx, frame, frame && frame.displayWidth, frame && frame.displayHeight, shownVp, orientationOf(state), W, H, state.grid);
  $('#idle').hidden = !phone.on || (frame && now - lastFrameAt < 2000);
  $('#zoomtag').textContent = shownVp.ez.toFixed(1) + 'x';
  const crop = $('#crop').style, s = 1 / shownVp.ez;
  crop.left = `${(shownVp.cx - s / 2) * 100}%`; crop.top = `${(shownVp.cy - s / 2) * 100}%`;
  crop.width = `${s * 100}%`; crop.height = `${s * 100}%`;
}
requestAnimationFrame(draw);

function renderStats(s) {
  if (s.connected && !phone.on) setPhone(true, s.link, s.phone);
  if (s.connected && s.phone && s.phone !== phone.name) setPhone(true, s.link, s.phone);
  const r = readout(s);
  const put = (id, v) => { const el = $(id); el.textContent = v; el.classList.toggle('dim', v === '—'); };
  put('#r-res', r.res); put('#r-fps', r.fps); put('#r-rate', r.rate); put('#r-lat', r.lat); put('#r-link', r.link);
  const ps = s.phone_stats || {};
  put('#r-batt', ps.battery != null ? `${ps.battery}%${ps.charging ? ' +' : ''}` : '—');
  const t = $('#tally');
  t.classList.toggle('live', !!s.vcam_in_use);
  t.querySelector('.txt').textContent = !s.vcam ? 'Camera not installed' : s.vcam_in_use ? 'Live' : 'Camera idle';
  setStatus($('#mic'), s.audio ? 'Mic' : 'Mic needs VB-Cable', s.audio ? (s.streaming ? 'ok' : '') : 'wait');
  $('#mic').title = s.audio ? `Phone mic plays into ${s.audio}. Pick "CABLE Output" in your call app` : 'Install VB-Audio Cable to use the phone as a microphone';
}

// Theme: Midnight Gothic (dark) or Antique Parchment (light), remembered per PC.
{
  const btn = $('#theme');
  const paint = () => {
    const dark = document.documentElement.dataset.theme === 'dark';
    btn.replaceChildren(icon(dark ? 'sun' : 'moon'), dark ? 'Light' : 'Dark');
  };
  btn.addEventListener('click', () => {
    const next = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
    document.documentElement.dataset.theme = next;
    localStorage.theme = next;
    paint();
  });
  paint();
}
