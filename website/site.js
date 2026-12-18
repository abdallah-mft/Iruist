const btn = document.getElementById('theme');
const paint = () => { btn.textContent = document.documentElement.dataset.theme === 'dark' ? 'Light' : 'Dark'; };
btn.onclick = () => {
  const t = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
  document.documentElement.dataset.theme = t;
  localStorage.theme = t;
  paint();
};
paint();
