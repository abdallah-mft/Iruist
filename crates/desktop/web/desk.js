import { viewToFrame, drawLoop, pauseWhenHidden, connect, buildPanel, drawView, easeVp, clampVp, orientationOf, attachGestures, readout, icon, createVideo, lookFilter } from '/controls.js';
import { initLang, t } from '/i18n.js';

/** Linux has its own microphone and asks for a password instead of an admin prompt. */
const linux = document.documentElement.dataset.os === 'linux';

await initLang();

const $ = (s) => document.querySelector(s);
const canvas = $('#view');
const ctx = canvas.getContext('2d', { alpha: false });

let state = { ez: 1, cx: 0.5, cy: 0.5 };
let shownVp = { ez: 1, cx: 0.5, cy: 0.5 };
let phone = { on: false, link: null, name: null };

const conn = connect('desk', { onText, onBin: (b) => video.push(b), onOpen: () => restatePause && restatePause(), onClose: () => setPhone(false) });
let restatePause = null;
const video = createVideo(conn, () => kick());
restatePause = pauseWhenHidden(conn, video);
const panel = buildPanel($('#panel'), send, { role: 'desk', raw: (m) => conn.send(m), rawBin: (b) => conn.sendBin(b) });
window.__iruistAutostart = (on) => panel.setAutostart(on);
try { window.ipc.postMessage('ready'); } catch {}
attachGestures(canvas, () => state, (vp) => send(vp));

// Click (no drag) on the preview: focus and expose there. Double-click still recenters.
{
  let down = null, timer = 0;
  canvas.addEventListener('pointerdown', (e) => { clearTimeout(timer); down = { x: e.clientX, y: e.clientY, t: performance.now() }; });
  canvas.addEventListener('pointerup', (e) => {
    if (!down || e.button !== 0) return;
    const still = Math.hypot(e.clientX - down.x, e.clientY - down.y) < 5 && performance.now() - down.t < 350;
    down = null;
    const f = video.frame;
    if (!still || !f) return;
    const r = canvas.getBoundingClientRect();
    const px = e.clientX - r.left, py = e.clientY - r.top;
    timer = setTimeout(() => {
      const p = viewToFrame(px, py, r.width, r.height, f.displayWidth, f.displayHeight, shownVp, orientationOf(state));
      if (p.x < 0 || p.x > 1 || p.y < 0 || p.y > 1) return;
      conn.send({ t: 'tap', x: +p.x.toFixed(4), y: +p.y.toFixed(4) });
      const m = document.createElement('span');
      m.className = 'focusmark';
      m.style.left = `${px}px`; m.style.top = `${py}px`;
      $('#finder').append(m);
      setTimeout(() => m.remove(), 1200);
    }, 300);
  });
}
$('#recenter').append(icon('crosshair'), t('Recenter'));
$('#recenter').onclick = () => send({ ez: 1, cx: 0.5, cy: 0.5 });
$('#bubble').append(icon('pip'), t('Bubble'));
$('#camsetup').append(icon('lens'), t('Set up camera'));
$('#camsetup').title = t(linux
  ? 'Apps cannot see the Iruist camera yet. Sets it up (one password prompt)'
  : 'Apps cannot see the Iruist camera yet. Registers it with Windows (one admin prompt)');
$('#camsetup').onclick = () => {
  try { window.ipc.postMessage('camsetup'); } catch {}
  // The prompt runs outside the page, and on Linux the first setup may build the camera
  // module: look again every 5 s for up to 5 minutes.
  let tries = 0;
  const look = setInterval(() => fetch('/info').then((r) => r.json()).then((v) => {
    $('#camsetup').hidden = v.camReady !== false;
    if (v.camReady !== false || ++tries >= 60) clearInterval(look);
  }).catch(() => {}), 5000);
};
$('#bye').append(icon('x'), t('Disconnect'));
$('#bye').onclick = () => conn.send({ t: 'bye' });
$('#bubble').onclick = () => { try { window.ipc.postMessage('bubble'); } catch { open('/bubble', 'bubble', 'width=280,height=280'); } };

function send(patch) {
  // Moving the framing by hand ends auto-framing.
  if (state.autoframe && ('ez' in patch || 'cx' in patch || 'cy' in patch) && !('autoframe' in patch)) patch = { ...patch, autoframe: false };
  Object.assign(state, patch);
  panel.update(state);
  conn.send({ t: 'set', v: patch });
}

function onText(m) {
  switch (m.t) {
    case 'state': state = m.v; panel.update(state); kick(); break;
    case 'caps': panel.update(null, m.v); break;
    case 'codec': video.setCodec(m.v); break;
    case 'phone': setPhone(m.connected, m.link); break;
    case 'stats': renderStats(m.v); break;
    case 'resync': video.reset(); break;
    case 'info':
      $('#qr').src = '/qr.svg?' + Date.now();
      panel.setOutputs(m.v.outputs);
      panel.setPair(m.v.pair);
      $('#camsetup').hidden = m.v.camReady !== false;
      setNet(m.v);
      setUpdate(m.v.update);
      panel.setVersion(m.v.version, m.v.updateCheck, m.v.update);
      $('#paircode').textContent = m.v.pair && m.v.pair.required ? m.v.pair.code.replace(/(\d{3})(\d{3})/, '$1 $2') : '';
      $('#pairline').hidden = !(m.v.pair && m.v.pair.required);
      $('#qrbox').hidden = !(m.v.pair && m.v.pair.required);
      break;
  }
}

// Why a phone may not see this PC: the firewall check, and the addresses to type by hand.
function setNet(v) {
  $('#fwwarn').hidden = !(v.firewall && v.firewall.blocked);
  $('#ips').textContent = (v.ips || []).join(', ') || '—';
}
$('#fwfix').onclick = () => {
  try { window.ipc.postMessage('fwfix'); } catch {}
  // Windows asks for admin first; look again once that is likely done.
  for (const ms of [3000, 8000, 15000, 30000]) setTimeout(() => fetch('/info').then((r) => r.json()).then(setNet).catch(() => {}), ms);
};

// Newer release on GitHub: one button that downloads, verifies and installs it.
function setUpdate(u) {
  const b = $('#upd');
  b.hidden = !u;
  if (!u) return;
  const label = t({
    available: u.portable ? 'Get {0}' : 'Update to {0}',
    downloading: 'Downloading update',
    installing: 'Installing update',
    failed: 'Retry update',
  }[u.state] || 'Update to {0}', u.version);
  b.replaceChildren(icon('download'), label);
  b.disabled = u.state === 'downloading' || u.state === 'installing';
  b.title = u.state === 'failed' ? u.error
    : u.portable ? t('Opens the download page for the new version')
    : t('Iruist {0} is out. Downloads it, checks it and installs it (one admin prompt). Iruist restarts by itself', u.version);
  b.onclick = () => conn.send({ t: 'update' });
}

function setStatus(el, text, kind) {
  el.querySelector('.txt').textContent = text;
  el.querySelector('.dot').className = 'dot' + (kind ? ' ' + kind : '');
}

function setPhone(on, link, name) {
  phone = { on, link: link || phone.link, name: name || phone.name };
  kick();
  $('#connect').hidden = on;
  $('#panel').classList.toggle('off', !on);
  setStatus($('#phone'), on ? `${phone.name || t('Phone')} · ${phone.link || ''}` : t('No phone'), on ? 'ok' : '');
  $('#bye').hidden = !on;
  if (!on) video.clear();
}

let last = performance.now();
let lastFrame = null, lastKey = '', lastW = 0, lastH = 0;
function draw(now) {
  if (document.hidden) return false;
  const dt = Math.min(0.1, (now - last) / 1000);
  last = now;
  const dpr = Math.min(2, devicePixelRatio || 1);
  const W = Math.max(1, Math.round(canvas.clientWidth * dpr)), H = Math.max(1, Math.round(canvas.clientHeight * dpr));
  const target = clampVp(state);
  const moving = Math.abs(shownVp.ez - target.ez) + Math.abs(shownVp.cx - target.cx) + Math.abs(shownVp.cy - target.cy) > 1e-4;
  const frame = video.frame;
  const stale = phone.on && !(frame && now - video.lastAt < 2000);
  // Redraw only for a new frame, a moving view, a resize or a setting change.
  const key = `${state.rot}|${state.mirror}|${state.flip}|${state.grid}|${state.look}|${stale}|${phone.on}`;
  if (!moving && frame === lastFrame && key === lastKey && W === lastW && H === lastH) return false;
  lastFrame = frame; lastKey = key; lastW = W; lastH = H;
  if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
  shownVp = easeVp(shownVp, target, dt);
  ctx.filter = lookFilter(state.look);
  drawView(ctx, frame, frame && frame.displayWidth, frame && frame.displayHeight, shownVp, orientationOf(state), W, H, state.grid);
  ctx.filter = 'none';
  $('#idle').hidden = !stale;
  $('#zoomtag').textContent = shownVp.ez.toFixed(1) + 'x';
  const crop = $('#crop').style, s = 1 / shownVp.ez;
  crop.left = `${(shownVp.cx - s / 2) * 100}%`; crop.top = `${(shownVp.cy - s / 2) * 100}%`;
  crop.width = `${s * 100}%`; crop.height = `${s * 100}%`;
  return moving;
}
const kick = drawLoop(draw);

// Phone-side diagnostics from its once-a-second "pstats" message.
function phoneDiag(s, ps) {
  const on = s.connected && ps && Object.keys(ps).length > 0;
  if (!on) return { temp: '—', enc: '—', encTitle: '', sent: '—', drop: '—', wifi: '—' };
  const codec = String(ps.codec || '');
  const name = codec.startsWith('hvc') || codec.startsWith('hev') ? 'HEVC' : codec ? 'H.264' : '';
  const soft = ps.hw === 'software';
  let wifi = '—';
  if (s.link === 'Wi-Fi' && ps.rssi != null && ps.freq) {
    const band = ps.freq >= 5900 ? '6 GHz' : ps.freq >= 4900 ? '5 GHz' : '2.4 GHz';
    wifi = `${ps.rssi} dBm ${band}`;
  }
  return {
    temp: ps.tempC ? `${Number(ps.tempC).toFixed(1)} °C` : '—',
    enc: name ? `${name} ${soft ? 'SW' : 'HW'}` : '—',
    encTitle: name ? `${name} ${t(soft ? 'software' : 'hardware')}` : '',
    sent: s.streaming && ps.encFps != null ? `${ps.encFps} fps` : '—',
    drop: s.streaming && ps.dropped != null ? `${ps.dropped}/s` : '—',
    wifi,
  };
}

function renderStats(s) {
  if (s.connected && !phone.on) setPhone(true, s.link, s.phone);
  if (s.connected && s.phone && s.phone !== phone.name) setPhone(true, s.link, s.phone);
  const r = readout(s);
  const put = (id, v) => { const el = $(id); el.textContent = v; el.classList.toggle('dim', v === '—'); };
  put('#r-res', r.res); put('#r-fps', r.fps); put('#r-rate', r.rate); put('#r-lat', r.lat); put('#r-link', r.link);
  const ps = s.phone_stats || {};
  put('#r-batt', s.connected && ps.battery != null ? `${ps.battery}%${ps.charging ? ' +' : ''}` : '—');
  const d = phoneDiag(s, ps);
  put('#r-temp', d.temp); put('#r-enc', d.enc); $('#r-enc').title = d.encTitle || ''; put('#r-sent', d.sent); put('#r-drop', d.drop); put('#r-wifi', d.wifi);
  $('#r-temp').classList.toggle('warn', s.connected && (ps.thermal | 0) >= 2);
  // Live only when an app shows our camera AND the phone is sending video.
  const tally = $('#tally');
  const live = !!s.vcam_in_use && !!s.streaming;
  tally.classList.toggle('live', live);
  tally.classList.toggle('waiting', !!s.vcam_in_use && !s.streaming);
  tally.querySelector('.txt').textContent = t(!s.vcam ? 'Camera not installed' : live ? 'Live' : s.vcam_in_use ? 'App waiting for phone' : 'Camera idle');
  tally.title = t(s.vcam_in_use ? 'An app (Zoom, OBS, CameraThing...) has the Iruist camera open' : 'No app is using the Iruist camera');
  if (s.connected && ps.standby && !s.vcam_in_use) tally.title = t('Nobody is watching, so the phone runs at a low rate to stay cool');
  // Phone heat: Android thermal status 3+ (severe) means it lowers quality to cool down.
  const hot = s.connected && (ps.thermal | 0) >= 3;
  $('#heat').hidden = !hot;
  if (hot) {
    setStatus($('#heat'), t((ps.thermal | 0) >= 4 ? 'Phone very hot' : 'Phone hot'), 'wait');
    $('#heat').title = t('Phone at {0}°C: bitrate lowered to {1} Mb/s to cool down. Remove the case or use a fan', ps.tempC ?? '?', Math.round((ps.kbps || 0) / 100) / 10);
  }
  setStatus($('#mic'), t(s.audio ? 'Mic' : linux ? 'Mic needs PulseAudio or PipeWire' : 'Mic needs VB-Cable'), s.audio ? (s.streaming ? 'ok' : '') : 'wait');
  $('#mic').title = linux
    ? t(s.audio ? 'Phone mic is "{0}" in your call apps' : 'The microphone works through PulseAudio or PipeWire (pactl), which this PC does not have', s.audio)
    : s.audio ? t('Phone mic plays into {0}. Pick "CABLE Output" in your call app', s.audio) : t('Install VB-Audio Cable to use the phone as a microphone');
}

// Theme: Midnight Gothic (dark) or Antique Parchment (light), remembered per PC.
{
  const btn = $('#theme');
  const paint = () => {
    const dark = document.documentElement.dataset.theme === 'dark';
    btn.replaceChildren(icon(dark ? 'sun' : 'moon'), t(dark ? 'Light' : 'Dark'));
  };
  btn.addEventListener('click', () => {
    const next = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
    document.documentElement.dataset.theme = next;
    localStorage.theme = next;
    paint();
  });
  paint();
}
