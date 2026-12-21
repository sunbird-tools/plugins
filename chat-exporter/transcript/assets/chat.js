(() => {
'use strict';
const root = document.documentElement;
const $ = (sel, from = document) => from.querySelector(sel);
const $$ = (sel, from = document) => [...from.querySelectorAll(sel)];
const el = (tag, cls, html) => Object.assign(document.createElement(tag), { className: cls || '', innerHTML: html || '' });
const icon = name => `<svg class="i" aria-hidden="true"><use href="#i-${name}"/></svg>`;
const still = matchMedia('(prefers-reduced-motion:reduce)').matches;

/* Files kept inside the page become blobs once they come near the screen. */
const blobs = new Map();
const blob = id => {
  if (!blobs.has(id)) {
    const data = document.getElementById('d' + id);
    if (!data) return '';
    const raw = atob(data.textContent.trim());
    const bytes = Uint8Array.from(raw, c => c.charCodeAt(0));
    blobs.set(id, URL.createObjectURL(new Blob([bytes], { type: data.dataset.type })));
    data.remove();
  }
  return blobs.get(id);
};
const load = node => { if (node.dataset.m) { node.src = blob(node.dataset.m); delete node.dataset.m; } };

/* Calls back once something comes near the screen. Each chat scrolls by itself, and only an
   observer of that scroller sees past its edge. */
const soon = (margin, then) => {
  const seers = new Map();
  return node => {
    const root = node.closest('.scroll');
    if (!seers.has(root)) {
      const seer = new IntersectionObserver(seen => seen.forEach(({ isIntersecting, target }) => {
        if (isIntersecting) { seer.unobserve(target); then(target); }
      }), { root, rootMargin: margin });
      seers.set(root, seer);
    }
    seers.get(root).observe(node);
  };
};
const near = soon('1200px', load);
$$('[data-m]').forEach(node => node.tagName === 'AUDIO' ? node.closest('[data-player]').addEventListener('pointerenter', () => load(node), { once: true }) : near(node));

/* Code */
if (window.hljs) {
  const paint = soon('600px', node => {
    const lang = node.dataset.lang;
    if (hljs.getLanguage(lang)) node.innerHTML = hljs.highlight(node.textContent, { language: lang, ignoreIllegals: true }).value;
  });
  $$('code[data-lang]').forEach(paint);
}

/* Jumps */
const jump = node => {
  const side = node.closest('.side');
  if (side) open(side);
  node.scrollIntoView({ block: 'center' });
  // Batches above take their real height once drawn, which can move the target.
  requestAnimationFrame(() => node.scrollIntoView({ block: 'center' }));
  node.classList.add('lit');
  setTimeout(() => node.classList.remove('lit'), 2000);
};
const open = side => {
  $$('.side.open').forEach(other => other.classList.remove('open'));
  if (side) side.classList.add('open');
};
const follow = () => {
  const node = location.hash.length > 1 && document.getElementById(decodeURIComponent(location.hash.slice(1)));
  if (!node) return;
  if (node.classList.contains('side')) open(node);
  else if (node.classList.contains('msg')) jump(node);
};

/* Themes */
const themes = [['light', 'Light', '#fbfbfb'], ['ash', 'Ash', '#323339'], ['dark', 'Dark', '#1a1a1e'], ['onyx', 'Onyx', '#000']];
let menu;
const shut = () => { menu?.remove(); menu = null; };
const pick = button => {
  if (menu) return shut();
  menu = el('div', 'menu');
  for (const [id, name, colour] of themes) {
    const item = el('button', '', `<i style="background:${colour}"></i>${name}${root.dataset.theme === id ? icon('check') : ''}`);
    item.type = 'button';
    item.onclick = () => {
      root.dataset.theme = id;
      try { localStorage.setItem('transcript-theme', id); } catch {}
      shut();
    };
    menu.append(item);
  }
  document.body.append(menu);
  const box = button.getBoundingClientRect();
  menu.style.top = box.bottom + 4 + 'px';
  menu.style.left = Math.min(box.left, innerWidth - menu.offsetWidth - 8) + 'px';
};
try {
  const kept = localStorage.getItem('transcript-theme');
  if (themes.some(([id]) => id === kept)) root.dataset.theme = kept;
} catch {}

/* Pictures, large */
let zoomed;
const unzoom = () => { zoomed?.remove(); zoomed = null; };
const zoom = img => {
  unzoom();
  zoomed = el('div', 'zoom');
  const large = el('img');
  large.src = img.currentSrc || img.src;
  large.alt = img.alt;
  const link = el('a', '', icon('open'));
  link.href = large.src;
  link.target = '_blank';
  link.rel = 'noreferrer';
  zoomed.append(large, link, el('button', '', icon('close')));
  zoomed.onclick = event => { if (event.target !== large && !event.target.closest('a')) unzoom(); };
  document.body.append(zoomed);
};

/* Players */
const clock = secs => {
  secs = Math.max(0, Math.round(secs || 0));
  const parts = [Math.floor(secs / 60) % 60, secs % 60];
  if (secs >= 3600) parts.unshift(Math.floor(secs / 3600));
  return parts.map((part, at) => at ? String(part).padStart(2, '0') : part).join(':');
};
let playing;
for (const box of $$('[data-player]')) {
  const media = $('video,audio', box);
  const bar = $('.seek b', box), done = $('.done', box), left = $('[data-left]', box);
  const now = $('[data-now]', box), all = $('[data-all]', box);
  const length = () => Number.isFinite(media.duration) && media.duration || Number(box.dataset.secs) || 0;
  const draw = () => {
    const part = length() ? Math.min(1, media.currentTime / length()) : 0;
    if (bar) bar.style.width = part * 100 + '%';
    if (done) done.style.clipPath = `inset(0 ${100 - part * 100}% 0 0)`;
    if (now) now.textContent = clock(media.currentTime);
    if (all) all.textContent = clock(length());
    if (left) left.textContent = clock(length() - media.currentTime);
    if (!media.paused) requestAnimationFrame(draw);
  };
  const toggle = () => { load(media); media.paused ? media.play().catch(() => {}) : media.pause(); };
  media.addEventListener('play', () => {
    if (playing && playing !== media) playing.pause();
    playing = media;
    box.classList.add('on', 'began');
    box.classList.remove('still');
    draw();
  });
  media.addEventListener('pause', () => { box.classList.remove('on'); box.classList.add('still'); });
  media.addEventListener('ended', () => { media.currentTime = 0; box.classList.remove('began', 'still'); draw(); });
  ['loadedmetadata', 'seeked'].forEach(name => media.addEventListener(name, draw));
  box.addEventListener('click', event => {
    const on = sel => event.target.closest(sel);
    if (on('[data-play]') || event.target === media) toggle();
    else if (on('[data-mute]')) { media.muted = !media.muted; on('[data-mute]').classList.toggle('off', media.muted); }
    else if (on('[data-rate]')) {
      media.playbackRate = { 1: 1.5, 1.5: 2, 2: 1 }[media.playbackRate] || 1;
      on('[data-rate]').textContent = media.playbackRate + 'X';
    } else if (on('[data-full]')) document.fullscreenElement ? document.exitFullscreen() : box.requestFullscreen?.();
  });
  const seek = $('[data-seek]', box);
  const move = event => {
    const area = seek.getBoundingClientRect();
    load(media);
    media.currentTime = Math.min(1, Math.max(0, (event.clientX - area.left) / area.width)) * length();
    draw();
  };
  seek?.addEventListener('pointerdown', event => { seek.setPointerCapture(event.pointerId); move(event); });
  seek?.addEventListener('pointermove', event => { if (seek.hasPointerCapture(event.pointerId)) move(event); });
  draw();
}
if (still) $$('.gif video').forEach(video => { video.autoplay = false; video.pause(); video.controls = true; });

/* Names of things under the pointer */
let tip;
const hide = () => { tip?.remove(); tip = null; };
document.addEventListener('pointerover', event => {
  const node = event.target.closest?.('[title],[data-tip]');
  hide();
  if (!node || node.closest('.sp.hid')) return;
  if (node.title) { node.dataset.tip = node.title; node.setAttribute('aria-description', node.title); node.removeAttribute('title'); }
  tip = el('div', 'tip');
  tip.textContent = node.dataset.tip;
  document.body.append(tip);
  const at = node.getBoundingClientRect(), size = tip.getBoundingClientRect();
  const above = at.top - size.height - 8;
  tip.style.top = (above > 4 ? above : at.bottom + 8) + 'px';
  tip.style.left = Math.max(8, Math.min(innerWidth - size.width - 8, at.left + (at.width - size.width) / 2)) + 'px';
});
document.addEventListener('scroll', () => { hide(); part(); }, true);

/* Who and where */
const copy = async button => {
  try { await navigator.clipboard.writeText(button.dataset.copy); }
  catch {
    const area = el('textarea');
    area.value = button.dataset.copy;
    document.body.append(area);
    area.select();
    document.execCommand('copy');
    area.remove();
  }
  button.innerHTML = icon('check');
  setTimeout(() => { button.innerHTML = icon('copy'); }, 1500);
};
const peopleData = $('#people');
let people, who;
const part = () => { who?.remove(); who = null; };
const leave = () => { part(); $$('.about[open]').forEach(about => { about.open = false; }); };
const meet = node => {
  people ??= JSON.parse(peopleData.textContent);
  const person = people[node.dataset.u];
  leave();
  if (!person) return;
  who = el('div', 'card who');
  // Only those who wrote something have their picture in the file.
  const own = document.querySelector(`img.av[data-u="${CSS.escape(node.dataset.u)}"],img.mini[data-u="${CSS.escape(node.dataset.u)}"]`);
  if (own) {
    load(own);
    const picture = el('img');
    picture.src = own.src;
    picture.alt = '';
    who.append(picture);
  }
  const name = el('h2');
  name.textContent = person.name;
  if (person.app) name.append(Object.assign(el('span', 'tag'), { textContent: 'APP' }));
  who.append(name);
  if (person.handle) who.append(Object.assign(el('p'), { textContent: person.handle }));
  const list = el('dl'), id = el('dd'), button = el('button', '', icon('copy'));
  button.type = 'button';
  button.dataset.copy = person.id;
  button.title = peopleData.dataset.copy;
  id.append(Object.assign(el('code'), { textContent: person.id }), button);
  list.append(Object.assign(el('dt'), { textContent: person.hook ? peopleData.dataset.hook : peopleData.dataset.id }), id);
  who.append(list);
  document.body.append(who);
  const at = node.getBoundingClientRect();
  const left = at.right + 8 + who.offsetWidth < innerWidth ? at.right + 8 : at.left;
  who.style.left = Math.max(8, Math.min(left, innerWidth - who.offsetWidth - 8)) + 'px';
  who.style.top = Math.max(8, Math.min(at.top, innerHeight - who.offsetHeight - 8)) + 'px';
};
$$('.head .name[data-u]').forEach(node => { node.tabIndex = 0; node.setAttribute('role', 'button'); });
const tab = $('link[data-icon]');
if (tab) tab.href = blob(tab.dataset.icon) || tab.href;

/* Search */
const find = $('.find input'), tally = $('.find output');
let hits = [], at = -1, wait, texts;
const show = step => {
  if (!hits.length) return;
  at = (at + step + hits.length) % hits.length;
  tally.textContent = `${at + 1}/${hits.length}`;
  jump(hits[at]);
  mark(hits[at]);
};
const mark = node => {
  if (!window.Highlight || !CSS.highlights) return;
  const ranges = [], want = find.value.trim().toLowerCase();
  const walk = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
  while (walk.nextNode()) {
    const text = walk.currentNode.data.toLowerCase();
    for (let from = text.indexOf(want); from >= 0; from = text.indexOf(want, from + want.length)) {
      const range = new Range();
      range.setStart(walk.currentNode, from);
      range.setEnd(walk.currentNode, from + want.length);
      ranges.push(range);
    }
  }
  CSS.highlights.set('find', new Highlight(...ranges));
};
find?.addEventListener('input', () => {
  clearTimeout(wait);
  wait = setTimeout(() => {
    texts ??= $$('.msg').map(node => [node, node.textContent.toLowerCase()]);
    const want = find.value.trim().toLowerCase();
    hits = want ? texts.filter(([, text]) => text.includes(want)).map(([node]) => node) : [];
    at = -1;
    window.CSS?.highlights?.delete('find');
    tally.textContent = want ? `0/${hits.length}` : '';
    show(1);
  }, 200);
});
find?.addEventListener('keydown', event => {
  if (event.key === 'Enter') show(event.shiftKey ? -1 : 1);
  if (event.key === 'Escape') { find.value = ''; find.dispatchEvent(new Event('input')); find.blur(); }
});

/* Everything clicked */
document.addEventListener('click', event => {
  const on = sel => event.target.closest?.(sel);
  if (menu && !on('.menu') && !on('[data-themes]')) shut();
  const hidden = on('.hid');
  if (hidden) { event.preventDefault(); hidden.classList.remove('hid'); hidden.removeAttribute('role'); hidden.removeAttribute('tabindex'); return; }
  if (on('[data-copy]')) return void copy(on('[data-copy]'));
  if (on('.about')) part();
  else if (!on('.card')) leave();
  const person = on('[data-u]');
  if (person && !person.closest('a')) return meet(person);
  const save = on('[data-save]');
  if (save) { save.href = blob(save.dataset.save); save.removeAttribute('target'); return; }
  if (on('[data-themes]')) return pick(on('[data-themes]'));
  if (on('[data-more]')) return void on('.peek').classList.toggle('short');
  if (on('[data-close]')) { event.preventDefault(); open(); history.replaceState(null, '', location.pathname + location.search); return; }
  if (on('img[data-zoom]')) return zoom(on('img[data-zoom]'));
  const link = on('a[href^="#"]');
  if (link) {
    const node = document.getElementById(decodeURIComponent(link.getAttribute('href').slice(1)));
    if (node?.classList.contains('side')) { event.preventDefault(); open(node); }
    else if (node) { event.preventDefault(); jump(node); }
  }
}, true);
document.addEventListener('keydown', event => {
  if (event.key === 'Escape') { unzoom(); shut(); hide(); leave(); }
  if ((event.key === 'Enter' || event.key === ' ') && event.target.matches?.('.hid,.name[data-u]')) { event.preventDefault(); event.target.click(); }
});
addEventListener('hashchange', follow);
follow();
})();
