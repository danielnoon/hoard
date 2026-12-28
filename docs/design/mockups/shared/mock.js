// Shared by every mockup. Draws icons, fills placeholder grids. No behaviour beyond that:
// a mockup is a still picture.

// Icons are drawn here, not copied from an icon theme. 16x16, stroked in the text colour.
const ICONS = {
  menu: '<path d="M2 4h12M2 8h12M2 12h12"/>',
  search: '<circle cx="7" cy="7" r="4.5"/><path d="M10.5 10.5 14 14"/>',
  plus: '<path d="M8 3v10M3 8h10"/>',
  minus: '<path d="M3 8h10"/>',
  sidebar: '<rect x="2" y="3" width="12" height="10" rx="2"/><path d="M6 3v10"/>',
  'sidebar-end': '<rect x="2" y="3" width="12" height="10" rx="2"/><path d="M10 3v10"/>',
  left: '<path d="M10 3 5 8l5 5"/>',
  right: '<path d="m6 3 5 5-5 5"/>',
  down: '<path d="m3 6 5 5 5-5"/>',
  up: '<path d="m3 10 5-5 5 5"/>',
  back: '<path d="M13 8H3M7 4 3 8l4 4"/>',
  folder: '<path d="M2 5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/>',
  'folder-new': '<path d="M2 5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/><path d="M8 7.5v4M6 9.5h4"/>',
  tag: '<path d="M2.5 2.5h5l6 6-5 5-6-6z"/><circle cx="5.3" cy="5.3" r=".7"/>',
  inbox: '<path d="m2 9 2-6h8l2 6v4H2z"/><path d="M2 9h3.5l1 2h3l1-2H14"/>',
  trash: '<path d="M3 4.5h10M6 4.5V3h4v1.5M4.5 4.5l.7 8.5h5.6l.7-8.5"/>',
  library: '<rect x="2" y="2" width="5" height="5" rx="1"/><rect x="9" y="2" width="5" height="5" rx="1"/><rect x="2" y="9" width="5" height="5" rx="1"/><rect x="9" y="9" width="5" height="5" rx="1"/>',
  image: '<rect x="2" y="3" width="12" height="10" rx="1.5"/><path d="m2 11 3.5-3.5 3 3 2-2L14 12"/><circle cx="10.5" cy="6.5" r="1"/>',
  play: '<path d="m5 3 8 5-8 5z" fill="currentColor"/>',
  pause: '<path d="M5.5 3.5v9M10.5 3.5v9" stroke-width="2.4"/>',
  volume: '<path d="M2 6h2.5L8 3v10l-3.5-3H2z"/><path d="M10.5 6a3 3 0 0 1 0 4M12 4a6 6 0 0 1 0 8"/>',
  fullscreen: '<path d="M2 6V2h4M10 2h4v4M14 10v4h-4M6 14H2v-4"/>',
  info: '<circle cx="8" cy="8" r="6"/><path d="M8 7.5v4"/><circle cx="8" cy="5" r=".5"/>',
  'more-v': '<g fill="currentColor" stroke="none"><circle cx="8" cy="3" r="1.3"/><circle cx="8" cy="8" r="1.3"/><circle cx="8" cy="13" r="1.3"/></g>',
  close: '<path d="m4 4 8 8M12 4l-8 8"/>',
  check: '<path d="m3 8.5 3.5 3.5L13 4.5"/>',
  sort: '<path d="M4 3v10M1.8 10.6 4 13l2.2-2.4M8.5 4h6M8.5 8h4.5M8.5 12h3"/>',
  upload: '<path d="M8 11V3M4.5 6.5 8 3l3.5 3.5M3 13h10"/>',
  qr: '<rect x="2" y="2" width="5" height="5"/><rect x="9" y="2" width="5" height="5"/><rect x="2" y="9" width="5" height="5"/><path d="M9.5 9.5h2v2h-2zM13 13h1M13.5 9.5v1M9.5 13.5h1"/>',
  camera: '<path d="M2 5h3l1-1.5h4L11 5h3v8H2z"/><circle cx="8" cy="9" r="2.5"/>',
  link: '<path d="M7 9a2.5 2.5 0 0 0 3.5 0l2-2A2.5 2.5 0 0 0 9 3.5l-1 1"/><path d="M9 7a2.5 2.5 0 0 0-3.5 0l-2 2A2.5 2.5 0 0 0 7 12.5l1-1"/>',
  server: '<rect x="2" y="3" width="12" height="4" rx="1"/><rect x="2" y="9" width="12" height="4" rx="1"/><path d="M4.5 5h.01M4.5 11h.01"/>',
  phone: '<rect x="4.5" y="1.5" width="7" height="13" rx="1.5"/><path d="M7 12.5h2"/>',
  settings: '<path d="M2 5h6M13 5h1M2 11h1M8 11h6"/><circle cx="10.5" cy="5" r="1.8"/><circle cx="5.5" cy="11" r="1.8"/>',
  warning: '<path d="M8 2 14.5 13.5h-13z"/><path d="M8 6.5V10"/><circle cx="8" cy="11.8" r=".4"/>',
  refresh: '<path d="M13 8a5 5 0 1 1-1.5-3.5M13 2.5V5.5h-3"/>',
  music: '<path d="M6 12V3.5l7-1.5v8.5"/><circle cx="4.5" cy="12" r="1.5"/><circle cx="11.5" cy="10.5" r="1.5"/>',
  video: '<rect x="2" y="4" width="9" height="8" rx="1.5"/><path d="m11 7 3-2v6l-3-2"/>',
  prev: '<path d="M4 3v10M12 3 6 8l6 5z"/>',
  next: '<path d="M12 3v10M4 3l6 5-6 5z"/>',
  collection: '<rect x="3" y="5.5" width="10" height="7.5" rx="1.5"/><path d="M4.5 3h7"/>',
  smart: '<path d="M2 3h12L9.5 8.5V13l-3-1.5v-3z"/>',
  user: '<circle cx="8" cy="5.5" r="2.5"/><path d="M3 13.5a5 5 0 0 1 10 0"/>',
  pages: '<rect x="5" y="2" width="8" height="10" rx="1"/><path d="M3 5v9h7"/>',
  clock: '<circle cx="8" cy="8" r="6"/><path d="M8 4.5V8l2.5 1.5"/>',
  edit: '<path d="m3 13 1-3.5 7-7L13.5 5l-7 7z"/>',
  offline: '<path d="M4.5 12.5h7a2.5 2.5 0 0 0 .6-4.9A4 4 0 0 0 5 6.2 3.2 3.2 0 0 0 4.5 12.5zM2 2l12 12"/>',
  copy: '<rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M10.5 3.2v-.2a1 1 0 0 0-1-1H3a1 1 0 0 0-1 1v6.5a1 1 0 0 0 1 1h.2"/>',
  paste: '<rect x="3" y="3.5" width="10" height="10.5" rx="1.5"/><path d="M6 3.5V2h4v1.5"/>',
  wifi: '<path d="M2 6.5a9 9 0 0 1 12 0M4.2 9a6 6 0 0 1 7.6 0M6.4 11.4a3 3 0 0 1 3.2 0"/>',
  battery: '<rect x="1.5" y="5" width="11" height="6" rx="1.5"/><path d="M14.5 7v2"/>',
  flash: '<path d="M9 1.5 4 9h3.5L7 14.5 12 7H8.5z"/>',
  subtitles: '<rect x="2" y="3.5" width="12" height="9" rx="1.5"/><path d="M4.5 8h3M9.5 8h2M4.5 10.2h2M8.5 10.2h3"/>',
  'zoom-out': '<circle cx="7" cy="7" r="4.5"/><path d="M10.5 10.5 14 14M5 7h4"/>',
  'zoom-in': '<circle cx="7" cy="7" r="4.5"/><path d="M10.5 10.5 14 14M5 7h4M7 5v4"/>',
  share: '<circle cx="4" cy="8" r="1.7"/><circle cx="12" cy="4" r="1.7"/><circle cx="12" cy="12" r="1.7"/><path d="m5.5 7.2 5-2.5M5.5 8.8l5 2.5"/>',
  rotate: '<rect x="5" y="2.5" width="6" height="11" rx="1.3" transform="rotate(-45 8 8)"/><path d="M11 1.3a5.5 5.5 0 0 1 3.7 3.7M5 14.7A5.5 5.5 0 0 1 1.3 11"/>',
  'select-mode': '<rect x="2.5" y="2.5" width="11" height="11" rx="2.5"/><path d="m5.2 8.3 2 2 3.6-4.3"/>',
  'select-all': '<rect x="2.5" y="2.5" width="4.5" height="4.5" rx="1"/><rect x="9" y="2.5" width="4.5" height="4.5" rx="1"/><rect x="2.5" y="9" width="4.5" height="4.5" rx="1"/><rect x="9" y="9" width="4.5" height="4.5" rx="1"/>',
  'eye-off': '<path d="M2 8s2.2-4 6-4 6 4 6 4-2.2 4-6 4-6-4-6-4z"/><circle cx="8" cy="8" r="1.8"/><path d="m3 13 10-10"/>',
  star: '<path d="m8 2 1.8 3.8 4.2.5-3.1 2.9.8 4.1L8 11.3l-3.7 2 .8-4.1L2 6.3l4.2-.5z"/>',
  // Added for the Windows mockups.
  more: '<circle cx="3.5" cy="8" r=".8" fill="currentColor"/><circle cx="8" cy="8" r=".8" fill="currentColor"/><circle cx="12.5" cy="8" r=".8" fill="currentColor"/>',
  pc: '<rect x="2" y="3" width="12" height="8" rx="1"/><path d="M6 14h4M8 11v3"/>',
  min: '<path d="M2 8h12"/>',
  max: '<rect x="2.5" y="2.5" width="11" height="11" rx="1.5"/>',
  starf: '<path d="m8 2 1.8 3.8 4.2.5-3.1 2.9.8 4.1L8 11.3l-3.7 2 .8-4.1L2 6.3l4.2-.5z" fill="currentColor"/>',
};

for (const el of document.querySelectorAll('i[data-i]')) {
  const body = ICONS[el.dataset.i];
  if (!body) { el.textContent = '?' + el.dataset.i; continue; }
  el.innerHTML = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" ' +
    'stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + body + '</svg>';
}

// <div class="grid" data-tiles="48" data-seed="3" data-loading="40-47"></div> gets placeholder
// tiles after any tiles written by hand. Kinds repeat on a fixed pattern so that a render is
// the same every time.
// A picture is shown whole inside its square, as far as 2:1 either way; a longer one is cut
// to 2:1 from its middle. The last two stand for a panorama and a tall strip after that cut.
const RATIOS = ['4/3', '3/4', '16/9', '1', '2/3', '3/2', '9/16', '5/4', '2/1', '4/3', '1/2'];
for (const grid of document.querySelectorAll('.grid[data-tiles]')) {
  const n = +grid.dataset.tiles, seed = +(grid.dataset.seed || 1);
  const [l0, l1] = (grid.dataset.loading || '9999-9999').split('-').map(Number);
  for (let k = 0; k < n; k++) {
    const j = k * 7 + seed * 13;
    const tile = document.createElement('div');
    tile.className = 'tile' + (k >= l0 && k <= l1 ? ' loading' : '');
    const ph = document.createElement('div');
    ph.className = 'ph';
    ph.style.setProperty('--h', (j * 137) % 360);
    ph.style.setProperty('--l', 58 + (j * 5) % 18 + '%');
    if (!grid.classList.contains('crop') && !tile.classList.contains('loading')) {
      const r = RATIOS[j % RATIOS.length];
      ph.style.aspectRatio = r;
      const [a, b] = r.split('/').map(Number);
      ph.style[a / (b || 1) >= 1 ? 'width' : 'height'] = '100%';
    }
    tile.append(ph);
    let badge = '';
    if (k % 9 === 4) badge = '<i data-i="play"></i>' + (1 + j % 9) + ':' + String(10 + j % 50);
    else if (k % 14 === 8) badge = '<i data-i="music"></i>' + (2 + j % 4) + ':' + String(10 + j % 45);
    else if (k % 17 === 11) badge = '<i data-i="pages"></i>' + (2 + j % 30);
    else if (k % 23 === 6) badge = 'GIF';
    if (badge && !tile.classList.contains('loading')) {
      const b = document.createElement('span');
      b.className = 'badge';
      b.innerHTML = badge;
      tile.append(b);
    }
    grid.append(tile);
  }
  for (const el of grid.querySelectorAll('i[data-i]:empty')) {
    el.innerHTML = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" ' +
      'stroke-linecap="round" stroke-linejoin="round">' + ICONS[el.dataset.i] + '</svg>';
  }
}
