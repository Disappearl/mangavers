// Общее состояние окна и связь с движком.

import { ACTIONS, STYLE_KEYS, keyName, keysOf, upgradeKeys } from './keys.js';
import { LOOK, FIT } from './draw.js';
import { ordered, parse, newId } from './script.js';

export const $ = (q, root = document) => root.querySelector(q);

/** Маленький строитель элементов: h('button.btn', {onclick}, 'текст'). */
export function h(tag, props, ...kids) {
  if (props instanceof Node || typeof props !== 'object' || Array.isArray(props)) {
    kids.unshift(props);
    props = null;
  }
  const [name, ...cls] = tag.split('.');
  const e = document.createElement(name || 'div');
  if (cls.length) e.className = cls.join(' ');
  for (const [k, v] of Object.entries(props || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k === 'style') for (const [a, b] of Object.entries(v)) e.style.setProperty(a, b);
    else if (k in e && k !== 'list') e[k] = v;
    else e.setAttribute(k, v === true ? '' : v);
  }
  e.append(...kids.flat(3).filter((x) => x !== null && x !== undefined && x !== false && x !== ''));
  return e;
}
export function icon(name) {
  const t = document.createElement('template');
  t.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true"><use href="#i-${name}"/></svg>`;
  return t.content.firstChild;
}
export const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
export const plural = (n, one, few, many) => {
  const a = n % 100;
  const b = n % 10;
  return `${n} ${a > 10 && a < 20 ? many : b === 1 ? one : b > 1 && b < 5 ? few : many}`;
};

export async function api(path, body, raw) {
  const post = body !== undefined;
  const r = await fetch(`/api/${path}`, post ? { method: 'POST', body: body instanceof Blob || body instanceof Uint8Array ? body : JSON.stringify(body) } : {});
  if (!r.ok) {
    let text = 'Движок не ответил. Перезапустите программу.';
    try {
      text = (await r.json()).error;
    } catch {}
    throw new Error(text);
  }
  return raw ? r.arrayBuffer() : r.json();
}

/** Запрос к открытой главе. Пока он шёл, главу сменили — ответ уже не нужен, вернётся null. */
export async function mine(path, body, c = S.chapter.id) {
  const here = () => S.chapter?.id === c;
  try {
    const v = await api(`${path}${path.includes('?') ? '&' : '?'}c=${c}`, body);
    return here() ? v : null;
  } catch (e) {
    if (here()) throw e;
    return null;
  }
}

export function toast(text, { bad = false, act = null, ms = bad ? 8000 : 3800 } = {}) {
  const e = h(`div.toast${bad ? '.bad' : act ? '' : '.plain'}`, { role: bad ? 'alert' : 'status' }, text);
  if (act) e.append(h('button', { onclick: () => (act[1](), e.remove()) }, act[0]));
  const box = $('#toasts');
  // Новое сообщение сменяет прошлое; ошибки и сообщения с кнопкой ждут своего срока.
  box.querySelectorAll('.toast.plain').forEach((x) => x.remove());
  if (box.children.length > 2) box.firstChild.remove();
  box.append(e);
  setTimeout(() => e.remove(), ms);
}
/** Выполняет действие и показывает ошибку человеку, если она случилась. */
export const tried = (f) => async (...a) => {
  try {
    return await f(...a);
  } catch (e) {
    console.error(e);
    toast(e.message || String(e), { bad: true });
  }
};

export const S = {
  chapter: null, page: 0, pages: [], rows: [], script: [], cur: null, style: null,
  // armed — строку сценария выбрал сам человек: щелчок по занятому баблу заменит в нём текст.
  sel: [], tool: 'type', armed: false, settings: null, hover: null, over: null, compare: false, job: null,
};

export const page = () => S.pages[S.page];
export const texts = (i = S.page) => S.pages[i]?.texts || [];
export const selected = () => texts().filter((t) => S.sel.includes(t.id));
export const styleOf = (id) => S.settings.styles.find((s) => s.id === id) || S.settings.styles.find((s) => s.id === S.settings.main) || S.settings.styles[0];
/** Стиль, вид реплики и её личные отличия — в один вид. */
export const lookOf = (t) => ({ ...LOOK, ...((S.settings.styles.find((s) => s.id === t.style) || { look: t.snap }).look || {}), ...t.look });
export const fitOf = (t) => ({ ...FIT, ...S.settings.fit, ...t?.fit });

// ---------- сохранение ----------

const timers = {};
export function later(key, f, ms = 350) {
  clearTimeout(timers[key]?.id);
  timers[key] = { f, id: setTimeout(() => flush(key), ms) };
}
export async function flush(key) {
  const t = timers[key];
  if (!t) return;
  clearTimeout(t.id);
  delete timers[key];
  await tried(t.f)();
}
export const flushAll = () => Promise.all(Object.keys(timers).map(flush));
addEventListener('pagehide', () => void flushAll());

export const saveSettings = () => later('settings', () => api('settings', S.settings));
export function saveTexts(i = S.page) {
  const list = texts(i).map((t) => ({ ...t, snap: S.settings.styles.find((s) => s.id === t.style)?.look || t.snap }));
  const c = S.chapter.id;
  later(`texts${i}`, () => mine(`page/${i}/texts`, list, c));
}
export function saveChapter() {
  const c = S.chapter.id;
  later('chapter', () => mine('chapter', { script: { rows: S.script, cur: S.cur }, at: S.page }, c));
}

// ---------- сценарий ----------

/** Пересчитывает строки сценария и отметки «уже на странице». */
export function reread() {
  const g = S.settings;
  S.rows = parse(S.script, { styles: g.styles, folders: g.folders, ignore: g.ignore, tags: g.tags, current: S.style });
  const at = new Map();
  S.pages.forEach((p, i) => (p.texts || []).forEach((t) => t.row && at.set(t.row, [i, t.style])));
  // at — страница, где строка уже стоит, set — стиль, которым она там набрана.
  for (const r of S.rows) [r.at, r.set] = at.get(r.id) || [];
}
export const sorted = () => ordered(S.settings.styles, S.settings.folders);
/** Пока открыта папка, у её стилей своя десятка клавиш. */
export const hotKey = () => (S.settings.folder ? 'hotIn' : 'hot');
export const hotOf = (s) => (!S.settings.folder || s.folder === S.settings.folder ? s[hotKey()] : undefined);
export const freeKey = (g = S.settings, dir = '') => STYLE_KEYS.find((k) => !g.styles.some((s) => (dir ? s.folder === dir && s.hotIn === k : s.hot === k)) && !Object.keys(ACTIONS).some((id) => keysOf(g, id).includes(k)));
/** Клавиша действия для подсказок. */
export const keyText = (id) => keysOf(S.settings, id).map(keyName)[0] || '';
export const withKey = (text, id) => (keyText(id) ? `${text} (${keyText(id)})` : text);
export const curRow = () => S.rows.find((r) => r.id === S.cur && r.kind === 'line');
/** Следующая ещё не поставленная реплика после строки id, а если дальше таких нет — первая пропущенная. */
export function nextFree(id) {
  const from = S.rows.findIndex((r) => r.id === id) + 1;
  const free = (r) => r.kind === 'line' && r.at === undefined;
  return S.rows.slice(from).find(free) || S.rows.find(free);
}

/** Номер страницы: из имени файла, если имена пронумерованы, иначе порядковый. */
export function pageNo(i) {
  const nums = S.pages.map((p) => Number(p.name.match(/(\d+)(?!.*\d)/)?.[1] ?? NaN));
  return nums.every((n, k) => n > (k ? nums[k - 1] : -1)) ? nums[i] : i + 1;
}

// ---------- первые настройки ----------

export function firstSettings(old, fonts) {
  const has = (n) => fonts.find((f) => f.cyrillic && [f.name, f.ps].some((x) => x.toLowerCase() === n.toLowerCase()))?.name;
  const first = (...n) => n.map(has).find(Boolean) || has('Comic Sans MS') || fonts.find((f) => f.cyrillic)?.name || fonts[0]?.name || '';
  const st = (name, prefixes, tint, look) => ({ id: newId(), name, folder: '', prefixes, tint, look });
  const base = {
    styles: null, folders: [], folder: '', keys: {}, main: null, fit: { ...FIT }, ignore: ['##'], tags: [],
    brush: 26, engine: 'auto', shape: 'brush', area: 'letters', color: '#ffffff', even: false, free: true, sfx: false,
    open: ['style', 'colors'], swatches: ['#000000', '#ffffff', '#e5484d', '#2f7fd1'],
    out: { format: 'png', quality: 95, texts: true, all: true, orig: true, dir: '' },
  };
  const g = { ...base, ...old, fit: { ...base.fit, ...old?.fit }, out: { ...base.out, ...old?.out } };
  // Рамка стала отдельным инструментом.
  if (g.shape === 'rect') g.shape = 'brush';
  if (!g.styles?.length) {
    const say = first('CCWildWords Regular', 'v_CCWild Words Roman', 'v_EuroComic', 'v_CCYadaYadaYadaInt-Regular');
    g.styles = [
      st('Диалог', ['д:'], '#8fd0ee', { font: say }),
      st('Мысли', ['м:'], '#c3c9ff', { font: first('CCWildWords Italic') || say, italic: !has('CCWildWords Italic') }),
      st('Крик', ['к:'], '#ffb3a6', { font: first('CCWildWords Bold', 'v_BottleRocket BB'), bold: !has('CCWildWords Bold') }),
      st('Рассказчик', ['р:'], '#f2dd9a', { font: first('v_CCYadaYadaYadaInt-Regular', 'v_EuroComic') }),
      st('Звук', ['з:'], '#bfe6b8', { font: first('v_BottleRocket BB', 'CCWildWords Bold Italic'), stroke: 3, shape: false }),
      st('Сноска', ['*:'], '#d8dadd', { font: first('v_Agency FB', 'BravoRG', 'Arial'), caps: false }),
    ];
    g.main = g.styles[0].id;
  }
  upgradeKeys(g);
  if (g.styles.every((s) => s.hot === undefined)) ordered(g.styles, g.folders).forEach((s) => (s.hot = freeKey(g)));
  for (const f of g.folders) {
    const own = ordered(g.styles, g.folders).filter((s) => s.folder === f.id);
    if (own.every((s) => s.hotIn === undefined)) own.forEach((s) => (s.hotIn = freeKey(g, f.id)));
  }
  return g;
}
