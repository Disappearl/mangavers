// Действия над страницей: клин, расстановка реплик, правка текста, отмена.

import { S, api, mine, toast, tried, page, texts, selected, styleOf, lookOf, saveTexts, saveChapter, reread, curRow, nextFree, pageNo, plural } from './state.js';
import { redraw, scene, stale, reveal, holds, regionAt } from './view.js';
import { shapeOf } from './fit.js';
import { newId, halves, glue, rowsOf, unpin } from './script.js';

let paintPanels = () => {};
export const setPanels = (f) => (paintPanels = f);
export const refresh = (...what) => {
  paintPanels(...what);
  redraw();
};

// ---------- отмена ----------

const hist = new Map();
const past = (i = S.page) => hist.get(i) || hist.set(i, { undo: [], redo: [] }).get(i);
export const forgetHistory = () => hist.clear();
export const canUndo = () => past().undo.length > 0;
export const canRedo = () => past().redo.length > 0;

const shot = (i = S.page) => ({ texts: JSON.stringify(texts(i)), cur: S.cur, style: S.style });
function back(i, s) {
  S.pages[i].texts = JSON.parse(s.texts);
  S.cur = s.cur;
  S.style = s.style;
  S.sel = S.sel.filter((id) => texts(i).some((t) => t.id === id));
  S.armed = false;
  saveTexts(i);
  saveChapter();
  reread();
}

/** Правку должно быть видно: оригинальный скан уступает место своей странице. */
function show() {
  if (!S.compare) return;
  S.compare = false;
  refresh('hint');
}

/** Меняет тексты и запоминает, как было. Одинаковые правки подряд (ползунок, перетаскивание) — один шаг. */
export function change(f, tag = '', i = S.page) {
  show();
  const h = past(i);
  const top = h.undo.at(-1);
  const same = tag && top?.tag === tag && Date.now() - top.at < 900;
  const before = same ? top.before : shot(i);
  const r = f();
  if (same) {
    top.after = shot(i);
    top.at = Date.now();
  } else h.undo.push({ tag, at: Date.now(), before, after: shot(i), px: false });
  h.redo = [];
  if (h.undo.length > 120) h.undo.shift();
  saveTexts(i);
  reread();
  return r;
}

export const step = tried(async (undo) => {
  const [i, c] = [S.page, S.chapter.id];
  const engine = () => mine(`page/${i}/${undo ? 'undo' : 'redo'}`, 0, c);
  const h = past(i);
  const e = (undo ? h.undo : h.redo).pop();
  if (!e) {
    // После перезапуска окна история картинки ещё жива в движке.
    const v = await engine();
    if (v) took(v);
    else toast(undo ? 'Отменять больше нечего' : 'Возвращать нечего');
    return refresh('hint');
  }
  show();
  const to = undo ? 'redo' : 'undo';
  h[to].push(e);
  const line = e.own && S.script.find((r) => r.id === e.own[0]);
  if (line) line.style = e.own[undo ? 1 : 2];
  if (e.before) back(i, undo ? e.before : e.after);
  refresh('rows', 'look', 'opts', 'hint');
  await e.wait;
  if (e.px && S.chapter?.id === c) {
    const v = await engine();
    if (v) took(v);
    // Движок помнит правки картинки только у последних открытых страниц.
    else if (S.chapter?.id === c) {
      h[to] = h[to].filter((x) => x !== e || x.before);
      toast('Картинку этой страницы отменить уже нельзя. Верните место инструментом «Вернуть».', { ms: 7000 });
    }
  }
  refresh('rows', 'look', 'hint');
});

/** Движок поправил картинку: обновляем плитки, отметки и миниатюру. */
export function took(v) {
  if (!v) return;
  const p = S.pages[v.page];
  if (!p || v.rev <= p.rev) return;
  p.rev = v.rev;
  p.cleaned = true;
  for (const r of p.regions) r.cleaned = v.done.includes(r.id);
  if (v.page === S.page) stale(v.at);
  paintPanels('strip');
}

// Правки картинки идут строго по очереди: в том же порядке их будет отменять движок.
let line = Promise.resolve();
function px(entry, mark, path, body) {
  scene.pending.push(mark);
  redraw();
  const [i, c] = [S.page, S.chapter.id];
  const run = line.then(async () => {
    try {
      const v = await mine(`page/${i}/${path}`, body, c);
      entry.px = !!v;
      took(v);
      // Растр держится, пока не приедут свежие плитки.
      await new Promise((r) => setTimeout(r, 90));
      return v;
    } finally {
      scene.pending.splice(scene.pending.indexOf(mark), 1);
      redraw();
    }
  });
  entry.wait = run.catch(() => {});
  line = entry.wait;
  return run;
}
function remember(entry) {
  const h = past();
  h.undo.push(entry);
  h.redo = [];
  return entry;
}

// ---------- клин ----------

export const cleanRegion = tried(async (r, engine = 'auto') => {
  await px(remember({ px: false }), { page: S.page, region: r }, `clean?engine=${engine}`, [r.id]);
  refresh();
});
export const restoreRegion = tried(async (r) => {
  await px(remember({ px: false }), { page: S.page, region: r }, 'restore', [r.id]);
  refresh();
});
export const strokeDone = tried(async (s) => {
  const color = s.tool === 'paint' ? [1, 3, 5].map((k) => parseInt(s.hex.slice(k, k + 2), 16)) : null;
  const v = await px(remember({ px: false }), { page: S.page, stroke: s }, 'stroke', { tool: s.tool, shape: s.shape === 'brush' ? 'brush' : 'area', r: s.r, points: s.points, color });
  if (v?.whole) toast('Букв внутри не нашлось, поэтому очищено всё выделенное');
  refresh();
});

/** Места найдены и проверены на поля; главы из прошлых версий досматриваются при открытии страницы. */
export const known = (p) => p.detected && p.regions.every((r) => typeof r.margin === 'boolean');
export const detect = tried(async (i = S.page, again = false) => {
  const p = S.pages[i];
  if (!p || (known(p) && !again) || p.finding) return;
  p.finding = true;
  try {
    took2(i, await mine(`page/${i}/detect${again ? '?again=1' : ''}`, 0));
  } finally {
    p.finding = false;
  }
});
/** Отключает место, чтобы реплики туда не вставали; стоящая там реплика возвращается в список. */
export const setOff = tried(async (r, off) => {
  const t = off && textOf(r);
  if (t) change(() => (S.pages[S.page].texts = texts().filter((x) => x !== t)));
  r.off = off;
  if (S.hover === r.id) S.hover = null;
  refresh('rows', 'strip', 'hint', 'opts');
  await mine(`page/${S.page}/off`, { id: r.id, off });
  toast(off ? (t ? 'Место отключено, реплика вернулась в список' : 'Место отключено, реплики сюда не встанут') : 'Место снова включено');
});
export function took2(i, regions) {
  const p = S.pages[i];
  if (!p || !regions) return;
  p.regions = regions;
  p.detected = true;
  if (i === S.page) refresh('opts', 'hint');
}

// ---------- расстановка ----------

/** Место, где реплика стоит сейчас: из своего бабла её могли перетащить в другой. */
function home(t) {
  const [at, own] = [[t.x, t.y], page().regions.find((r) => r.id === t.region)];
  return own && holds(own, at) ? own : regionAt(at, true);
}
export const textOf = (r) => texts().find((t) => home(t) === r);

function put(row, box, region, text = row.text) {
  const style = styleOf(row.style);
  const t = { id: newId(), text, row: row.id, region: region ?? null, style: style.id,
    // Звук занимает своё место целиком, ограничение кегля речи его не касается.
    big: page().regions.some((r) => r.id === region && r.kind === 'sfx') || undefined,
    look: {}, fit: {}, rot: 0, ...box };
  texts().push(t);
  return t;
}

/** Делает строку текущей; её префикс выбирает стиль. */
export function setCur(id) {
  S.armed = false;
  S.cur = id ?? null;
  const r = curRow();
  if (r) S.style = styleOf(r.style).id;
  saveChapter();
  refresh('rows', 'styles', 'look', 'hint');
}

/** Человек сам выбрал строку, свободную или уже стоящую: дальше ставим именно её. */
export function pick(id) {
  S.sel = [];
  setCur(id);
  S.armed = true;
  refresh('opts');
}
export function unpick() {
  S.armed = false;
  refresh('hint');
}
/** Заменит ли щелчок этот текст выбранной репликой. */
export const swaps = (t) => {
  const row = S.armed && t && curRow();
  return row && (t.row !== row.id || t.text !== row.text) ? row : null;
};

/** Ставит выбранную реплику вместо другой. Вытесненная берётся в руку, чтобы сдвиг правился подряд. */
export function replaceText(t) {
  const row = curRow();
  const old = t.row;
  change(() => {
    const style = styleOf(row.style).id;
    if (style !== t.style) t.look = {};
    // Строки и предел букв подгоняли под прежние слова.
    if (t.fit?.lines === rowsOf(t.text)) delete t.fit.lines;
    if (t.fit) delete t.fit.max;
    Object.assign(t, { text: row.text, row: row.id, style });
    S.sel = [];
  });
  const out = S.rows.find((r) => r.id === old && r.kind === 'line' && r.at === undefined);
  if (out) {
    pick(out.id);
    toast('Заменено. Теперь выбрана реплика, которая стояла здесь');
  } else advance(row);
  past().undo.at(-1).after = shot();
  refresh('rows', 'look', 'strip', 'hint');
}

function advance(row) {
  reread();
  const n = nextFree(row.id);
  setCur(n?.id);
  if (!n) toast('Все реплики сценария расставлены');
}

/** Главный жест: щёлкнул по баблу — он очистился, встала текущая реплика, список перешёл к следующей. */
export const useRegion = tried(async (r, { only = false } = {}) => {
  const has = textOf(r);
  if (has && !only) return swaps(has) ? replaceText(has) : select([has.id]);
  const row = only ? null : curRow();
  if (!row && r.cleaned) {
    if (!only) toast(S.script.length ? 'Выберите реплику в списке слева' : 'Место уже чистое. Вставьте текст перевода слева, и реплики встанут по щелчку.');
    return;
  }
  const entry = remember({ px: false });
  if (row) {
    entry.before = shot();
    const t = put(row, shapeOf(r), r.id);
    S.sel = [t.id];
    advance(row);
    entry.after = shot();
    saveTexts();
    refresh('rows', 'look', 'strip');
  }
  if (!r.cleaned) await px(entry, { page: S.page, region: r }, 'clean?engine=auto', [r.id]);
  refresh();
});

/** Реплика в рамку, нарисованную рукой. */
export function useFrame([a, b, c, d]) {
  const row = curRow();
  const box = { x: (a + c) / 2, y: (b + d) / 2, w: Math.abs(c - a), h: Math.abs(d - b), shape: null };
  change(() => {
    const t = row ? put(row, box) : put({ text: 'Текст', id: null, style: S.style }, box);
    S.sel = [t.id];
  });
  if (row) {
    advance(row);
    past().undo.at(-1).after = shot();
  }
  refresh('rows', 'look', 'strip');
}

/** Подбор мест по смыслу: движок читает оригинал в баблах и сравнивает с переводом. */
async function bySense(i, rows, open, loud) {
  const bits = rows.flatMap((row) => halves(row.text).map((text) => ({ row, text })));
  S.reading = true;
  refresh('hint');
  try {
    const r = await mine(`page/${i}/fit`, { lines: bits.map((b) => ({ text: b.text, loud: loud(b.row) })), spots: open.map((o) => o.id) });
    return r && glue(bits, new Map(r.pairs.map(([n, id]) => [n, open.find((o) => o.id === id)])));
  } finally {
    S.reading = null;
    refresh('hint');
  }
}

/** Раскладывает реплики по свободным местам страницы: по смыслу или просто в порядке чтения. */
export const placeAll = tried(async (sense) => {
  if (S.reading) return;
  const i = S.page;
  await detect(i);
  const free = S.rows.filter((r) => r.kind === 'line' && r.at === undefined);
  const paged = S.rows.some((r) => r.kind === 'page');
  const from = S.rows.findIndex((r) => r.id === S.cur);
  const no = pageNo(i);
  const rows = paged ? free.filter((r) => r.page === no) : free.filter((r) => S.rows.indexOf(r) >= Math.max(0, from));
  if (!rows.length) return toast(!S.script.length ? 'Сначала вставьте текст перевода' : paged ? `В сценарии нет свободных реплик для страницы ${no}` : 'Свободных реплик не осталось');
  const open = page().regions.filter((r) => !r.off && !textOf(r));
  // Звуки ложатся на звуки, речь — в баблы и подписи: так одна лишняя строка не сдвинет всю страницу.
  const loud = (r) => /звук|sfx|sound/i.test(styleOf(r.style)?.name || '');
  let pairs;
  let left = 0;
  if (sense && open.length) {
    // Сценарий без номеров страниц может быть на всю главу, а сюда подходит только ближайшее.
    const near = paged ? rows : rows.slice(0, open.length + 6);
    const found = await bySense(i, near, open, loud);
    if (!found || S.page !== i) return;
    if (!found.length) return toast(paged ? 'Похоже, реплики под этим номером от другой страницы' : 'Похоже, этот текст от другой страницы', { act: ['Разложить по порядку', () => placeAll(false)], ms: 9000 });
    left = paged ? near.length - new Set(found.map((f) => f.row)).size : 0;
    pairs = found.map((f) => [f.row, f.spot, f.text]);
  } else pairs = [true, false].flatMap((x) => {
    const line = rows.filter((r) => loud(r) === x);
    const spot = open.filter((r) => (r.kind === 'sfx') === x);
    return line.slice(0, spot.length).map((r, k) => [r, spot[k]]);
  });
  if (!pairs.length) return toast('На странице нет свободных мест для этих реплик');
  pairs.sort((a, b) => S.rows.indexOf(a[0]) - S.rows.indexOf(b[0]));
  const entry = remember({ px: false, before: shot() });
  for (const [row, spot, text] of pairs) put(row, shapeOf(spot), spot.id, text);
  S.sel = [];
  advance(pairs.at(-1)[0]);
  // Оставшуюся реплику человек поставит сам: она уже выбрана слева.
  if (left) setCur(rows.find((r) => S.rows.find((x) => x.id === r.id)?.at === undefined)?.id ?? S.cur);
  entry.after = shot();
  saveTexts();
  refresh('rows', 'look', 'strip');
  const speech = open.filter((r) => r.kind !== 'sfx').length;
  const said = rows.filter((r) => !loud(r)).length;
  const n = new Set(pairs.map((p) => p[0])).size;
  if (left) toast(`Расставлено по смыслу: ${n}. ${left > 1 ? `Не нашли места: ${left}, первая из них выбрана слева.` : 'Одной места не нашлось, она выбрана слева.'}`, { ms: 7000 });
  else if (sense) toast(`Расставлено по смыслу: ${plural(n, 'реплика', 'реплики', 'реплик')}`);
  else if (paged && said !== speech) toast(`Расставлено ${pairs.length}. Реплик на странице ${said}, а мест ${speech}: проверьте порядок.`, { ms: 6500 });
  else toast(`Расставлено: ${plural(pairs.length, 'реплика', 'реплики', 'реплик')}`);
  const dirty = pairs.map((p) => p[1]).filter((r) => !r.cleaned);
  if (dirty.length) {
    const marks = dirty.slice(1).map((region) => ({ page: i, region }));
    scene.pending.push(...marks);
    try {
      await px(entry, { page: i, region: dirty[0] }, 'clean?engine=auto', dirty.map((r) => r.id));
    } finally {
      scene.pending = scene.pending.filter((m) => !marks.includes(m));
    }
  }
  refresh();
});

// ---------- тексты ----------

export function select(ids) {
  S.sel = ids;
  S.armed = false;
  const t = selected()[0];
  if (t) S.style = t.style;
  refresh('look', 'styles', 'opts', 'hint');
}
export function removeSelected() {
  if (!S.sel.length) return;
  change(() => {
    page().texts = texts().filter((t) => !S.sel.includes(t.id));
    S.sel = [];
  });
  if (!curRow()) setCur(S.rows.find((r) => r.kind === 'line' && r.at === undefined)?.id);
  refresh('rows', 'look', 'strip', 'opts', 'hint');
}
export function duplicate() {
  const list = selected();
  if (!list.length) return;
  change(() => {
    const copies = list.map((t) => ({ ...structuredClone(t), id: newId(), row: null, region: null, x: t.x + 24, y: t.y + 24 }));
    texts().push(...copies);
    S.sel = copies.map((t) => t.id);
  });
  refresh('look', 'strip');
}
export function nudge(dx, dy) {
  change(() => selected().forEach((t) => ((t.x += dx), (t.y += dy))), 'nudge');
  redraw();
}
export function editText(value) {
  change(() => selected().forEach((t) => {
    // Строки, закреплённые правкой на странице, остаются за человеком.
    if (t.fit?.lines === rowsOf(t.text)) t.fit.lines = rowsOf(value);
    t.text = value;
  }), 'text');
  redraw();
}
function loose(t) {
  t.text = unpin(t.text);
  if (t.fit) delete t.fit.lines;
}
/** Снова разбивает реплику на строки сама. */
export function reflow(t) {
  change(() => loose(t));
  refresh('look', 'opts');
}
export function setStyle(id) {
  const list = selected();
  if (!list.length && curRow()) return setRowStyle(S.cur, id);
  S.style = id;
  if (list.length) {
    change(() => list.forEach((t) => {
      t.style = id;
      t.look = {};
    }));
  }
  reread();
  refresh('styles', 'look', 'hint', 'rows');
}
/** Стиль одной строки сценария, null — снова по префиксу. Если реплика уже стоит на странице, меняется и там. */
export function setRowStyle(id, style) {
  const line = S.script.find((r) => r.id === id);
  const own = [id, line.style, style || undefined];
  line.style = own[2];
  reread();
  const row = S.rows.find((r) => r.id === id);
  const to = styleOf(row.style).id;
  change(() => {
    texts(row.at).forEach((t) => t.row === id && Object.assign(t, { style: to, look: {} }));
    if (id === S.cur) S.style = to;
  }, '', row.at);
  // Отмена возвращает стиль и строке сценария.
  past(row.at).undo.at(-1).own = own;
  saveChapter();
  refresh('styles', 'look', 'hint', 'rows');
}

/** Правка вида: у выделенной реплики — своя, без выделения — сам стиль. */
export function setLook(k, v) {
  const list = selected();
  if (list.length) {
    change(() => list.forEach((t) => {
      const base = lookOf({ ...t, look: {} });
      if (base[k] === v) delete t.look[k];
      else t.look[k] = v;
    }), `look-${k}`);
  } else styleOf(S.style).look[k] = v;
}
/** Личный вид реплики становится видом стиля: меняются все реплики этого стиля. */
export function lookToStyle(t) {
  const s = S.settings.styles.find((x) => x.id === t.style);
  if (!s) return;
  s.look = { ...s.look, ...t.look };
  change(() => selected().forEach((x) => x.style === s.id && (x.look = {})));
}
export function setFit(k, v) {
  const list = selected();
  if (list.length) {
    change(() => list.forEach((t) => {
      // Просят другие строки, а эти закреплены правкой на странице: отпускаем.
      if (['hyph', 'lines'].includes(k) && t.text.includes('\n')) loose(t);
      (t.fit ||= {})[k] = v;
    }), `fit-${k}`);
  } else S.settings.fit[k] = v;
}

/** Щелчок по уже поставленной реплике в списке: перейти к ней на страницу. */
export function showPlaced(row, go) {
  const at = row.at;
  if (at === undefined) return;
  if (at !== S.page) go(at);
  const t = texts().find((x) => x.row === row.id);
  if (t) {
    select([t.id]);
    reveal(t.x, t.y);
  }
}

/** Пакетный клин поправил страницу: отменять его можно так же, как свои правки. */
export function jobStep(v) {
  const h = past(v.page);
  h.undo.push({ px: true });
  h.redo = [];
  took(v);
  refresh('hint');
}
