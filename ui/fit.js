// Подбор текста под бабл: кегль, строки и переносы вместе, чтобы реплика сразу вставала ровной формой.
// Считает в долях кегля, поэтому не зависит от браузера и проверяется тестами.

const V = 'аеёиоуыэюяіїєaeiouy';
const C = 'бвгґджзклмнпрстфхцчшщbcdfghjklmnpqrstvwxz';
const RULES = [
  [/[йьъ][а-яёіїєґ]{2}/gi, 1],
  [new RegExp(`[${V}][${V}][а-яёіїєґa-z]`, 'gi'), 1],
  [new RegExp(`[${V}][${C}][${C}][${V}]`, 'gi'), 2],
  [new RegExp(`[${C}][${V}][${C}][${V}]`, 'gi'), 2],
  // Три согласных: «сес-тра», «рас-плата», но «импорт-ный».
  [new RegExp(`[${V}][${C}][бпвфгкдтbpvfgkdtc][рлrl][${V}]`, 'gi'), 2],
  [new RegExp(`[${V}][${C}](?![бпвфгкдтbpvfgkdtc][рлrl])[${C}][${C}][${V}]`, 'gi'), 3],
  [new RegExp(`[${V}][${C}][${C}][${C}][${C}][${V}]`, 'gi'), 3],
];

/** Места, где слово можно перенести: не меньше трёх букв с каждой стороны, «за-цепило» и «поху-же» режут глаз. */
export function breaks(word) {
  const from = word.search(/[a-zа-яёіїєґ]/i);
  const core = word.match(/[a-zа-яёіїєґ]+/i)?.[0] || '';
  const out = new Set();
  for (const [re, at] of RULES) {
    re.lastIndex = 0;
    for (let m; (m = re.exec(core)); re.lastIndex = m.index + 1) {
      const k = m.index + at;
      if (k >= 3 && core.length - k >= 3) out.add(from + k);
    }
  }
  return [...out].sort((a, b) => a - b);
}

// Предлог, союз или «не» в конце строки отрывается от своего слова, как и короткое начало новой фразы: «Прости. Я / не хотел».
const LINK = /^[«„"“(]*(а|в|и|к|о|с|у|я|і|й|з|во|до|за|из|ко|на|не|ни|но|об|от|по|со|та|без|від|для|или|как|над|під|под|при|про|что|що|як|a|i|in|of|on|to|and|for|the)$/i;
const OPEN = /[.,!?…:;–—-]\s+[«„"“(]*[а-яёіїєґa-z]{1,3}$/i;
// Частица держится за слово перед ней.
const TAIL = /^\s+(же|бы|ли|ж|б)(?![а-яё])/i;
// «кто-то»: после дефиса остался огрызок.
const STUB = /^[а-яёіїєґa-z]{1,2}(?![а-яёіїєґa-z])/i;

/**
 * Режет текст на неделимые куски. measure(from, to) — ширина куска в долях кегля.
 * after — что стоит за куском: space, soft (перенос со знаком), hard (дефис самого слова), para (новая строка), end.
 * bad — насколько плохо кончить на нём строку.
 */
export function atoms(s, measure, soft) {
  const out = [];
  // Тире не начинает строку: держится за слово перед ним, а в начале реплики — за слово после.
  const re = /\n|(?:(?<=^|\n)[–—-][ \t]+)?[^\s\n]+(?:[ \t]+[–—-](?=\s|$))?/g;
  for (let m; (m = re.exec(s)); ) {
    if (m[0] === '\n') {
      // Второй перенос подряд — пустая строка.
      if (!out.length || out.at(-1).after === 'para') out.push({ from: m.index, to: m.index, w: 0, n: 0, bad: 0 });
      out.at(-1).after = 'para';
      continue;
    }
    const cuts = [];
    for (const d of m[0].matchAll(/[a-zа-яё]-(?=[a-zа-яё])/gi)) cuts.push([d.index + 2, 'hard']);
    if (soft && !cuts.length) for (const k of breaks(m[0])) cuts.push([k, 'soft']);
    let from = 0;
    for (const [k, after] of [...cuts, [m[0].length, 'space']]) {
      const a = m.index + from;
      const b = m.index + k;
      const bad = { soft: 0.4, hard: STUB.test(s.slice(b)) ? 0.32 : 0.08, space: 0.16 * (LINK.test(m[0]) + OPEN.test(s.slice(0, b)) + TAIL.test(s.slice(b))) }[after];
      out.push({ from: a, to: b, w: measure(a, b), n: b - a, after, bad });
      from = k;
    }
  }
  while (out.length && !out.at(-1).n) out.pop();
  if (out.length) out.at(-1).after = 'end';
  return out;
}

// Чем платим за некрасивое: BEND — насколько крайние строки короче средней, ASPECT — за столбик или полосу вместо
// пятна, SIZE — за уменьшение букв. Перенос и плохой конец строки оценивает atoms.
const [BEND, ASPECT, SIZE] = [0.3, 0.07, 0.5];

/**
 * Лучшая разбивка кусков на строки. wide — сколько места в строке, aim — какой длины ей лучше быть.
 * Возвращает номера последних кусков строк.
 */
function split(A, wide, aim, size, sp, hy, limit) {
  const n = wide.length;
  const m = A.length;
  const k = limit + 1;
  const top = Math.max(...aim);
  // cost[i] — лучшая цена, когда первые i кусков уже разложены; h — сколько потрачено переносов.
  let cost = new Float64Array((m + 1) * k).fill(Infinity);
  cost[0] = 0;
  const from = [];
  for (let i = 0; i < n; i++) {
    const next = new Float64Array((m + 1) * k).fill(Infinity);
    const back = new Int32Array((m + 1) * k).fill(-1);
    for (let a = 0; a < m; a++) {
      for (let h = 0; h < k; h++) {
        const c0 = cost[a * k + h];
        if (c0 === Infinity) continue;
        let w = 0;
        for (let b = a; b < m; b++) {
          const it = A[b];
          w += it.w * size;
          const full = w + (it.after === 'soft' ? hy * size : 0);
          if (w > wide[i]) break;
          const last = it.after === 'end';
          const h2 = h + (it.after === 'soft' ? 1 : 0);
          if (full <= wide[i] && h2 < k && last === (i === n - 1)) {
            const gap = (aim[i] - full) / top;
            const c = c0 + (2 * gap * gap) / n + (last ? 0 : it.bad * Math.sqrt(2 / n));
            if (c < next[(b + 1) * k + h2]) {
              next[(b + 1) * k + h2] = c;
              back[(b + 1) * k + h2] = a * k + h;
            }
          }
          if (it.after === 'para') break;
          if (it.after === 'space') w += sp * size;
        }
      }
    }
    from.push(back);
    cost = next;
  }
  let best = -1;
  for (let h = 0; h < k; h++) if (cost[m * k + h] < (best < 0 ? Infinity : cost[best])) best = m * k + h;
  if (best < 0) return null;
  const ends = [];
  for (let i = n - 1, at = best; i >= 0; i--) {
    ends.unshift(Math.floor(at / k) - 1);
    at = from[i][at];
  }
  return { ends, cost: cost[best] };
}

/**
 * Подбирает кегль и строки.
 * wide(y0, y1) — доступная ширина между высотами (0 — середина рамки); cap и lead — высота прописной и шаг строк в долях кегля;
 * low — кегль, мельче которого читать трудно: ради него не жалко и переноса.
 */
export function fit(A, { wide, height, cap, lead, space, hyphen, min = 7, max = 40, low = 12, size = 0, lines = 0, round = false, soft = 0 }) {
  if (!A.length) return null;
  const total = A.reduce((s, a) => s + a.w + (a.after === 'space' ? space : 0), 0);
  const paras = A.filter((a) => a.after === 'para').length + 1;
  // Меньше строк, чем разбил сам человек, не бывает.
  if (lines) lines = Math.max(lines, paras);
  // Разбил сам человек — его строки не ровняем, только наполняем. Иначе пятно текста повторяет бабл, но лежит шире него: столбик по слову в строке читать трудно.
  const middle = Math.max(1, wide(0, 0));
  const like = 1.7 * Math.sqrt(middle / height);
  const at = (s, relax = 1) => {
    const lh = lead * s;
    const most = lines || Math.max(paras, Math.floor((height * relax - cap * s) / lh + 1.001));
    let best = null;
    for (let n = lines || paras; n <= Math.min(most, 40); n++) {
      const tall = (n - 1) * lh + cap * s;
      const body = (total - space * (n - 1)) * s;
      const lens = Array.from({ length: n }, (_, i) => 1 - (round ? BEND * ((2 * i + 1 - n) / n) ** 2 : 0));
      const long = body / lens.reduce((a, b) => a + b, 0);
      const form = paras > 1 ? 0 : ASPECT * Math.log(long / tall / like) ** 2 * Math.max(long / middle, tall / height) ** 2;
      if (best && form > best.cost) {
        if (long < tall * like) break;
        continue;
      }
      const w = lens.map((_, i) => wide((i * lh - tall / 2) / relax, (i * lh - tall / 2 + cap * s) / relax) * relax);
      if (w.some((v) => v <= 0) || w.reduce((a, b) => a + b, 0) < body * 0.98) continue;
      const r = split(A, w, lens.map((v, i) => (paras > 1 ? v * w[i] : Math.min(v * long, w[i]))), s, space, hyphen, soft);
      if (r && (!best || r.cost + form < best.cost - 1e-9)) best = { ends: r.ends, cost: r.cost + form, n, size: s, wide: w, over: relax > 1 };
    }
    return best;
  };
  if (size) {
    for (let relax = 1; relax < 60; relax *= 1.12) {
      const r = at(size, relax);
      if (r) return r;
    }
    return null;
  }
  // Буквы чуть мельче, зато строки ровнее: ищем лучшее вместе, пока сама мелкость не станет дороже.
  let best = null;
  for (let s = max; s >= min; s *= 0.965) {
    const small = SIZE * (Math.log(max / s) + (low / s) ** 2);
    if (best && small >= best.cost) break;
    const r = at(s);
    if (r && (!best || r.cost + small < best.cost)) best = { ...r, cost: r.cost + small };
  }
  if (best) return best;
  for (let relax = 1; relax < 60; relax *= 1.12) {
    const r = at(min, relax);
    if (r) return { ...r, over: true };
  }
  return null;
}

/** Форма бабла из найденного места: рамка и края строк в долях половины ширины (−1…1). */
export function shapeOf(r) {
  const [tx0, ty0, tx1, ty1] = r.text;
  const tx = (tx0 + tx1) / 2;
  const ty = (ty0 + ty1) / 2;
  if (r.kind !== 'bubble' || !r.spans?.length) {
    const [x0, y0, x1, y1] = r.area;
    return { x: tx, y: ty, w: x1 - x0, h: y1 - y0, shape: null };
  }
  const rows = r.spans.map(([a, b], i) => ({ y: r.top + (i + 0.5) * r.step, a, b, w: b - a }));
  // Ищем от самого текста: рамка места захватывает и белое поле за краем бабла.
  const near = rows.filter((q) => q.y >= ty0 && q.y <= ty1);
  const big = Math.max(8, ...(near.length ? near : rows).map((q) => q.w));
  // Тело бабла без хвостика: сплошной кусок строк не уже трети самой широкой.
  const fat = (i) => rows[i]?.w >= big * 0.35;
  let i0 = Math.max(0, rows.findIndex((q) => q.w === big && (!near.length || near.includes(q))));
  let i1 = i0;
  while (fat(i0 - 1)) i0--;
  while (fat(i1 + 1)) i1++;
  const body = rows.slice(i0, i1 + 1);
  let y0 = body[0].y - r.step / 2;
  let y1 = body.at(-1).y + r.step / 2;
  const sum = body.reduce((s, q) => s + q.w, 0);
  let cx = body.reduce((s, q) => s + ((q.a + q.b) / 2) * q.w, 0) / sum;
  // Два слипшихся бабла: ориентируемся на сам текст.
  if (Math.abs(ty - (y0 + y1) / 2) > 0.22 * (y1 - y0)) {
    const half = Math.min(ty - y0, y1 - ty);
    y0 = ty - half;
    y1 = ty + half;
  }
  if (Math.abs(tx - cx) > 0.22 * big) cx = tx;
  const pad = Math.max(3, big * 0.035);
  const half = Math.max(8, cx - Math.min(...body.map((q) => q.a)) - pad, Math.max(...body.map((q) => q.b)) - cx - pad);
  const N = 32;
  const shape = Array.from({ length: N }, (_, k) => {
    const y = y0 + ((k + 0.5) / N) * (y1 - y0);
    const q = rows[Math.min(rows.length - 1, Math.max(0, Math.floor((y - r.top) / r.step)))];
    const side = (v) => Math.round(Math.max(-1, Math.min(1, v / half)) * 1000) / 1000;
    return [side(Math.min(0, q.a + pad - cx)), side(Math.max(0, q.b - pad - cx))];
  });
  return { x: cx, y: (y0 + y1) / 2, w: half * 2, h: Math.max(12, y1 - y0 - pad), shape };
}

/** Доступная ширина между высотами y0 и y1 внутри рамки w×h: симметрично от середины, чтобы строка стояла по центру. */
export function widthIn({ w, h, shape }, y0, y1) {
  if (y0 < -h / 2 - 0.5 || y1 > h / 2 + 0.5) return 0;
  if (!shape) return w;
  const n = shape.length;
  const row = (y) => Math.min(n - 1, Math.max(0, Math.floor((y / h + 0.5) * n)));
  let half = 1;
  for (let i = row(y0); i <= row(y1); i++) half = Math.min(half, -shape[i][0], shape[i][1]);
  return Math.max(0, half * w);
}

/**
 * Рамку w × h тянут за сторону side в точку [qx, qy] от её середины. keep держит пропорции, mid — середину на месте.
 * Отвечает новым размером, сдвигом середины и тем, во сколько раз меняются буквы: least — свой размер, most — подобранный.
 */
export function stretch(was, side, [qx, qy], keep, mid) {
  const [sx, sy] = [side.includes('e') - side.includes('w'), side.includes('s') - side.includes('n')];
  let w = sx ? Math.max(14, mid ? 2 * sx * qx : sx * qx + was.w / 2) : was.w;
  let h = sy ? Math.max(14, mid ? 2 * sy * qy : sy * qy + was.h / 2) : was.h;
  if (keep) {
    const k = Math.max(sx && sy ? (w / was.w + h / was.h) / 2 : sx ? w / was.w : h / was.h, 14 / Math.min(was.w, was.h));
    [w, h] = [was.w * k, was.h * k];
  }
  const [kw, kh] = [w / was.w, h / was.h];
  const least = Math.min(kw, kh);
  const [mx, my] = mid ? [0, 0] : [(sx * (w - was.w)) / 2, (sy * (h - was.h)) / 2];
  return { w, h, mx, my, least, most: Math.min(1, least) * Math.sqrt(Math.max(1, kw) * Math.max(1, kh)) };
}
