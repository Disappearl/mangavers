// Окно «Чистовика»: запуск, холст под мышкой, клавиши, глава, сохранение, обновление.

import { $, h, icon, S, api, mine, toast, tried, clamp, page, texts, selected, firstSettings, saveSettings, saveChapter, flushAll, reread, curRow, hotOf, keyText, withKey, pageNo, plural } from './state.js';
import { setFonts, findFont, fontReady, render } from './draw.js';
import { view, redraw, toPage, fitPage, zoomAt, pan, textAt, regionAt, local, handles, picture, scene, setOnMove, dropTiles, forgetTexts } from './view.js';
import { edit, caret, word } from './edit.js';
import { comboOf, keysOf } from './keys.js';
import { reconcile } from './script.js';
import { stretch } from './fit.js';
import { lookOf, fitOf } from './state.js';
import * as W from './work.js';
import { paint, paintAll, setGo, setTool, toggleSpots, keysMenu, openPop, closePop, item, fontsChanged, typerStyles } from './panels.js';

const cv = $('#cv');
const el = Object.fromEntries(['bar', 'work', 'start', 'acts', 'chapter', 'rows', 'raw', 'zoom', 'drop', 'update'].map((k) => [k, document.getElementById(k)]));
let info = null;

// ---------- глава ----------

function enter(ch) {
  S.chapter = ch;
  S.pages = ch.pages.map((p) => ({ ...p, texts: p.texts || [] }));
  S.script = ch.script?.rows || [];
  S.page = clamp(ch.at || 0, 0, S.pages.length - 1);
  S.style = S.settings.main;
  S.sel = [];
  S.hover = null;
  S.job = null;
  S.compare = false;
  job();
  view.set = false;
  W.forgetHistory();
  forgetTexts();
  dropTiles();
  reread();
  S.cur = S.rows.some((r) => r.id === ch.script?.cur) ? ch.script.cur : S.rows.find((r) => r.kind === 'line' && r.at === undefined)?.id ?? null;
  if (curRow()?.style) S.style = curRow().style;
  showEditor(false);
  el.start.hidden = true;
  el.work.hidden = false;
  el.acts.hidden = false;
  el.chapter.hidden = false;
  titleBar();
  paintAll();
  // Свёрнутое окно не рисуется, а баблы искать уже можно.
  requestAnimationFrame(fitPage);
  look();
  if (ch.note) toast(ch.note, { bad: true, ms: 20000 });
}
const open = (path, body) => tried(async () => {
  if (el.work.inert || (S.chapter && !(await mayLeave()))) return;
  // Пока движок меняет главу, править старую поздно: правка пропала бы.
  el.work.inert = true;
  looking++;
  try {
    await flushAll();
    enter(await api(path, body));
  } finally {
    el.work.inert = false;
  }
})();

async function pickAndOpen(what) {
  const p = await tried(() => api(`pick/${what}`, 0))();
  if (p?.length) open('open', p);
}
function titleBar() {
  const p = page();
  el.chapter.replaceChildren(h('span', S.chapter.title), h('i', `страница ${S.page + 1} из ${S.pages.length}`), icon('down'));
  document.title = `${S.chapter.title} — Чистовик`;
  el.chapter.title = p.name;
}

/** Переход на страницу; заодно ищет на ней баблы и готовит следующую. */
function go(i) {
  i = clamp(i, 0, S.pages.length - 1);
  if (i === S.page) return;
  S.page = i;
  S.sel = [];
  S.hover = S.over = null;
  scene.stroke = scene.frame = null;
  view.set = false;
  // В сценарии с разбивкой по страницам берём первую свободную реплику этой страницы.
  const no = pageNo(i);
  const first = S.rows.find((r) => r.kind === 'line' && r.page === no && r.at === undefined);
  if (first && !S.armed) W.setCur(first.id);
  saveChapter();
  titleBar();
  fitPage();
  paintAll();
  look();
}
setGo(go);
let looking = 0;
async function look() {
  const my = ++looking;
  await W.detect(S.page);
  // Соседние страницы заранее, по одной, пока человек смотрит на эту.
  for (const i of [S.page + 1, S.page + 2, S.page - 1]) {
    if (my !== looking || S.job !== null) return;
    if (S.pages[i] && !W.known(S.pages[i])) await W.detect(i);
  }
}

// ---------- начало ----------

const when = (s) => {
  const d = new Date(s * 1000);
  const days = Math.floor((new Date().setHours(0, 0, 0, 0) - new Date(d).setHours(0, 0, 0, 0)) / 864e5);
  return days <= 0 ? `сегодня в ${d.toLocaleTimeString('ru', { hour: '2-digit', minute: '2-digit' })}` : days === 1 ? 'вчера' : d.toLocaleDateString('ru', { day: 'numeric', month: 'long' });
};
function startScreen() {
  S.chapter = null;
  for (const k of ['work', 'acts', 'chapter']) el[k].hidden = true;
  el.start.hidden = false;
  document.title = 'Чистовик';
  const lack = info.models.filter((m) => !m.ok && !m.extra);
  const mb = Math.round(lack.reduce((s, m) => s + m.size, 0) / 1e6);
  const get = h('button.btn', { onclick: tried(async () => {
    get.disabled = true;
    try {
      info.models = await api('models', 0);
    } finally {
      get.disabled = false;
    }
    startScreen();
  }) }, `Скачать, ${mb} МБ`);
  get.id = 'get-models';
  const shape = '<svg viewBox="0 0 640 470" aria-hidden="true"><path d="M322 8C500 4 628 82 632 200c4 112-104 196-262 206-28 2-52 1-78-2-34 30-84 52-146 60 26-26 42-52 46-82C78 350 6 286 8 204 11 88 146 12 322 8Z"/></svg>';
  const bubble = h('div.balloon', h('div',
    h('h1', lack.length ? 'Осталось скачать нейросети' : 'Бросьте сюда главу'),
    h('p', lack.length ? 'Это один раз: LaMa для сложного фона и две сети, которые находят баблы и буквы. Дальше всё работает без интернета.' : 'Папка со страницами, картинки или архив ZIP и CBZ. Оригиналы программа не меняет.'),
    h('div.tight', { style: { gap: '10px' } }, lack.length ? get : [h('button.btn', { onclick: () => pickAndOpen('folder') }, 'Выбрать папку'), h('button.btn', { onclick: () => pickAndOpen('files') }, 'Выбрать файлы')])));
  bubble.insertAdjacentHTML('afterbegin', shape);
  const recent = h('section.recent', h('h2', 'Недавние главы'), info.recent.length
    ? info.recent.map((r) => h('div', h('button', { title: r.dir, onclick: () => open('reopen', r.id) }, h('b', r.title), h('small', when(r.touched)),
      h('small', r.gone ? 'Файлов главы на месте нет' : `${plural(r.pages, 'страница', 'страницы', 'страниц')}, очищено ${r.cleaned}, с текстом ${r.typed}`)),
    h('button.icon.small', { title: 'Убрать из списка', 'aria-label': `Убрать «${r.title}»`, onclick: () => forget(r) }, icon('trash'))))
    : h('p', 'Начатые главы появятся здесь, вместе с клином и расставленным текстом.'));
  el.start.replaceChildren(bubble, recent);
}
const forget = tried(async (r) => {
  const say = await ask(`Убрать «${r.title}»?`, [
    r.cleaned + r.typed ? `Клин и расставленный текст этой главы удалятся насовсем: очищено ${r.cleaned}, с текстом ${r.typed}.` : 'Работы в этой главе ещё нет.',
    'Оригиналы и сохранённые картинки останутся.',
  ], [['yes', 'Убрать'], ['no', 'Оставить']]);
  if (say !== 'yes') return;
  info.recent = await api('forget', r.id);
  startScreen();
});
const home = tried(async () => {
  if (!(await mayLeave())) return;
  looking++;
  await flushAll();
  await api('close', 0);
  info = await api('state');
  startScreen();
});

// ---------- мышь на холсте ----------

let drag = null;
let space = false;
const mode = () => (space ? 'hand' : S.tool);

cv.addEventListener('pointerdown', (e) => {
  if (!S.chapter) return;
  const pt = toPage(e);
  // Щелчок внутри правимого текста переставляет курсор, любой другой заканчивает правку.
  const inside = scene.edit && (e.button === 1 || (e.button === 0 && !grip(pt) && textAt(pt)?.id === scene.edit.id));
  if (!inside) cv.focus({ preventScroll: true });
  cv.setPointerCapture(e.pointerId);
  const base = { x: e.clientX, y: e.clientY, pt, moved: false };
  if (e.button === 1 || mode() === 'hand') return void (drag = { ...base, kind: 'pan' });
  if (e.button !== 0 || S.compare) return;
  if (inside) {
    caret(pt, e.shiftKey);
    return void (drag = { ...base, kind: 'caret' });
  }
  if (S.tool === 'type') {
    const one = S.sel.length === 1 && selected()[0];
    if (one) {
      const q = local(one, pt);
      const grip = handles(one).find(([a, b]) => Math.hypot(a - q[0], b - q[1]) < 11 / view.z);
      if (grip) return void (drag = { ...base, kind: grip[2] === 'rot' ? 'rot' : 'size', side: grip[2], t: one, was: structuredClone(one), size: picture(one).pic?.layout.size });
    }
    const t = textAt(pt);
    if (t && !e.shiftKey && W.swaps(t)) return void (drag = { ...base, kind: 'swap', t });
    if (t) {
      if (e.shiftKey) W.select(S.sel.includes(t.id) ? S.sel.filter((x) => x !== t.id) : [...S.sel, t.id]);
      else if (!S.sel.includes(t.id)) W.select([t.id]);
      return void (drag = { ...base, kind: 'move', was: selected().map((x) => [x, x.x, x.y]) });
    }
    return void (drag = { ...base, kind: 'frame', region: regionAt(pt) });
  }
  if (S.tool === 'paint' && e.altKey) return void pipette(pt);
  const g = S.settings;
  const shape = { clean: g.shape, area: 'rect' }[S.tool] || 'brush';
  scene.stroke = { tool: { clean: g.engine, area: g.area === 'all' ? g.engine : 'letters', back: 'restore', paint: 'paint' }[S.tool], shape, r: g.brush, points: [pt], hex: g.color };
  drag = { ...base, kind: 'stroke', region: ['clean', 'area'].includes(S.tool) && regionAt(pt) };
  redraw();
});

// Иначе браузер заберёт у текста клавиатуру.
cv.addEventListener('mousedown', (e) => scene.edit && e.preventDefault());

cv.addEventListener('pointermove', (e) => {
  if (!S.chapter) return;
  const pt = toPage(e);
  scene.cursor = pt;
  if (!drag) {
    const r = ['type', 'clean', 'area'].includes(S.tool) && !S.compare && !space && page().regions.length ? regionAt(pt) : null;
    const over = S.tool === 'type' && textAt(pt);
    const id = over ? null : r?.id ?? null;
    if (id !== S.hover || (over?.id ?? null) !== S.over) {
      S.hover = id;
      S.over = over?.id ?? null;
      paint('hint');
    }
    const cross = S.tool === 'area' || (S.tool === 'clean' && S.settings.shape !== 'brush');
    cv.style.cursor = mode() === 'hand' ? 'grab' : S.tool === 'type' ? grip(pt) || (over ? (W.swaps(over) ? 'pointer' : over.id === scene.edit?.id ? 'text' : 'move') : r ? 'pointer' : 'crosshair') : cross ? 'crosshair' : 'none';
    redraw();
    return;
  }
  const far = Math.hypot(e.clientX - drag.x, e.clientY - drag.y);
  if (!drag.moved && far < 4 && drag.kind !== 'pan' && drag.kind !== 'stroke') return;
  if (far >= 4) drag.moved = true;
  if (drag.kind === 'swap') {
    // Потянули, а не щёлкнули: человек двигает текст, замена не нужна.
    W.select([drag.t.id]);
    drag = { ...drag, kind: 'move', was: [[drag.t, drag.t.x, drag.t.y]] };
  }
  const [dx, dy] = [pt[0] - drag.pt[0], pt[1] - drag.pt[1]];
  if (drag.kind === 'pan') {
    cv.style.cursor = 'grabbing';
    pan(e.movementX, e.movementY);
  } else if (drag.kind === 'caret') caret(pt, true);
  else if (drag.kind === 'move') {
    // Shift держит направление.
    const [ax, ay] = e.shiftKey ? (Math.abs(dx) > Math.abs(dy) ? [dx, 0] : [0, dy]) : [dx, dy];
    W.change(() => drag.was.forEach(([t, x, y]) => ((t.x = x + ax), (t.y = y + ay))), 'move');
  } else if (drag.kind === 'rot') {
    let a = (Math.atan2(pt[0] - drag.t.x, drag.t.y - pt[1]) * 180) / Math.PI;
    if (e.shiftKey) a = Math.round(a / 15) * 15;
    else if (Math.abs(a) < 2.5) a = 0;
    W.change(() => (drag.t.rot = a), 'rot');
  } else if (drag.kind === 'size') resize(pt, e);
  else if (drag.kind === 'frame') scene.frame = [...drag.pt, ...pt];
  else if (drag.kind === 'stroke') {
    const s = scene.stroke;
    const all = e.getCoalescedEvents?.() || [];
    for (const q of all.length ? all : [e]) {
      const p = toPage(q);
      if (s.shape === 'rect') {
        const [a, b] = drag.pt;
        s.points = [[a, b], [p[0], b], p, [a, p[1]]];
      } else {
        const last = s.points.at(-1);
        if (Math.hypot(p[0] - last[0], p[1] - last[1]) > 1.2 / view.z) s.points.push(p);
      }
    }
  }
  redraw();
});

cv.addEventListener('pointerup', (e) => {
  const d = drag;
  drag = null;
  if (!d) return;
  if (d.kind === 'swap') W.replaceText(d.t);
  else if (d.kind === 'move' && !d.moved && !e.shiftKey && S.sel.length === 1) edit(selected()[0], d.pt);
  else if (d.kind === 'frame') {
    const f = scene.frame;
    scene.frame = null;
    if (f && Math.abs(f[2] - f[0]) > 12 && Math.abs(f[3] - f[1]) > 12) W.useFrame(f);
    else if (!d.moved) {
      if (d.region) W.useRegion(d.region, { only: e.ctrlKey });
      else if (S.sel.length) W.select([]);
    }
  } else if (d.kind === 'stroke') {
    const s = scene.stroke;
    scene.stroke = null;
    const dot = !d.moved && s.points.length < 3;
    if (dot && d.region && !d.region.cleaned) W.cleanRegion(d.region, S.tool === 'area' ? 'auto' : S.settings.engine);
    else if (s.shape === 'brush' || (s.points.length > 2 && d.moved)) W.strokeDone(s);
  }
  redraw();
});
cv.addEventListener('pointercancel', () => {
  drag = null;
  scene.stroke = scene.frame = null;
  redraw();
});
cv.addEventListener('pointerleave', () => {
  if (drag) return;
  scene.cursor = null;
  if (S.hover !== null) {
    S.hover = null;
    paint('hint');
  }
  redraw();
});
cv.addEventListener('dblclick', () => scene.edit && word());

function grip(pt) {
  const one = S.sel.length === 1 && selected()[0];
  if (!one) return '';
  const q = local(one, pt);
  const g = handles(one).find(([a, b]) => Math.hypot(a - q[0], b - q[1]) < 11 / view.z);
  return g ? (g[2] === 'rot' ? 'alias' : `${g[2]}-resize`) : '';
}
/** Тянут рамку: буквы меняются вместе с ней. Shift держит пропорции, Alt — середину, галочка заменяет обе клавиши. */
function resize(pt, e) {
  const { was, side, t, size } = drag;
  const { even } = S.settings;
  const { w, h, mx, my, least, most } = stretch(was, side, local(was, pt), e.shiftKey || even, e.altKey || even);
  const a = (was.rot * Math.PI) / 180;
  const fixed = lookOf(was).size;
  W.change(() => {
    t.w = w;
    t.h = h;
    t.x = was.x + mx * Math.cos(a) - my * Math.sin(a);
    t.y = was.y + mx * Math.sin(a) + my * Math.cos(a);
    if (fixed) t.look = { ...was.look, size: Math.max(7, fixed * least) };
    // Растянули одну сторону: буквы могут подрасти, а влезут ли, проверит раскладка.
    else if (size) t.fit = { ...was.fit, max: Math.max(7, size * most) };
  }, 'size');
  paint('look', 'opts');
}
const pipette = tried(async ([x, y]) => {
  const p = page();
  if (x < 0 || y < 0 || x >= p.w || y >= p.h) return;
  const d = new Uint8Array(await api(`page/${S.page}/tile?layer=clean&x=${Math.floor(x)}&y=${Math.floor(y)}&w=1&h=1&rev=${p.rev}&c=${S.chapter.id}`, undefined, true));
  S.settings.color = `#${[...d.slice(0, 3)].map((v) => v.toString(16).padStart(2, '0')).join('')}`;
  saveSettings();
  paint('opts');
});

cv.addEventListener('wheel', (e) => {
  e.preventDefault();
  if (!S.chapter) return;
  const k = e.deltaMode === 1 ? 32 : 1;
  const r = cv.getBoundingClientRect();
  if (e.ctrlKey) zoomAt(view.z * Math.exp((-e.deltaY * k) / 500), e.clientX - r.left, e.clientY - r.top);
  else if (e.altKey && ['clean', 'back', 'paint'].includes(S.tool)) brushBy(e.deltaY < 0 ? 1.12 : 1 / 1.12);
  else if (e.shiftKey) pan(-(e.deltaY || e.deltaX) * k, 0);
  else pan(-e.deltaX * k, -e.deltaY * k);
}, { passive: false });
function brushBy(k) {
  const g = S.settings;
  g.brush = clamp(Math.round(k > 1 ? Math.max(g.brush + 1, g.brush * k) : Math.min(g.brush - 1, g.brush * k)), 2, 160);
  saveSettings();
  paint('opts');
  redraw();
}

cv.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  // На оригинальном скане текста не видно, и меню правило бы его вслепую.
  if (!S.chapter || S.compare) return;
  const pt = toPage(e);
  const t = textAt(pt);
  const r = regionAt(pt, true);
  const kids = [];
  if (t) {
    if (!S.sel.includes(t.id)) W.select([t.id]);
    kids.push(item('Править текст', () => edit(t, pt), { ico: 'pen' }), (t.text.includes('\n') || t.fit?.lines) && item('Разбить на строки заново', () => W.reflow(t), { ico: 'sync' }), item('Копия', W.duplicate, { ico: 'files', note: keyText('copy') }), item('Убрать реплику', W.removeSelected, { ico: 'trash', note: keyText('remove') }));
  }
  if (r) {
    if (t) kids.push(h('hr'));
    const row = curRow();
    kids.push(item(r.off ? 'Включить место' : 'Отключить место', () => W.setOff(r, !r.off), { ico: r.off ? 'plus' : 'close', note: r.off ? 'сейчас отключено' : 'не для реплик' }));
    if (row && !r.off && !W.textOf(r)) kids.push(item('Поставить текущую реплику', () => W.useRegion(r), { ico: 'type' }));
    kids.push(item(r.cleaned ? 'Очистить ещё раз' : 'Только очистить', () => W.cleanRegion(r), { ico: 'clean', note: 'Ctrl+щелчок' }),
      item('Очистить через LaMa', () => W.cleanRegion(r, 'lama')), item('Залить фоном', () => W.cleanRegion(r, 'fill')),
      item('Вернуть оригинал', () => W.restoreRegion(r), { ico: 'back' }));
  }
  if (!kids.length) kids.push(item('Найти баблы заново', () => W.detect(S.page, true)), item('Страница целиком', fitPage, { note: keyText('fit') }));
  openPop({ x: e.clientX, y: e.clientY }, ...kids);
});

// ---------- клавиши ----------

const typing = (e) => /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName) && !['range', 'checkbox', 'color'].includes(e.target.type);
/** Что делает каждое действие из keys.js. Если вернулась функция, она сработает, когда клавишу отпустят. */
const RUN = {
  ...Object.fromEntries(['type', 'area', 'clean', 'back', 'paint', 'hand'].map((k) => [k, () => setTool(k)])),
  pan: () => {
    space = true;
    cv.style.cursor = 'grab';
    return () => {
      space = false;
      cv.style.cursor = '';
    };
  },
  smaller: () => brushBy(1 / 1.15),
  bigger: () => brushBy(1.15),
  orig: () => compare(!S.compare),
  compare: () => {
    compare(true);
    return () => compare(false);
  },
  spots: toggleSpots,
  fit: fitPage,
  full: () => zoomAt(1),
  closer: () => zoomAt(view.z * 1.25),
  farther: () => zoomAt(view.z / 1.25),
  next: () => go(S.page + 1),
  prev: () => go(S.page - 1),
  undo: () => W.step(true),
  redo: () => W.step(false),
  copy: W.duplicate,
  all: () => {
    S.tool = 'type';
    W.select(texts().map((t) => t.id));
    paint('tools');
  },
  remove: W.removeSelected,
  paste: () => pasteScript(),
  save: () => saveMenu(),
  load: () => loadMenu(),
};
/** Зажатые клавиши, которые надо доделать при отпускании. */
const held = new Map();
addEventListener('keydown', (e) => {
  const c = e.code;
  if (c === 'Escape') {
    if (!$('#pop').hidden) return closePop();
    if (!el.raw.hidden) return showEditor(false);
    if (typing(e)) return e.target.blur();
    if (S.chapter && S.sel.length) return W.select([]);
    if (S.chapter && S.armed) return W.unpick();
  }
  if (!S.chapter) return;
  if (el.work.inert) return;
  const ctrl = e.ctrlKey || e.metaKey;
  const combo = comboOf(e);
  // Лишний Shift не мешает одиночной клавише, но Ctrl+Shift+Z — не то же, что Ctrl+Z.
  for (const k of combo ? [combo, combo.replace(/^Shift\+/, '')] : []) {
    const style = el.raw.hidden && S.settings.styles.find((s) => hotOf(s) === k);
    const id = !style && Object.keys(RUN).find((x) => keysOf(S.settings, x).includes(k));
    if (!style && !id) continue;
    // Пока человек печатает, буквы идут в текст.
    if (typing(e) && !(style ? e.altKey : ['save', 'load'].includes(id) && (ctrl || e.altKey))) return;
    e.preventDefault();
    if (style) return W.setStyle(style.id);
    // Долгое нажатие не должно щёлкать переключателем туда-сюда.
    if (e.repeat && ['orig', 'spots'].includes(id)) return;
    const end = RUN[id]();
    if (typeof end === 'function') held.set(c, end);
    return;
  }
  if (typing(e) || ctrl || e.altKey) return;
  if (c.startsWith('Arrow')) {
    e.preventDefault();
    const [x, y] = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[c];
    const k = e.shiftKey ? 10 : 1;
    if (S.sel.length) W.nudge(x * k, y * k);
    else if (y) {
      // Без выделения стрелки листают сценарий.
      const lines = S.rows.filter((r) => r.kind === 'line');
      const at = lines.findIndex((r) => r.id === S.cur);
      if (lines.length) W.pick(lines[clamp(at + y, 0, lines.length - 1)].id);
    } else go(S.page + x);
  }
});
addEventListener('keyup', (e) => {
  held.get(e.code)?.();
  held.delete(e.code);
});
addEventListener('blur', () => {
  held.forEach((end) => end());
  held.clear();
});
function compare(on) {
  if (S.compare === on) return;
  S.compare = on;
  paint('hint');
  redraw();
}

// ---------- сценарий ----------

const setScript = (text) => {
  const had = S.script.length;
  S.script = reconcile(S.script, text);
  reread();
  if (S.armed && curRow()) W.pick(S.cur);
  else if (!curRow() || curRow().at !== undefined) {
    const no = pageNo(S.page);
    const here = S.rows.find((r) => r.kind === 'line' && r.at === undefined && r.page === no);
    W.setCur((here || S.rows.find((r) => r.kind === 'line' && r.at === undefined))?.id);
  } else W.setCur(S.cur);
  if (!had) toast(`В сценарии ${plural(S.rows.filter((r) => r.kind === 'line').length, 'реплика', 'реплики', 'реплик')}. Щёлкайте по баблам.`);
};
async function pasteScript() {
  let text = '';
  try {
    text = await navigator.clipboard.readText();
  } catch {
    showEditor(true);
    return toast('Буфер недоступен. Вставьте текст сюда: Ctrl+V');
  }
  if (!text.trim()) return toast('В буфере нет текста. Скопируйте перевод и попробуйте ещё раз.');
  if (!S.script.length) return setScript(text);
  const old = S.script;
  const cur = S.cur;
  openPop($('#paste'),
    item('Заменить сценарий', () => {
      setScript(text);
      toast('Сценарий заменён', { act: ['Вернуть', () => ((S.script = old), reread(), W.setCur(cur))], ms: 7000 });
    }),
    item('Добавить в конец', () => setScript(`${S.script.map((r) => r.raw).join('\n')}\n${text}`)));
}
function showEditor(on) {
  el.raw.hidden = !on;
  el.rows.hidden = on;
  $('#edit').textContent = on ? 'Готово' : 'Править';
  $('#edit').classList.toggle('quiet', !on);
  if (on) {
    el.raw.value = S.script.map((r) => r.raw).join('\n');
    el.raw.focus();
  }
  if (S.chapter) paint('rows');
}
$('#edit').onclick = () => {
  if (!el.raw.hidden) setScript(el.raw.value);
  showEditor(el.raw.hidden);
};
$('#paste').onclick = pasteScript;
$('#auto-place').onclick = tried(async () => {
  const how = await placeHow();
  if (how !== null) await W.placeAll(how);
});

// ---------- низ: загрузить, автоклин, сохранить ----------

function loadMenu() {
  openPop($('#load'), item('Папка с главой', () => pickAndOpen('folder'), { ico: 'folder' }), item('Картинки или архив', () => pickAndOpen('files'), { ico: 'files' }), h('hr'), item('Недавние главы', home));
}
$('#load').onclick = loadMenu;

$('#batch').onclick = (e) => {
  if (S.job !== null) return void api('cancel', 0);
  const g = S.settings;
  const box = (label, k) => {
    const c = h('input', { type: 'checkbox', checked: g[k], onchange: () => ((g[k] = c.checked), saveSettings()) });
    return h('label.check', c, label);
  };
  const run = (pages) => tried(async () => {
    closePop();
    await flushAll();
    S.job = pages[0];
    try {
      await mine('batch', { pages, free: g.free, sfx: g.sfx });
    } catch (e) {
      S.job = null;
      throw e;
    } finally {
      job(0, pages.length);
    }
  });
  openPop(e.currentTarget, h('div.form',
    h('p', 'Баблы с ровным фоном зальёт цветом, сложные места дорисует LaMa.'),
    box('Текст вне баблов', 'free'), box('Нарисованные звуки', 'sfx'),
    h('div.tight', h('button.btn', { onclick: run(S.pages.map((_, i) => i)) }, S.pages.length > 1 ? `Вся глава, ${S.pages.length} стр.` : 'Очистить'), S.pages.length > 1 && h('button.btn.quiet', { onclick: run([S.page]) }, 'Эта страница'))));
};
function job(done, total) {
  const b = $('#batch');
  if (S.job === null) b.replaceChildren(icon('clean'), 'Автоклин');
  else b.replaceChildren(h('span', `Чищу ${Math.min(done + 1, total)} из ${total}`, h('br'), h('small', { style: { color: 'var(--dim)' } }, 'Остановить')));
  paint('strip');
}

const outDir = () => S.settings.out.dir || `${S.chapter.dir}\\Чистовик`;
function saveMenu() {
  const o = S.settings.out;
  const dir = outDir();
  const seg = (list, k) => {
    const all = list.map(([v, t]) => h('button', { onclick: () => ((o[k] = v), saveSettings(), mark()) }, t));
    const mark = () => {
      all.forEach((b, i) => b.classList.toggle('on', o[k] === list[i][0]));
      if (q) q.hidden = o.format !== 'jpg';
      if (psd) psd.hidden = o.format !== 'psd';
    };
    queueMicrotask(mark);
    return h('div.seg', ...all);
  };
  const val = h('output', `${o.quality}%`);
  const r = h('input', { type: 'range', min: 60, max: 100, value: o.quality, 'aria-label': 'Качество', style: { '--p': `${((o.quality - 60) / 40) * 100}%` }, oninput: () => {
    o.quality = Number(r.value);
    val.textContent = `${o.quality}%`;
    r.style.setProperty('--p', `${((o.quality - 60) / 40) * 100}%`);
    saveSettings();
  } });
  const q = h('div.f', 'Качество', r, val);
  const psd = h('p', 'Для фотошопа: скан, клин и каждая реплика своим слоем, текст можно править.');
  const own = h('input', { type: 'checkbox', checked: o.orig, onchange: () => ((o.orig = own.checked), saveSettings()) });
  openPop($('#save'), h('div.form',
    h('div.f.wide', 'Страницы', seg([[true, 'Вся глава'], [false, 'Эта']], 'all')),
    h('div.f.wide', 'Что', seg([[true, 'С текстом'], [false, 'Только клин']], 'texts')),
    h('label.check', { title: 'Нетронутые сканы лягут в подпапку «Оригинал»' }, own, 'И оригинал рядом'),
    h('div.f.wide', 'Формат', seg([['png', 'PNG'], ['jpg', 'JPG'], ['webp', 'WebP'], ['psd', 'PSD']], 'format')), q, psd,
    h('div.f.wide', 'Папка', h('button.pick', { title: dir, onclick: tried(async () => {
      const p = await api('pick/out', 0);
      if (p) o.dir = p[0];
      saveSettings();
      closePop();
      saveMenu();
    }) }, h('span.path', `\u2066${dir}\u2069`))),
    o.dir && h('button.ghost.small', { onclick: () => ((o.dir = ''), saveSettings(), closePop(), saveMenu()) }, 'Снова в папку главы'),
    h('button.btn', { onclick: () => (closePop(), saveAll(dir)) }, 'Сохранить')));
}
$('#save').onclick = saveMenu;

let saving = false;
const saveAll = tried(async (dir, only) => {
  if (saving) return;
  saving = true;
  const o = S.settings.out;
  const list = only || (o.all ? S.pages.map((_, i) => i) : [S.page]);
  // Больше точек по стороне эти форматы не хранят.
  const most = { webp: 16384, jpg: 65535, psd: 30000 }[o.format];
  const tall = list.map((i) => S.pages[i]).find((p) => Math.max(p.w, p.h) > most);
  const b = $('#save');
  let to = dir;
  const stale = [];
  try {
    if (tall) throw new Error(`Страница ${tall.name} выше ${most} точек, ${{ webp: 'WebP', jpg: 'JPG', psd: 'PSD' }[o.format]} такие не хранит. Выберите ${tall.h > 65535 ? 'PNG' : 'PNG или JPG'}.`);
    await flushAll();
    for (const [n, i] of list.entries()) {
      b.textContent = `${n + 1} из ${list.length}`;
      const typed = only || o.texts;
      const body = o.format === 'psd' ? await psdFile(i, typed) : typed ? await layers(i) : new Uint8Array();
      const mark = print(i);
      const r = await mine(`page/${i}/export?dir=${encodeURIComponent(dir)}&format=${o.format}&quality=${o.quality}${o.orig ? '&orig=1' : ''}`, body);
      if (!r) return;
      to = r.file.slice(0, r.file.lastIndexOf('\\'));
      if (r.stale) stale.push(S.pages[i].name);
      // Без текста страница сохранена не вся, если он на ней есть.
      if (typed || !texts(i).length) {
        S.pages[i].saved = mark;
        await mine(`page/${i}/saved`, mark);
      }
    }
    const old = stale.length ? `. В папке «Оригинал» остались прежние сканы: ${stale.slice(0, 6).join(', ')}${stale.length > 6 ? ` и ещё ${stale.length - 6}` : ''}. Нужны новые — уберите старые и сохраните ещё раз` : '';
    toast(`Сохранено в папку «${to.split('\\').at(-1)}»: ${plural(list.length, 'страница', 'страницы', 'страниц')}${old}`, { act: ['Открыть папку', tried(() => api('reveal', to))], ms: old ? 20000 : 9000 });
    return true;
  } finally {
    saving = false;
    b.replaceChildren(icon('save'), 'Сохранить');
  }
});
/** Реплика на своём месте страницы в её настоящем размере: угол, точки и раскладка. */
function placed(t, l, p) {
  const pic = render(t, l, fitOf(t), p, 1);
  if (!pic) return null;
  const a = (t.rot * Math.PI) / 180;
  const pts = [[0, 0], [pic.w, 0], [0, pic.h], [pic.w, pic.h]].map(([x, y]) => [(pic.x + x) * Math.cos(a) - (pic.y + y) * Math.sin(a), (pic.x + x) * Math.sin(a) + (pic.y + y) * Math.cos(a)]);
  const x0 = Math.max(0, Math.floor(t.x + Math.min(...pts.map((q) => q[0]))));
  const y0 = Math.max(0, Math.floor(t.y + Math.min(...pts.map((q) => q[1]))));
  const x1 = Math.min(p.w, Math.ceil(t.x + Math.max(...pts.map((q) => q[0]))));
  const y1 = Math.min(p.h, Math.ceil(t.y + Math.max(...pts.map((q) => q[1]))));
  if (x1 <= x0 || y1 <= y0) return null;
  const c = new OffscreenCanvas(x1 - x0, y1 - y0).getContext('2d', { willReadFrequently: true });
  c.globalAlpha = l.alpha / 100;
  c.translate(t.x - x0, t.y - y0);
  c.rotate(a);
  c.drawImage(pic.canvas, pic.x, pic.y, pic.canvas.width / pic.k, pic.canvas.height / pic.k);
  return { x: x0, y: y0, canvas: c.canvas, data: c.getImageData(0, 0, x1 - x0, y1 - y0), layout: pic.layout };
}
/** Тексты страницы для движка: место и точки каждого слоя. */
async function layers(i) {
  const p = S.pages[i];
  const out = [];
  for (const t of p.texts) {
    const l = lookOf(t);
    await fontReady(l.font);
    const q = placed(t, l, p);
    if (q) out.push(new Int32Array([q.x, q.y, q.data.width, q.data.height]), q.data.data);
  }
  return new Blob(out);
}
/** Страница слоями для фотошопа. */
async function psdFile(i, typed) {
  const p = S.pages[i];
  const points = async (layer) => new Uint8ClampedArray(await api(`page/${i}/tile?layer=${layer}&x=0&y=0&w=${p.w}&h=${p.h}&c=${S.chapter.id}`, undefined, true));
  const [{ psdOf }, scan, done] = await Promise.all([import('./psd.js'), points('orig'), points('img')]);
  const flat = new OffscreenCanvas(p.w, p.h).getContext('2d', { willReadFrequently: true });
  flat.putImageData(new ImageData(done, p.w, p.h), 0, 0);
  const list = [];
  for (const t of typed ? p.texts : []) {
    const look = lookOf(t);
    await fontReady(look.font);
    const full = placed(t, look, p);
    if (!full) continue;
    flat.drawImage(full.canvas, full.x, full.y);
    const bare = placed(t, { ...look, alpha: 100, stroke: 0, stroke2: 0, shadow: false, glow: 0, grad: false, blur: 0, motion: 0, warp: 'none' }, p);
    list.push({ t, look, ps: findFont(look.font)?.ps || look.font, layout: full.layout, bare, full });
  }
  return psdOf(p, scan, done, flat.getImageData(0, 0, p.w, p.h).data, list);
}

// ---------- несохранённое ----------

/** Отпечаток страницы: картинка и тексты со всем, что меняет их вид. Порядок полей не важен: движок хранит их по-своему. */
function print(i) {
  const p = S.pages[i];
  const s = JSON.stringify([p.cleaned ? p.rev : 0, texts(i).map((t) => [t.text, t.x, t.y, t.w, t.h, t.rot, lookOf(t), fitOf(t)])], (_, v) => (v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([x], [y]) => (x < y ? -1 : 1))) : v));
  let [a, b] = [0xdeadbeef, 0x41c6ce57];
  for (let k = 0; k < s.length; k++) {
    a = Math.imul(a ^ s.charCodeAt(k), 2654435761);
    b = Math.imul(b ^ s.charCodeAt(k), 1597334677);
  }
  return `${(a >>> 0).toString(36)}${(b >>> 0).toString(36)}`;
}
const unsaved = () => S.pages.map((_, i) => i).filter((i) => (S.pages[i].cleaned || texts(i).length) && S.pages[i].saved !== print(i));

/** Вопрос с кнопками; Esc и крестик — последний ответ. */
function ask(title, lines, answers) {
  const box = $('#sure');
  return new Promise((done) => {
    box.replaceChildren(h('h2', title), ...lines.map((t) => h('p', t)),
      h('div.tight', answers.map(([v, text], n) => h('button', { className: n ? 'btn quiet' : 'btn', onclick: () => box.close(v) }, text))));
    box.returnValue = answers.at(-1)[0];
    box.onclose = () => done(box.returnValue);
    box.showModal();
  });
}

/** Можно ли уходить из главы. Спрашивает, если на страницах есть работа, которой нет в файлах. */
async function mayLeave() {
  const list = S.chapter ? unsaved() : [];
  if (!list.length) return true;
  const names = list.slice(0, 6).map((i) => S.pages[i].name).join(', ') + (list.length > 6 ? ` и ещё ${list.length - 6}` : '');
  const say = await ask('Вы уверены?', [
    list.length === 1 ? `Страница ${names} не сохранена в файл.` : `Не сохранены в файлы ${plural(list.length, 'страница', 'страницы', 'страниц')}: ${names}.`,
    'Клин и текст останутся в «Недавних главах», но готовых картинок не будет.',
  ], [['save', 'Сохранить и закрыть'], ['drop', 'Закрыть без сохранения'], ['stay', 'Остаться']]);
  return say === 'drop' || (say === 'save' && (await saveAll(outDir(), list)) === true);
}

// ---------- раскладка по смыслу ----------

/** Чтение корейского появилось позже остальных моделей: без него всё работает как раньше. */
const noKorean = () => info.models.filter((m) => m.file.startsWith('read-korean') && !m.ok);
const noSense = () => info.models.filter((m) => m.extra && !m.ok && !m.file.startsWith('read-korean'));
/** Как раскладывать: true — по смыслу, false — по порядку, null — пока никак. */
async function placeHow() {
  const lack = [...noSense(), ...noKorean()];
  if (S.settings.sense === false) return false;
  if (!lack.length || (!noSense().length && S.settings.korean === false)) return true;
  if (fetching) return toast('Модели ещё скачиваются, ход виден вверху'), null;
  const mb = Math.round(lack.reduce((s, m) => s + m.size, 0) / 1e6);
  if (!noSense().length) {
    const say = await ask('Скачать чтение корейского?', [
      `Программа научилась читать корейский текст. Нужно один раз скачать ещё ${mb} МБ.`,
      'Для японского, английского и китайского ничего не меняется.',
    ], [['get', 'Скачать'], ['skip', 'Не нужно'], ['no', 'Отмена']]);
    if (say === 'get') getSense();
    if (say !== 'skip') return null;
    S.settings.korean = false;
    saveSettings();
    return true;
  }
  const say = await ask('Раскладывать по смыслу?', [
    'Программа прочитает текст в баблах и поставит каждую реплику туда, куда она подходит. Реклама и лишние места останутся пустыми. Понимает японский, английский, китайский и корейский.',
    `Нужно один раз скачать модели, ${mb} МБ. Потом всё работает без интернета.`,
  ], [['get', 'Скачать'], ['order', 'Раскладывать по порядку'], ['no', 'Отмена']]);
  if (say === 'order') {
    S.settings.sense = false;
    saveSettings();
    return false;
  }
  if (say === 'get') getSense();
  return null;
}
const getSense = tried(async () => {
  if (fetching) return;
  fetching = true;
  try {
    updateButton('Скачиваю модели…', { busy: true });
    info.models = await api('models', true);
    S.settings.sense = true;
    saveSettings();
    toast('Модели скачаны, можно раскладывать по смыслу', { act: ['Разложить', () => S.chapter && W.placeAll(true)], ms: 12000 });
  } finally {
    fetching = false;
    if (!hopping) calmUpdate();
  }
});

// ---------- закрытие ----------

let leaving = false;
async function closing(go) {
  if (leaving === 'sure') return go();
  if (leaving) return;
  leaving = true;
  try {
    leaving = (await mayLeave()) && 'sure';
  } catch {
    leaving = false;
  }
  if (leaving) go();
}

// ---------- верх ----------

$('#undo').onclick = () => W.step(true);
$('#redo').onclick = () => W.step(false);
$('#compare').onpointerdown = () => {
  compare(true);
  addEventListener('pointerup', () => compare(false), { once: true });
};
el.chapter.onclick = () => {
  const rtl = S.chapter.rtl;
  const turn = (v) => tried(async () => {
    const fresh = await mine('chapter', { rtl: v });
    if (!fresh) return;
    S.chapter.rtl = v;
    S.pages.forEach((p, i) => Object.assign(p, fresh[i]));
    W.refresh('hint');
    look();
    toast(v ? 'Читаем справа налево' : 'Читаем слева направо');
  });
  openPop(el.chapter,
    item('Справа налево, как манга', turn(true), { on: rtl }), item('Слева направо, как веб-комикс', turn(false), { on: !rtl }), h('hr'),
    item('Открыть папку главы', tried(() => api('reveal', S.chapter.dir)), { ico: 'folder' }), item('Другая глава', home, { ico: 'open' }));
};
$('#settings').onclick = (e) => {
  const g = S.settings;
  const at = e.currentTarget;
  const line = (label, k) => {
    const t = h('input.txt', { value: g[k].join(' '), 'aria-label': label, onchange: () => ((g[k] = t.value.split(/\s+/).filter(Boolean)), saveSettings(), reread(), paint('rows')) });
    return h('div', h('p', label), t);
  };
  const sense = h('input', { type: 'checkbox', checked: g.sense !== false && !noSense().length, onchange: () => {
    g.sense = sense.checked;
    saveSettings();
    if (sense.checked && noSense().length) {
      closePop();
      placeHow();
    }
  } });
  openPop(at, h('div.form', h('h2', 'Сценарий'), line('Строки с таким началом — заметки', 'ignore'), line('Эти метки вырезать из реплик', 'tags'),
    h('h2', 'Раскладка'), h('label.check', sense, 'Ставить реплики по смыслу, а не по порядку'),
    h('h2', 'Клавиши'), h('button.pick', { onclick: () => (closePop(), keysMenu(at)) }, h('span', 'Настроить клавиши')),
    h('h2', 'Программа'), h('p', `Версия ${info.version}. Считает ${S.gpu === false ? 'на процессоре, медленнее обычного' : 'на видеокарте'}.`),
    h('p', ...[...new Set(info.models.map((m) => `${m.title}: ${m.source}`))].flatMap((t) => [t, h('br')]), 'Правила сценария: TyperTools, © 2017 Swirt, MIT')));
};

// ---------- обновление и события движка ----------

/** Кнопка обновления вверху: спокойная, пока новостей нет, и голубая, когда есть что ставить или уже ставится. */
function updateButton(text, { calm, busy, title = '' } = {}) {
  el.update.className = calm ? 'pill calm' : 'pill';
  el.update.disabled = !!busy;
  el.update.title = title;
  delete el.update.dataset.share;
  el.update.replaceChildren(...(calm ? [icon('sync'), h('span', text)] : [text]));
}
const calmUpdate = () => updateButton('Проверить обновление', { calm: true, title: `Сейчас стоит ${info.version}. Новая версия скачается с GitHub и встанет сама` });

let fetching = false;
/** Тихая проверка по часам: только показывает, что вышла новая версия. */
async function checkUpdate() {
  if (fetching) return;
  const u = await api('update');
  if (u?.fresh && !fetching) updateButton(`Обновить до ${u.version}`, { title: u.notes });
}
/** Нажали кнопку: спросить GitHub и сразу скачать всё, чего не хватает. */
el.update.onclick = tried(async () => {
  if (fetching) return;
  fetching = true;
  try {
    updateButton('Проверяю…', { calm: true, busy: true });
    const u = await api('update');
    const extra = S.settings.sense === true;
    if (info.models.some((m) => !m.ok && (extra || !m.extra))) {
      updateButton('Скачиваю модели…', { busy: true });
      info.models = await api('models', extra);
    }
    if (!u?.fresh) return toast(u ? `У вас последняя версия, ${info.version}` : 'На GitHub пока нет ни одного выпуска');
    updateButton('Скачиваю…', { busy: true });
    await api('update', 0);
    await hop();
  } finally {
    fetching = false;
    if (!hopping) calmUpdate();
  }
});
/** Переход на новую версию: всё сохранить, запомнить место и отдать окно новому движку. */
let hopping = false;
async function hop() {
  hopping = true;
  if (S.job !== null || saving) return void setTimeout(hop, 1500);
  await flushAll();
  if (!window.__TAURI__) return location.reload();
  updateButton('Перехожу…', { busy: true });
  await api('switch', 0);
}

let last = '';
async function listen() {
  for (;;) {
    try {
      const r = await api(`events?since=${last}`);
      if (last !== '') r.events.forEach(event);
      last = r.last;
    } catch {
      await new Promise((ok) => setTimeout(ok, 1200));
    }
  }
}
function event(v) {
  if (v.kind === 'reload') return void flushAll().then(() => location.reload());
  if (v.kind === 'next') return void hop();
  if (v.kind === 'error') return toast(v.text, { bad: true });
  if (v.kind === 'device') return void (S.gpu = v.gpu);
  if (v.kind === 'download') {
    const p = `${Math.round(v.share * 100)}%`;
    if (v.what === 'update') {
      el.update.dataset.share = '';
      el.update.style.setProperty('--p', p);
      el.update.textContent = `Скачиваю ${p}`;
    } else if ($('#get-models')) $('#get-models').textContent = `${v.what}: ${p}`;
    else if (fetching) el.update.textContent = `${v.what}: ${p}`;
    return;
  }
  if (!S.chapter || v.c !== S.chapter.id) return;
  if (v.kind === 'reading') {
    if (S.reading) S.reading = `${v.done + 1} из ${v.all}`;
    return paint('hint');
  }
  if (v.kind === 'regions') return W.took2(v.page, v.regions);
  if (v.kind === 'paint' && v.by === 'job') {
    W.jobStep(v);
    return;
  }
  if (v.kind === 'job') {
    S.job = v.page;
    job(v.done, v.total);
  }
  if (v.kind === 'job-end') {
    S.job = null;
    job();
    if (v.fails.length) toast(`Не получилось на ${plural(v.fails.length, 'странице', 'страницах', 'страницах')}: ${v.fails[0].text}`, { bad: true });
    else toast(v.stopped ? 'Остановлено, готовое сохранено' : v.spots ? `Очищено: ${plural(v.spots, 'место', 'места', 'мест')} за ${(v.ms / 1000).toFixed(v.ms < 1e4 ? 1 : 0)} с` : 'Всё уже чисто');
  }
}

// ---------- окно программы ----------

setOnMove(() => {
  el.zoom.replaceChildren(h('button', { title: withKey('Меньше', 'farther'), onclick: () => zoomAt(view.z / 1.25) }, '−'),
    h('button', { title: withKey('Страница целиком', 'fit'), onclick: fitPage }, `${Math.round(view.z * 100)}%`), h('button', { title: withKey('Больше', 'closer'), onclick: () => zoomAt(view.z * 1.25) }, '+'));
});
if (window.__TAURI__) {
  const w = window.__TAURI__.window.getCurrentWindow();
  $('#win').hidden = false;
  $('#win').onclick = (e) => {
    const k = e.target.closest('button')?.dataset.w;
    if (k === 'close') closing(() => w.close());
    else if (k) w[k]();
  };
}
/** Зовёт оболочка: над окном держат файлы или их бросили. */
window.chistovik = {
  hover: (on) => (el.drop.hidden = !on),
  drop: (paths) => {
    el.drop.hidden = true;
    if (paths.length) open('open', paths);
  },
  /** Окно хотят закрыть кнопкой Windows: спросить, если есть что терять. */
  ask: () => {
    api('asking', 0);
    closing(() => window.chistovik.bye());
  },
  /** Окно закрывают: дописать всё и отпустить его. */
  bye: () => flushAll().finally(() => api('bye', 0)),
  /** Новая версия не поднялась, остаёмся на этой. */
  stay: (text) => {
    hopping = false;
    calmUpdate();
    toast(text, { bad: true });
  },
};
addEventListener('contextmenu', (e) => !typing(e) && e.preventDefault());
addEventListener('dragover', (e) => e.preventDefault());
addEventListener('drop', (e) => e.preventDefault());

(async () => {
  const [state, fonts] = await Promise.all([api('state'), api('fonts')]);
  info = state;
  calmUpdate();
  setFonts(fonts, fontsChanged);
  S.settings = firstSettings(state.settings, fonts);
  if (!state.settings.styles) saveSettings();
  listen();
  // Стили из фотошопа берём сами один раз, дальше — по просьбе из меню стилей.
  if (!S.settings.typer) await typerStyles(true).catch(console.error);
  // После перехода на новую версию или сбоя движка окно возвращается в ту же главу.
  const q = new URLSearchParams(location.search);
  const back = q.get('back') || (q.has('crash') && state.recent[0]?.id);
  if (state.chapter) enter(state.chapter);
  else if (back) await open('reopen', back);
  if (!S.chapter) startScreen();
  if (state.broken) toast('Файл настроек был повреждён, стили и настройки начаты заново. Старый лежит рядом: data\\settings.bad', { bad: true, ms: 20000 });
  if (q.has('from') && q.get('from') !== state.version) toast(`Обновлено до ${state.version}, перезапуск не понадобился`, { ms: 6000 });
  if (q.has('crash')) toast('Движок сбился и запущен заново. Сделанное сохранено.', { bad: true });
  if (window.__TAURI__) history.replaceState(null, '', '/');
  setTimeout(() => checkUpdate().catch(() => {}), 4000);
  setInterval(() => checkUpdate().catch(() => {}), 6 * 36e5);
})().catch((e) => {
  console.error(e);
  toast(e.message, { bad: true, ms: 60000 });
});
