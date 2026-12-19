// A stand-in phone for tests: connects to Iruist over the USB port (as `adb reverse` would)
// and sends an H.264 Annex B file as live video, looping, for a number of seconds.
// Usage: node fake-phone.mjs <file.h264> <seconds>
// The file needs an access unit delimiter before each picture (x264: aud=1).
import fs from 'node:fs';

const [file, secs = '10'] = process.argv.slice(2);
const data = fs.readFileSync(file);
const isStart = (i) => data[i] === 0 && data[i + 1] === 0 && data[i + 2] === 1;
const starts = [];
for (let i = 0; i + 4 < data.length; i++) {
  if (isStart(i) && (data[i + 3] & 31) === 9) starts.push(i > 0 && data[i - 1] === 0 ? i - 1 : i);
}
const units = starts.map((s, k) => data.subarray(s, starts[k + 1] ?? data.length));
const isKey = (au) => {
  for (let i = 0; i + 3 < au.length; i++) if (au[i] === 0 && au[i + 1] === 0 && au[i + 2] === 1 && (au[i + 3] & 31) === 5) return true;
  return false;
};
console.log(`fake phone: ${units.length} pictures from ${file}`);

const ws = new WebSocket('ws://127.0.0.1:47822/ws?role=phone&name=TestPhone');
ws.binaryType = 'arraybuffer';
ws.onerror = (e) => { console.error('fake phone: connection failed', e.message ?? ''); process.exit(1); };
ws.onopen = () => {
  ws.send(JSON.stringify({ t: 'codec', v: 'avc1.640028' }));
  let n = 0;
  const timer = setInterval(() => {
    const au = units[n++ % units.length];
    // Media packet: kind 1 (video), flags (bit 0: keyframe), 8 bytes of timestamp, picture.
    const pkt = new Uint8Array(10 + au.length);
    pkt[0] = 1;
    pkt[1] = isKey(au) ? 1 : 0;
    pkt.set(au, 10);
    ws.send(pkt);
  }, 33);
  setTimeout(() => { clearInterval(timer); ws.close(); setTimeout(() => process.exit(0), 300); }, Number(secs) * 1000);
};
