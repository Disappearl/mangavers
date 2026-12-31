// Подбор текста под бабл: самый крупный кегль, при котором строки влезают в форму, и ровный перенос слов.
// Считает в долях кегля, поэтому не зависит от браузера и проверяется тестами.

const V = 'аеёиоуыэюяіїєaeiouy';
const C = 'бвгґджзклмнпрстфхцчшщbcdfghjklmnpqrstvwxz';
const RULES = [
  [/[йьъ][а-яёіїєґ]{2}/gi, 1],
  [new RegExp(`[${V}][${V}][а-яёіїєґa-z]`, 'gi'), 1],
  [new RegExp(`[${V}][${C}][${C}][${V}]`, 'gi'), 2],
  [new RegExp(`[${C}][${V}][${C}][${V}]`, 'gi'), 2],
  // Три согласных: «сес-тра», «рас-плата», но «импорт-ный», «серд-це».
  [new RegExp(`[${V}][${C}][бпвфгкдтbpvfgkdtc][рлrl][${V}]`, 'gi'), 2],
  [new RegExp(`[${V}][${C}](?![бпвфгкдтbpvfgkdtc][рлrl])[${C}][${C}][${V}]`, 'gi'), 3],
  [new RegExp(`[${V}][${C}][${C}][${C}][${C}][${V}]`, 'gi'), 3],
];

/** Места, где слово можно перенести: не меньше двух букв с каждой стороны. */
export function breaks(word) {
  const from = word.search(/[a-zа-яёіїєґ]/i);
  const core = word.match(/[a-zа-яёіїєґ]+/i)?.[0] || '';
  if (core.length < 5) return [];
  const out = new Set();
  for (const [re, at] of RULES) {
    re.lastIndex = 0;
    for (let m; (m = re.exec(core)); re.lastIndex = m.index + 1) {
      const k = m.index + at;
      if (k >= 2 && core.length - k >= 2) out.add(from + k);
    }
  }
  return [...out].sort((a, b) => a - b);
}

/**
 * Режет текст на неделимые куски. measure(from, to) — ширина куска в долях кегля.
 * after — что стоит за куском: space, soft (перенос со знаком), hard (дефис самого слова), para (новая строка), end.
 */
export function atoms(s, measure, soft) {
  const out = [];
  // Тире не начинает строку: держится за слово перед ним, а в начале реплики — за слово после.
  const re = /\n|(?:(?<=^|\n)[–—-][ \t]+)?[^\s\n]+(?:[ \t]+[–—-](?=\s|$))?/g;
  for (let m; (m = re.exec(s)); ) {
    if (m[0] === '\n') {
      // Второй перенос подряд — пустая строка.
      if (!out.length || out.at(-1).after === 'para') out.push({ from: m.index, to: m.index, w: 0, n: 0 });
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
      out.push({ from: a, to: b, w: measure(a, b), n: b - a, after });
      from = k;
    }
  }
  while (out.length && !out.at(-1).n) out.pop();
  if (out.length) out.at(-1).after = 'end';
  return out;
}

const BEND = 0.22;

/** Лучшая разбивка кусков на строки, ширины которых заданы. Возвращает номера последних кусков строк. */
function split(A, wide, size, sp, hy, limit, round) {
  const n = wide.length;
  const m = A.length;
  const k = limit + 1;
  let now = new Float64Array(k).fill(Infinity);
  now[0] = 0;
  // cost[i] — лучшая цена, когда первые i кусков уже разложены; h — сколько потрачено переносов.
  let cost = new Float64Array((m + 1) * k).fill(Infinity);
  cost[0] = 0;
  const from = [];
  for (let i = 0; i < n; i++) {
    const next = new Float64Array((m + 1) * k).fill(Infinity);
    const back = new Int32Array((m + 1) * k).fill(-1);
    const bend = (2 * i + 1 - n) / n;
    const aim = wide[i] * (round ? 1 - BEND * bend * bend : 1);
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
            const gap = (aim - full) / wide[i];
            let c = c0 + gap * gap;
            // Огрызок в две буквы смотрится хуже, берём его последним.
            if (it.after === 'soft') c += it.n < 3 || A[b + 1].n < 3 ? 0.3 : 0.12;
            if (it.after === 'hard') c += 0.03;
            // «в», «и», «не» в конце строки читаются хуже.
            if (it.after === 'space' && it.n <= 2) c += 0.03;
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
  const total = cost[best];
  const ends = [];
  for (let i = n - 1, at = best; i >= 0; i--) {
    ends.unshift(Math.floor(at / k) - 1);
    at = from[i][at];
  }
  return { ends, cost: total / n };
}

/**
 * Подбирает кегль и строки.
 * wide(y0, y1) — доступная ширина между высотами (0 — середина рамки); cap и lead — высота прописной и шаг строк в долях кегля.
 */
export function fit(A, { wide, height, cap, lead, space, hyphen, min = 7, max = 40, size = 0, lines = 0, round = false, soft = 0 }) {
  if (!A.length) return null;
  const total = A.reduce((s, a) => s + a.w + (a.after === 'space' ? space : 0), 0);
  const paras = A.filter((a) => a.after === 'para').length + 1;
  // Меньше строк, чем разбил сам человек, не бывает.
  if (lines) lines = Math.max(lines, paras);
  const at = (s, relax = 1) => {
    const lh = lead * s;
    const most = lines || Math.max(paras, Math.floor((height * relax - cap * s) / lh + 1.001));
    let best = null;
    for (let n = lines || paras; n <= Math.min(most, 40); n++) {
      const top = -((n - 1) * lh + cap * s) / 2;
      const w = [];
      for (let i = 0; i < n; i++) w.push(wide((top + i * lh) / relax, (top + i * lh + cap * s) / relax) * relax);
      if (w.some((v) => v <= 0) || w.reduce((a, b) => a + b, 0) < total * s * 0.98 - space * s * n) continue;
      const r = split(A, w, s, space, hyphen, soft, round);
      if (r && (!best || r.cost < best.cost - 1e-9)) best = { ...r, n, size: s, wide: w, over: relax > 1 };
      if (best && r && r.cost > best.cost * 4 && n > best.n + 3) break;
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
  for (let s = max; s >= min; s *= 0.965) {
    const r = at(s);
    if (r) return r;
  }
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
