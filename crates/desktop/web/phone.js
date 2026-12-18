import { connect, buildPanel, drawView, easeVp, clampVp, orientationOf, attachGestures, fmtStats, icon } from '/controls.js';

const $ = (s) => document.querySelector(s);
const videoEl = $('#src');
const canvas = $('#view');
const ctx = canvas.getContext('2d', { alpha: false });

let state = {};
let caps = null;
let conn = null;
let started = false;
let stream = null, track = null;
let encoder = null, encCfg = null, encW = 0, encH = 0, configuring = false, reconfigure = false;
let needKf = true, lastKf = 0;
let loopGen = 0;
let applied = {};
let applyChain = Promise.resolve();
const captureTimes = new Map();
let sentFrames = 0, encFps = 0;
let audio = null;
let wakeLock = null;
let shownVp = { ez: 1, cx: 0.5, cy: 0.5 };
let serverStats = null;
let prevApplied = {};

const panel = buildPanel($('#panel'), (patch) => send(patch), { role: 'phone' });

// ---------- UI ----------

$('#start').onclick = start;
for (const [id, ic] of [['#btn-lens', 'switch'], ['#btn-torch', 'torch'], ['#btn-recenter', 'crosshair'], ['#btn-stealth', 'moon'], ['#btn-settings', 'sliders']]) $(id).append(icon(ic));
$('#btn-settings').onclick = () => $('#sheet').classList.toggle('open');
$('#sheet-close').onclick = () => $('#sheet').classList.remove('open');
$('#btn-recenter').onclick = () => send({ ez: 1, cx: 0.5, cy: 0.5 });
$('#btn-torch').onclick = () => send({ torch: !state.torch });
$('#btn-stealth').onclick = () => send({ stealth: true });
$('#btn-lens').onclick = () => {
  const d = (caps && caps.devices) || [];
  if (d.length < 2) return;
  const i = d.findIndex((x) => x.id === state.deviceId);
  send({ deviceId: d[(i + 1) % d.length].id });
};
let lastStealthTap = 0;
$('#stealth').addEventListener('pointerdown', () => {
  const now = performance.now();
  if (now - lastStealthTap < 400) send({ stealth: false });
  lastStealthTap = now;
});
attachGestures(canvas, () => state, (vp) => { Object.assign(state, vp); send(vp); });

function send(patch) {
  Object.assign(state, patch);
  onState(state);
  conn && conn.send({ t: 'set', v: patch });
}

function status(text, ok) {
  const el = $('#status');
  el.querySelector('.txt').textContent = text;
  el.querySelector('.dot').className = 'dot ' + (ok ? 'ok' : 'wait');
}

function deviceName() {
  const ua = navigator.userAgentData;
  if (ua && ua.platform) return ua.platform + (ua.mobile ? ' phone' : '');
  const m = navigator.userAgent.match(/\(([^)]+)\)/);
  return m ? m[1].split(';').pop().trim().slice(0, 40) : 'Phone';
}

// ---------- start / connection ----------

async function start() {
  if (!window.isSecureContext || !navigator.mediaDevices) {
    status('Needs HTTPS: open the https:// link', false);
    return;
  }
  if (!('VideoEncoder' in window)) {
    status('This browser lacks WebCodecs. Use Chrome.', false);
    return;
  }
  $('#intro').hidden = true;
  started = true;
  requestWakeLock();
  try { await document.documentElement.requestFullscreen({ navigationUI: 'hide' }); } catch {}
  try { await screen.orientation.lock('landscape'); } catch {}
  conn = connect('phone', {
    query: () => '&name=' + encodeURIComponent(deviceName())
      + (localStorage.iruistToken ? '&token=' + encodeURIComponent(localStorage.iruistToken) : '')
      + (pairCode ? '&code=' + encodeURIComponent(pairCode) : ''),
    onOpen: () => { status('Connected', true); needKf = true; if (encCfg) conn.send({ t: 'codec', v: encCfg.codec }); if (caps) conn.send({ t: 'caps', v: caps }); },
    onClose: () => status('Reconnecting', false),
    onText,
  });
  status('Connecting', false);
  await openCamera();
  requestAnimationFrame(drawLoop);
  setInterval(reportStats, 1000);
}

// Pairing: a code typed once, then a token kept in this browser.
let pairCode = '';
function askCode(m) {
  const why = m.locked ? `Too many wrong codes. Wait ${m.locked} s, then enter the new code shown on the PC` : m.bad ? 'Wrong code. Enter the code shown on the PC' : 'Enter the pairing code shown in Iruist on the PC';
  localStorage.removeItem('iruistToken');
  const c = prompt(why);
  if (c == null) { conn.stop(); stopCamera(); stopAudio(); status('Not paired', false); return; }
  pairCode = c.replace(/\D/g, '');
}

function onText(m) {
  switch (m.t) {
    case 'need_code': askCode(m); break;
    case 'paired': localStorage.iruistToken = m.token; pairCode = ''; break;
    case 'state': onState(m.v); break;
    case 'kf': needKf = true; break;
    case 'bye':
      // The PC pressed Disconnect.
      conn.stop(); stopCamera(); stopAudio();
      document.body.innerHTML = '<p style="font:16px system-ui;padding:24px">Disconnected by the PC. <a href="">Reconnect</a></p>';
      break;
    case 'stats': serverStats = m.v; renderStats(); break;
  }
}

async function onState(next) {
  state = { ...next };
  panel.update(state);
  $('#stealth').hidden = !state.stealth;
  $('#btn-torch').classList.toggle('on', !!state.torch);
  if (!started || !track) { prevApplied = { ...state }; return; }
  const old = prevApplied;
  prevApplied = { ...state };
  const changed = (...ks) => ks.some((k) => JSON.stringify(old[k]) !== JSON.stringify(state[k]));
  if (changed('deviceId', 'width', 'height', 'fps')) return openCamera();
  if (changed('bitrate')) reconfigure = true;
  if (changed('mic')) state.mic ? startAudio() : stopAudio();
  applyCamera();
}

// ---------- camera ----------

function stopCamera() {
  loopGen++;
  if (stream) stream.getTracks().forEach((t) => t.stop());
  stream = null; track = null;
}

async function openCamera() {
  stopCamera();
  const v = {
    width: { ideal: state.width || 1920 },
    height: { ideal: state.height || 1080 },
    frameRate: { ideal: state.fps || 30 },
  };
  if (state.deviceId) v.deviceId = { exact: state.deviceId };
  else v.facingMode = { ideal: 'environment' };
  try {
    stream = await navigator.mediaDevices.getUserMedia({ video: v });
  } catch (e) {
    delete v.deviceId; v.facingMode = { ideal: 'environment' };
    try { stream = await navigator.mediaDevices.getUserMedia({ video: v }); }
    catch (e2) { status('Camera blocked: ' + e2.name, false); return; }
  }
  track = stream.getVideoTracks()[0];
  videoEl.srcObject = stream;
  try { await videoEl.play(); } catch {}
  applied = {};
  reconfigure = true;
  await sendCaps();
  applyCamera();
  if (state.mic && !audio) startAudio();
  frameLoop(++loopGen);
}

const MODE_CANDIDATES = [[1280, 720, 30], [1280, 720, 60], [1920, 1080, 30], [1920, 1080, 60], [3840, 2160, 30]];
const CODECS = ['avc1.42E034', 'avc1.42E033', 'avc1.42E028', 'avc1.42001f', 'avc1.4D0034', 'avc1.640034'];

async function encoderConfig(w, h, fps, kbps) {
  const base = { width: w, height: h, framerate: fps, bitrate: kbps * 1000, latencyMode: 'realtime', avc: { format: 'annexb' } };
  for (const hw of ['prefer-hardware', 'no-preference']) {
    for (const codec of CODECS) {
      const cfg = { ...base, codec, hardwareAcceleration: hw };
      try { if ((await VideoEncoder.isConfigSupported(cfg)).supported) return cfg; } catch {}
    }
  }
  return null;
}

async function sendCaps() {
  const devices = (await navigator.mediaDevices.enumerateDevices())
    .filter((d) => d.kind === 'videoinput')
    .map((d, i) => ({ id: d.deviceId, label: prettyLens(d.label, i) }));
  const t = track.getCapabilities ? track.getCapabilities() : {};
  const modes = [];
  for (const [w, h, fps] of MODE_CANDIDATES) {
    if (t.width && t.width.max < w && t.height && t.height.max < w) continue;
    if (t.frameRate && t.frameRate.max < fps - 1) continue;
    if (await encoderConfig(w, h, fps, 8000)) modes.push({ w, h, fps });
  }
  const keep = ['zoom', 'torch', 'exposureMode', 'exposureCompensation', 'iso', 'exposureTime', 'focusMode', 'focusDistance', 'whiteBalanceMode', 'colorTemperature'];
  const tc = {};
  for (const k of keep) if (t[k] !== undefined) tc[k] = t[k];
  caps = { devices, modes, track: tc };
  if (!state.deviceId) {
    const s = track.getSettings();
    if (s.deviceId) {
      state.deviceId = prevApplied.deviceId = s.deviceId;
      conn && conn.send({ t: 'set', v: { deviceId: s.deviceId } });
    }
  }
  panel.update(state, caps);
  conn && conn.send({ t: 'caps', v: caps });
}

function prettyLens(label, i) {
  if (!label) return `Camera ${i + 1}`;
  const front = /front/i.test(label);
  const n = (label.match(/camera2? ?(\d+)/i) || [])[1];
  return `${front ? 'Front' : 'Back'}${n !== undefined ? ' ' + n : ''}`;
}

function desiredConstraints() {
  const t = (caps && caps.track) || {};
  const s = state;
  const g = {};
  if (t.zoom && s.zoom != null) g.zoom = { zoom: Math.min(t.zoom.max, Math.max(t.zoom.min, s.zoom)) };
  if (t.torch) g.torch = { torch: !!s.torch };
  const exp = {};
  const manual = (s.iso > 0 || s.shutter > 0 || s.aeLock) && t.exposureMode && t.exposureMode.includes('manual');
  if (t.exposureMode) exp.exposureMode = manual ? 'manual' : 'continuous';
  if (t.exposureCompensation) exp.exposureCompensation = +s.ev || 0;
  if (manual && t.iso && s.iso > 0) exp.iso = s.iso;
  if (manual && t.exposureTime && s.shutter > 0) exp.exposureTime = s.shutter;
  g.exposure = exp;
  const foc = {};
  if (t.focusMode) {
    const m = s.focus === 'manual' && t.focusMode.includes('manual');
    foc.focusMode = m ? 'manual' : (t.focusMode.includes('continuous') ? 'continuous' : t.focusMode[0]);
    if (m && t.focusDistance && s.focusDistance != null) foc.focusDistance = s.focusDistance;
  }
  g.focus = foc;
  const wb = {};
  if (t.whiteBalanceMode) {
    const m = s.wb === 'manual' && t.whiteBalanceMode.includes('manual');
    wb.whiteBalanceMode = m ? 'manual' : 'continuous';
    if (m && t.colorTemperature) wb.colorTemperature = s.kelvin;
  }
  g.wb = wb;
  return g;
}

function applyCamera() {
  const tr = track;
  if (!tr) return;
  const groups = desiredConstraints();
  applyChain = applyChain.then(async () => {
    for (const [name, c] of Object.entries(groups)) {
      const key = JSON.stringify(c);
      if (applied[name] === key || !Object.keys(c).length || tr !== track) continue;
      try {
        await tr.applyConstraints({ advanced: [c] });
        applied[name] = key;
      } catch (e) {
        console.warn('constraint', name, c, e);
        applied[name] = key; // do not retry a rejected value in a loop
      }
    }
  });
}

// ---------- encode ----------

async function setupEncoder(w, h) {
  configuring = true;
  try {
    if (encoder && encoder.state !== 'closed') { try { await encoder.flush(); } catch {} encoder.close(); }
    const fps = (track && track.getSettings().frameRate) || state.fps || 30;
    const cfg = await encoderConfig(w, h, Math.round(fps), state.bitrate || 8000);
    if (!cfg) { status(`Encoder does not support ${w}×${h}`, false); return; }
    encoder = new VideoEncoder({
      output: onChunk,
      error: (e) => { console.error('encoder', e); reconfigure = true; },
    });
    encoder.configure(cfg);
    encCfg = cfg; encW = w; encH = h;
    needKf = true;
    conn && conn.send({ t: 'codec', v: cfg.codec });
  } finally {
    configuring = false;
    reconfigure = false;
  }
}

function onFrame(frame) {
  const w = frame.displayWidth & ~1, h = frame.displayHeight & ~1;
  if (configuring) return frame.close();
  if (!encoder || encoder.state === 'closed' || reconfigure || w !== encW || h !== encH) {
    frame.close();
    setupEncoder(w, h);
    return;
  }
  // Drop before encoding (safe for the stream) when the link or encoder is behind.
  const maxBuffered = ((state.bitrate || 8000) * 1000 / 8) * 0.15;
  if (!conn.isOpen() || encoder.encodeQueueSize > 2 || conn.buffered() > maxBuffered) return frame.close();
  const now = performance.now();
  const kf = needKf || now - lastKf > 10000;
  if (kf) { needKf = false; lastKf = now; }
  captureTimes.set(frame.timestamp, now * 1000);
  if (captureTimes.size > 120) captureTimes.delete(captureTimes.keys().next().value);
  encoder.encode(frame, { keyFrame: kf });
  frame.close();
}

function onChunk(chunk) {
  const cap = captureTimes.get(chunk.timestamp);
  captureTimes.delete(chunk.timestamp);
  const ts = cap != null ? conn.serverUs(cap) : 0;
  const buf = new Uint8Array(10 + chunk.byteLength);
  buf[0] = 1;
  buf[1] = chunk.type === 'key' ? 1 : 0;
  new DataView(buf.buffer).setBigUint64(2, BigInt(ts));
  chunk.copyTo(buf.subarray(10));
  conn.sendBin(buf.buffer);
  sentFrames++;
}

async function frameLoop(gen) {
  if (!track) return;
  if ('MediaStreamTrackProcessor' in window) {
    const reader = new MediaStreamTrackProcessor({ track }).readable.getReader();
    while (gen === loopGen) {
      let r;
      try { r = await reader.read(); } catch { break; }
      if (r.done) break;
      if (gen !== loopGen) { r.value.close(); break; }
      onFrame(r.value);
    }
    try { reader.cancel(); } catch {}
  } else if ('requestVideoFrameCallback' in HTMLVideoElement.prototype) {
    const cb = (_now, meta) => {
      if (gen !== loopGen) return;
      try { onFrame(new VideoFrame(videoEl, { timestamp: Math.round(meta.mediaTime * 1e6) })); } catch {}
      videoEl.requestVideoFrameCallback(cb);
    };
    videoEl.requestVideoFrameCallback(cb);
  } else {
    status('Browser cannot capture frames', false);
  }
}

// ---------- audio ----------

async function startAudio() {
  if (audio) return;
  let s;
  try {
    s = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true, channelCount: 1 },
    });
  } catch (e) { console.warn('mic', e); return; }
  const at = s.getAudioTracks()[0];
  const a = { stream: s, stop: false };
  audio = a;
  const sendPcm = (f32, rate) => {
    if (!conn || !conn.isOpen() || !state.mic) return;
    const n = f32.length;
    const buf = new ArrayBuffer(13 + n * 2);
    const dv = new DataView(buf);
    dv.setUint8(0, 2);
    dv.setUint32(1, rate);
    dv.setBigUint64(5, BigInt(conn.serverUs(performance.now() * 1000)));
    for (let i = 0; i < n; i++) dv.setInt16(13 + i * 2, Math.max(-1, Math.min(1, f32[i])) * 32767, true);
    conn.sendBin(buf);
  };
  if ('MediaStreamTrackProcessor' in window) {
    const reader = new MediaStreamTrackProcessor({ track: at }).readable.getReader();
    (async () => {
      while (!a.stop) {
        let r;
        try { r = await reader.read(); } catch { break; }
        if (r.done) break;
        const d = r.value;
        const f = new Float32Array(d.numberOfFrames);
        try { d.copyTo(f, { planeIndex: 0, format: 'f32-planar' }); sendPcm(f, d.sampleRate); } catch {}
        d.close();
      }
    })();
  } else {
    const ac = new AudioContext();
    const src = ac.createMediaStreamSource(s);
    const sp = ac.createScriptProcessor(1024, 1, 1);
    sp.onaudioprocess = (e) => sendPcm(e.inputBuffer.getChannelData(0), ac.sampleRate);
    src.connect(sp); sp.connect(ac.destination);
    a.ctx = ac;
  }
}

function stopAudio() {
  if (!audio) return;
  audio.stop = true;
  audio.stream.getTracks().forEach((t) => t.stop());
  if (audio.ctx) audio.ctx.close();
  audio = null;
}

// ---------- preview, stats, power ----------

let lastDraw = performance.now();
function drawLoop(now) {
  requestAnimationFrame(drawLoop);
  if (state.stealth) return; // no GPU work while black
  const dpr = Math.min(2, devicePixelRatio || 1);
  const r = canvas.getBoundingClientRect();
  const W = Math.round(r.width * dpr), H = Math.round(r.height * dpr);
  if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
  shownVp = easeVp(shownVp, clampVp(state), Math.min(0.1, (now - lastDraw) / 1000));
  lastDraw = now;
  drawView(ctx, videoEl, videoEl.videoWidth, videoEl.videoHeight, shownVp, orientationOf(state), W, H, state.grid);
}

function renderStats() {
  const s = serverStats;
  $('#stats').textContent = s && s.streaming ? fmtStats(s).join('  ') : (conn && conn.isOpen() ? 'Waiting for video' : '');
  $('#zoom-badge').textContent = (state.ez || 1).toFixed(1) + 'x';
}

let battery = null;
navigator.getBattery && navigator.getBattery().then((b) => (battery = b)).catch(() => {});
function reportStats() {
  encFps = sentFrames; sentFrames = 0;
  conn && conn.send({
    t: 'pstats',
    v: {
      encFps, codec: encCfg && encCfg.codec, w: encW, h: encH,
      hw: encCfg && encCfg.hardwareAcceleration,
      battery: battery ? Math.round(battery.level * 100) : null,
      charging: battery ? battery.charging : null,
    },
  });
  renderStats();
}

async function requestWakeLock() {
  try { wakeLock = await navigator.wakeLock.request('screen'); } catch {}
}
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'visible' && started) requestWakeLock();
});

if (!window.isSecureContext) {
  $('#intro-note').textContent = 'Open this page via the https:// link shown on the desktop (or http://localhost over USB).';
}
