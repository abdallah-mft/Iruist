const btn = document.getElementById('theme');
const paint = () => { btn.textContent = document.documentElement.dataset.theme === 'dark' ? 'Light' : 'Dark'; };
btn.onclick = () => {
  const t = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
  document.documentElement.dataset.theme = t;
  localStorage.theme = t;
  paint();
};
paint();

// Linux visitors get the Linux download as the main button.
if (/Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent)) {
  const win = document.getElementById('dl-win'), linux = document.getElementById('dl-linux');
  if (win && linux) {
    win.classList.remove('btn-primary');
    linux.classList.add('btn-primary');
    linux.after(win);
  }
}
