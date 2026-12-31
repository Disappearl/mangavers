// Сценарий: одна строка — одна реплика. Правила взяты из TyperTools (MIT, © 2017 Swirt) и TypeR:
// префикс в начале строки выбирает стиль, «##» — заметка, «//» — стиль прошлой реплики, «Page 3» — граница страницы.

const PAGE = /^\s*[-–—=\s]*(?:(?:page|pg|стр(?:аница)?)\.?\s*№?\s*(\d+)|(\d+)\s*(?:стр(?:аница)?\.?))\s*[-–—=:.\s]*$/i;
const SAME = ['//:', '//'];

/** Стили в том порядке, в каком срабатывают префиксы: вне папок, затем папка за папкой. */
export function ordered(styles, folders) {
  const known = new Set(folders.map((f) => f.id));
  const loose = styles.filter((s) => !known.has(s.folder));
  return loose.concat(...folders.map((f) => styles.filter((s) => s.folder === f.id)));
}

/**
 * Разбирает строки сценария. Стиль, выбранный человеком у самой строки (rows[].style), важнее префикса.
 * rows: [{id, raw, style?}] → [{id, raw, kind: 'line'|'note'|'page'|'blank', text, style, own, prefix, n, page}]
 */
export function parse(rows, { styles = [], folders = [], ignore = ['##'], tags = [], current = null } = {}) {
  const all = ordered(styles, folders).flatMap((s) => (s.prefixes || []).filter(Boolean).map((p) => [p, s.id]));
  const home = styles.find((s) => s.id === current)?.folder;
  const near = home ? all.filter(([, id]) => styles.find((s) => s.id === id).folder === home) : [];
  let n = 0;
  let last = null;
  let page = null;
  return rows.map(({ id, raw, style }) => {
    const row = { id, raw, kind: 'line', text: '', style: null, prefix: '', n: 0, page };
    const mark = raw.match(PAGE);
    if (mark) {
      page = Number(mark[1] || mark[2]);
      return { ...row, kind: 'page', page };
    }
    if (!raw.trim()) return { ...row, kind: 'blank' };
    const note = ignore.find((p) => p && raw.startsWith(p));
    if (note) return { ...row, kind: 'note', prefix: note, text: raw.slice(note.length).trim() };
    const hit = near.find(([p]) => raw.startsWith(p)) || all.find(([p]) => raw.startsWith(p));
    let rest = raw;
    if (hit) {
      [row.prefix, row.style] = hit;
      last = row.style;
    } else {
      const same = SAME.find((p) => raw.startsWith(p));
      if (same) {
        row.prefix = same;
        row.style = last;
      }
    }
    if (style && styles.some((s) => s.id === style)) {
      row.own = true;
      row.style = last = style;
    }
    rest = rest.slice(row.prefix.length);
    for (const t of tags) if (t) rest = rest.split(t).join('');
    row.text = rest.trim();
    if (!row.text) return { ...row, kind: 'blank' };
    row.n = ++n;
    return row;
  });
}

/** «Раз / два» — одна реплика на двух соседних баблах. */
export const halves = (text) => text.split(/\s+\/\s+/).map((s) => s.trim()).filter(Boolean);

/**
 * Собирает найденные места в готовые тексты. bits: [{row, text}] подряд, spots: Map номер куска → место.
 * Кусок без своего места остаётся с соседом из той же реплики; реплика, у которой мест нет совсем, не ставится.
 */
export function glue(bits, spots) {
  const out = [];
  let wait = [];
  bits.forEach((b, n) => {
    if (n && bits[n - 1].row !== b.row) wait = [];
    const last = out.at(-1);
    if (spots.has(n)) out.push({ row: b.row, text: [...wait.splice(0), b.text].join(' '), spot: spots.get(n) });
    else if (last?.row === b.row) last.text += ` ${b.text}`;
    else wait.push(b.text);
  });
  return out;
}

let seed = 0;
export const newId = () => `${Date.now().toString(36)}${(seed++).toString(36)}`;

/**
 * Новый текст сценария поверх старого: неизменённые и поправленные строки сохраняют свой номер и стиль,
 * чтобы расставленные реплики не потеряли связь со сценарием.
 */
export function reconcile(old, text) {
  const next = text.replace(/\r\n?/g, '\n').split('\n');
  while (next.length && !next.at(-1).trim()) next.pop();
  const out = new Array(next.length).fill(null);
  let a = 0;
  let b = 0;
  let aEnd = old.length;
  let bEnd = next.length;
  while (a < aEnd && b < bEnd && old[a].raw === next[b]) out[b++] = old[a++].id;
  while (aEnd > a && bEnd > b && old[aEnd - 1].raw === next[bEnd - 1]) out[--bEnd] = old[--aEnd].id;
  // Середина: наибольшая общая подпоследовательность, а куски одинаковой длины между совпадениями — это правки.
  const w = bEnd - b + 1;
  const h = aEnd - a + 1;
  if (w * h <= 4e6) {
    const t = new Uint16Array(w * h);
    for (let i = h - 2; i >= 0; i--) {
      for (let j = w - 2; j >= 0; j--) {
        t[i * w + j] = old[a + i].raw === next[b + j] ? t[(i + 1) * w + j + 1] + 1 : Math.max(t[(i + 1) * w + j], t[i * w + j + 1]);
      }
    }
    let i = 0;
    let j = 0;
    const gap = (i0, i1, j0, j1) => {
      if (i1 - i0 === j1 - j0) for (let k = 0; k < i1 - i0; k++) out[b + j0 + k] = old[a + i0 + k].id;
    };
    let gi = 0;
    let gj = 0;
    while (i < h - 1 && j < w - 1) {
      if (old[a + i].raw === next[b + j]) {
        gap(gi, i, gj, j);
        out[b + j] = old[a + i].id;
        gi = ++i;
        gj = ++j;
      } else if (t[(i + 1) * w + j] >= t[i * w + j + 1]) i++;
      else j++;
    }
    gap(gi, h - 1, gj, w - 1);
  }
  const style = new Map(old.map((r) => [r.id, r.style]));
  return next.map((raw, k) => ({ id: out[k] ?? newId(), raw, style: style.get(out[k]) }));
}

/** Размер и ширина букв из стиля TyperTools: растянутую высоту переводим в размер, а ширину считаем от неё. */
export function typerSize({ size, horizontalScale: wide, verticalScale: tall }, unit) {
  const up = (tall || 100) / 100;
  return { size: unit === 'pixelsUnit' ? Math.round(size * up) || 0 : 0, width: Math.round((wide || 100) / up) };
}

/** Разметка внутри реплики: **жирный**, *курсив*, ***оба***. Возвращает буквы и их начертание (1 — жирный, 2 — курсив). */
export function markup(text) {
  let s = '';
  const f = [];
  const at = [];
  let on = 0;
  for (let i = 0; i < text.length; ) {
    const stars = text.slice(i).match(/^\*{1,3}/)?.[0].length || 0;
    const bit = [0, 2, 1, 3][stars];
    if (stars && (on & bit) === bit) {
      on &= ~bit;
      i += stars;
    } else if (stars && !(on & bit) && text.indexOf('*'.repeat(stars), i + stars) > i + stars && /\S/.test(text[i + stars] || '')) {
      on |= bit;
      i += stars;
    } else {
      at.push(i);
      s += text[i++];
      f.push(on);
    }
  }
  return { s, f, at };
}

/** Знак переноса, который поставила программа: виден только в конце строки. */
export const SHY = '\u00AD';
export const rowsOf = (text) => text.trimEnd().split('\n').length;

/** Закрепляет строки, какими они видны: lines — [{from, to, soft}] в буквах без звёздочек. */
export function pin(text, lines) {
  const { at } = markup(text);
  let out = '';
  let from = 0;
  lines.slice(1).forEach((next, i) => {
    const { to, soft } = lines[i];
    const p = at[to] + next.from - to;
    const part = text.slice(from, p);
    out += part + (soft ? SHY : '') + (/\n\s*$/.test(part) ? '' : '\n');
    from = p;
  });
  return out + text.slice(from);
}
/** Обратно: строки снова разбивает программа. */
export const unpin = (text) => text.replaceAll(`${SHY}\n`, '').replace(/(?<=\p{L}-)\n(?=\p{L})/gu, '').replace(/\s*\n\s*/g, ' ').trim();
