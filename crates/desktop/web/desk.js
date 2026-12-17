import { pauseWhenHidden, connect, buildPanel, drawView, easeVp, clampVp, orientationOf, attachGestures, readout, icon, createVideo } from '/controls.js';

const $ = (s) => document.querySelector(s);
const canvas = $('#view');
const ctx = canvas.getContext('2d', { alpha: false });

let state = { ez: 1, cx: 0.5, cy: 0.5 };
let shownVp = { ez: 1, cx: 0.5, cy: 0.5 };
let phone = { on: false, link: null, name: null };

const conn = connect('desk', { onText, onBin: (b) => video.push(b), onOpen: () => restatePause && restatePause(), onClose: () => setPhone(false) });
let restatePause = null;
const video = createVideo(conn);
restatePause = pauseWhenHidden(conn, video);
const panel = buildPanel($('#panel'), send, { role: 'desk' });
attachGestures(canvas, () => state, (vp) => send(vp));
$('#recenter').append(icon('crosshair'), 'Recenter');
$('#recenter').onclick = () => send({ ez: 1, cx: 0.5, cy: 0.5 });
$('#bubble').append(icon('bubble'), 'Bubble');
$('#bye').append(icon('x'), 'Disconnect');
$('#bye').onclick = () => conn.send({ t: 'bye' });
$('#bubble').onclick = () => { try { window.ipc.postMessage('bubble'); } catch { open('/bubble', 'bubble', 'width=280,height=280'); } };

function send(patch) {
  Object.assign(state, patch);
  panel.update(state);
  conn.send({ t: 'set', v: patch });
}

function onText(m) {
  switch (m.t) {
    case 'state': state = m.v; panel.update(state); break;
    case 'caps': panel.update(null, m.v); break;
    case 'codec': video.setCodec(m.v); break;
    case 'phone': setPhone(m.connected, m.link); break;
    case 'stats': renderStats(m.v); break;
    case 'resync': video.reset(); break;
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
  $('#panel').classList.toggle('off', !on);
  setStatus($('#phone'), on ? `${phone.name || 'Phone'} · ${phone.link || ''}` : 'No phone', on ? 'ok' : '');
  $('#bye').hidden = !on;
  if (!on) video.clear();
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
  const frame = video.frame;
  drawView(ctx, frame, frame && frame.displayWidth, frame && frame.displayHeight, shownVp, orientationOf(state), W, H, state.grid);
  $('#idle').hidden = !phone.on || (frame && now - video.lastAt < 2000);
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
  put('#r-batt', s.connected && ps.battery != null ? `${ps.battery}%${ps.charging ? ' +' : ''}` : '—');
  // Live only when an app shows our camera AND the phone is sending video.
  const t = $('#tally');
  const live = !!s.vcam_in_use && !!s.streaming;
  t.classList.toggle('live', live);
  t.classList.toggle('waiting', !!s.vcam_in_use && !s.streaming);
  t.querySelector('.txt').textContent = !s.vcam ? 'Camera not installed' : live ? 'Live' : s.vcam_in_use ? 'App waiting for phone' : 'Camera idle';
  t.title = s.vcam_in_use ? 'An app (Zoom, OBS, CameraThing...) has the Iruist camera open' : 'No app is using the Iruist camera';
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
