// Отрисовка текста: одна и та же для экрана и для сохранения, меняется только масштаб.

import { atoms, fit, widthIn } from './fit.js';
import { markup, SHY } from './script.js';

/** Вид текста. Размеры — в точках страницы, max: 0 — предел подбирается по ширине страницы. */
export const LOOK = {
  font: '', bold: false, italic: false, caps: true, align: 'center',
  size: 0, width: 100, lead: 1, track: 0, shape: true, hang: true,
  color: '#000000', alpha: 100, grad: false, color2: '#e5484d', gradA: 90,
  stroke: 0, strokeC: '#ffffff', stroke2: 0, stroke2C: '#000000',
  shadow: false, shX: 4, shY: 4, shB: 4, shC: '#000000', shA: 60,
  glow: 0, glowC: '#ffffff', glowA: 100,
  blur: 0, motion: 0, motionA: 0, warp: 'none', warpK: 30,
};
export const FIT = { fill: 86, max: 0, wide: 100, hyph: 1, lines: 0 };

export const WARPS = { none: 'Без деформации', arc: 'Дуга', wave: 'Волна', bulge: 'Выпуклость', pinch: 'Сжатие', grow: 'Нарастание', fade: 'Затухание', slant: 'Наклон' };

/** Предел кегля, когда он не задан: у лент веб-комиксов буквы крупнее относительно ширины. */
export const autoMax = (page) => Math.round(page.w * (page.h > page.w * 2 ? 0.036 : 0.025));

// ---------- шрифты ----------

let fonts = [];
const byName = new Map();
const faces = new Map();
let onFont = () => {};

export function setFonts(list, done) {
  fonts = list;
  byName.clear();
  for (const f of list) {
    for (const k of [f.ps, f.name]) byName.set(k.toLowerCase(), f);
  }
  onFont = done;
}
export const allFonts = () => fonts;
export const findFont = (name) => byName.get((name || '').toLowerCase());

/** Псевдоним шрифта для холста и CSS; сам файл подгружается в первый раз. */
export function face(name) {
  const f = findFont(name);
  if (!f) return { css: 'sans-serif', ready: true };
  let e = faces.get(f.id);
  if (!e) {
    e = { css: `"F${f.id}"`, ready: false };
    faces.set(f.id, e);
    const load = (src) => {
      const ff = new FontFace(`F${f.id}`, src);
      document.fonts.add(ff);
      return ff.load();
    };
    load(`url(/api/font/${f.id})`)
      .catch(() => load(`local("${f.name}"), local("${f.ps}")`))
      .catch(() => (e.css = `"${f.family}"`))
      .finally(() => {
        e.ready = true;
        onFont(f);
      });
  }
  return e;
}
export async function fontReady(name) {
  const e = face(name);
  while (!e.ready) await new Promise((r) => setTimeout(r, 15));
}

const probe = document.createElement('canvas').getContext('2d');
const UNIT = 200;

const fontOf = (look, mark, size) => `${look.italic !== !!(mark & 2) ? 'italic ' : ''}${look.bold !== !!(mark & 1) ? 'bold ' : ''}${size}px ${face(look.font).css}`;

// ---------- раскладка ----------

const EDGE = /^[\s.,!?…:;"'«»„“”()\-–—*~]+|[\s.,!?…:;"'«»„“”()\-–—*~]+$/g;

/** Строки текста внутри рамки: t — {text, w, h, shape}. Середина рамки — точка (0, 0). */
export function layout(t, look, f, page) {
  const { s: src, f: marks } = markup(t.text);
  const thin = look.width / 100;
  const s = (look.caps ? [...src].map((c) => (c.toUpperCase().length === 1 ? c.toUpperCase() : c)).join('') : src).replaceAll(`${SHY}\n`, '-\n');
  const width = (a, b) => {
    let w = 0;
    for (let i = a; i < b; ) {
      let j = i + 1;
      while (j < b && marks[j] === marks[i]) j++;
      probe.font = fontOf(look, marks[i], UNIT);
      w += probe.measureText(s.slice(i, j)).width / UNIT;
      i = j;
    }
    return (w + ((b - a) * look.track) / 100) * thin;
  };
  probe.font = fontOf(look, 0, UNIT);
  const cap = Math.max(0.3, probe.measureText('Н').actualBoundingBoxAscent / UNIT);
  const lead = cap * (look.caps ? 1.42 : 1.62) * look.lead;
  const space = (probe.measureText(' ').width / UNIT + look.track / 100) * thin;
  const hyphen = (probe.measureText('-').width / UNIT) * thin;
  const k = f.fill / 100;
  const shape = look.shape ? t.shape : null;
  const box = { w: t.w, h: t.h, shape };
  const lim = shape ? Math.max(...shape.map(([a, b]) => Math.min(-a, b))) * t.w * 0.98 : t.w;
  const wide = (a, b) => Math.min(widthIn(box, a / Math.min(1, k * 1.06), b / Math.min(1, k * 1.06)) * k * (f.wide / 100), lim);
  const opt = { wide, height: t.h * Math.min(1, k * 1.06), cap, lead, space, hyphen, max: f.max || (t.big ? page.h : autoMax(page)), low: autoMax(page) * 0.35, size: look.size, lines: f.lines, round: look.align === 'center', soft: f.hyph };
  const A = atoms(s, width, f.hyph);
  const r = fit(A, opt);
  if (!r) return null;
  const size = r.size;
  const lines = [];
  let from = 0;
  const top = -((r.n - 1) * lead * size + cap * size) / 2;
  r.ends.forEach((e, i) => {
    const a = A[from].from;
    const b = A[e].to;
    const text = s.slice(a, b);
    const soft = A[e].after === 'soft';
    const segs = [];
    let w = 0;
    for (let x = a; x < b; ) {
      let y = x + 1;
      while (y < b && marks[y] === marks[x]) y++;
      const part = s.slice(x, y) + (y === b && soft ? '-' : '');
      const font = fontOf(look, marks[x], size);
      probe.font = fontOf(look, marks[x], UNIT);
      const pw = ((probe.measureText(part).width / UNIT) + (part.length * look.track) / 100) * size * thin;
      segs.push({ s: part, mark: marks[x], font, x: w });
      w += pw;
      x = y;
    }
    w -= (look.track / 100) * size * thin;
    // Висячая пунктуация: строку выравниваем по буквам, а точки и кавычки свисают. По центру — вполовину: целиком строка заметно съезжает.
    let shift = 0;
    if (look.hang) {
      const edge = text.match(EDGE) || [];
      const head = edge.find((q) => text.startsWith(q)) || '';
      const tail = (edge.length > 1 || !head ? edge.at(-1) || '' : '') + (soft ? '-' : '');
      if (head.length + tail.length < text.length) {
        probe.font = fontOf(look, 0, UNIT);
        const pw = (q) => (probe.measureText(q).width / UNIT) * size * thin;
        shift = look.align === 'center' ? (pw(tail) - pw(head)) / 4 : look.align === 'left' ? -pw(head) : pw(tail);
      }
    }
    lines.push({ segs, w, shift, from: a, to: b, soft, y: top + cap * size + i * lead * size });
    from = e + 1;
  });
  const most = Math.max(...lines.map((l) => l.w));
  for (const l of lines) l.x = (look.align === 'center' ? -l.w / 2 : look.align === 'left' ? -most / 2 : most / 2 - l.w) + l.shift;
  const x0 = Math.min(...lines.map((l) => l.x));
  const x1 = Math.max(...lines.map((l) => l.x + l.w));
  return { lines, size, cap, lead, width, over: !!r.over, x0, x1, y0: top - size * 0.12, y1: lines.at(-1).y + size * 0.28 };
}

// ---------- рисование ----------

const canvas = (w, h) => new OffscreenCanvas(Math.max(1, Math.ceil(w)), Math.max(1, Math.ceil(h)));
export const rgba = (hex, a) => `rgba(${[1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).join()},${a / 100})`;

/**
 * Рисует текст в отдельный холст с масштабом k. Возвращает холст и место его левого верхнего угла
 * относительно середины рамки (в точках страницы). Поворот накладывает тот, кто рисует холст.
 */
export function render(t, look, f, page, k) {
  const L = layout(t, look, f, page);
  if (!L) return null;
  const bw = L.x1 - L.x0;
  const bh = L.y1 - L.y0;
  const bend = look.warp === 'none' ? 0 : look.warpK / 100;
  const pad = Math.ceil(
    L.size * 0.45 + look.stroke + look.stroke2 + look.glow * 2.5 + look.blur * 3 + look.motion +
      (look.shadow ? Math.max(Math.abs(look.shX), Math.abs(look.shY)) + look.shB * 2.5 : 0),
  );
  const tall = Math.ceil(['arc', 'wave', 'slant'].includes(look.warp) ? Math.abs(bend) * bw * 0.5 : Math.abs(bend) * bh * 0.8);
  const W = bw + pad * 2;
  const H = bh + pad * 2 + tall * 2;
  // Слишком большой холст видеокарта не возьмёт.
  k = Math.min(k, 8000 / W, 8000 / H);
  const ox = pad - L.x0;
  const oy = pad + tall - L.y0;

  const glyphs = (ctx, how, extra = 0) => {
    ctx.save();
    ctx.scale(k, k);
    ctx.translate(ox, oy);
    ctx.lineJoin = 'round';
    ctx.miterLimit = 2;
    ctx.letterSpacing = `${(look.track / 100) * L.size}px`;
    for (const l of L.lines) {
      for (const g of l.segs) {
        ctx.save();
        ctx.translate(l.x + g.x, l.y);
        ctx.scale(look.width / 100, 1);
        ctx.font = g.font;
        if (how === 'stroke') {
          ctx.lineWidth = extra * 2;
          ctx.strokeText(g.s, 0, 0);
        } else ctx.fillText(g.s, 0, 0);
        ctx.restore();
      }
    }
    ctx.restore();
  };

  const outline = (c, color, r) => {
    c.strokeStyle = color;
    if (look.width === 100) return glyphs(c, 'stroke', r);
    // У сжатых букв сжалась бы и кисть: вместо неё водим по кругу готовый силуэт. Меньшие круги — чтобы у точек не было щели.
    const one = canvas(W * k, H * k);
    const o = one.getContext('2d');
    o.fillStyle = color;
    glyphs(o, 'fill');
    for (const part of [r, r / 2, r / 4]) {
      const n = Math.min(64, Math.max(12, Math.ceil(part * k * 6.3)));
      for (let i = 0; i < n; i++) {
        const a = (i / n) * Math.PI * 2;
        c.drawImage(one, Math.cos(a) * part * k, Math.sin(a) * part * k);
      }
    }
  };

  // Тело: обводки и заливка.
  let body = canvas(W * k, H * k);
  let c = body.getContext('2d');
  if (look.stroke2 > 0) outline(c, look.stroke2C, look.stroke + look.stroke2);
  if (look.stroke > 0) outline(c, look.strokeC, look.stroke);
  if (look.grad) {
    const a = (look.gradA * Math.PI) / 180;
    const [dx, dy] = [Math.cos(a), Math.sin(a)];
    const r = (Math.abs(dx) * bw + Math.abs(dy) * bh) / 2;
    const [mx, my] = [(L.x0 + L.x1) / 2, (L.y0 + L.y1) / 2];
    const g = c.createLinearGradient(mx - dx * r, my - dy * r, mx + dx * r, my + dy * r);
    g.addColorStop(0.08, look.color);
    g.addColorStop(0.92, look.color2);
    c.fillStyle = g;
  } else c.fillStyle = look.color;
  glyphs(c, 'fill');

  if (bend) body = warp(body, look.warp, bend, { x: pad * k, w: bw * k, mid: (pad + tall + bh / 2) * k, h: bh * k });
  if (look.blur > 0) body = through(body, `blur(${look.blur * k}px)`);
  if (look.motion > 0) body = smear(body, look.motion * k, look.motionA);

  // Под телом — свечение и тень от готового силуэта, уже с деформацией.
  if (look.glow > 0 || look.shadow) {
    const all = canvas(body.width, body.height);
    c = all.getContext('2d');
    const paint = (color, blur, dx, dy, times) => {
      const s = canvas(body.width, body.height);
      const q = s.getContext('2d');
      q.drawImage(body, 0, 0);
      q.globalCompositeOperation = 'source-in';
      q.fillStyle = color;
      q.fillRect(0, 0, s.width, s.height);
      c.filter = blur > 0 ? `blur(${blur * k}px)` : 'none';
      for (let i = 0; i < times; i++) c.drawImage(s, dx * k, dy * k);
      c.filter = 'none';
    };
    if (look.shadow) paint(rgba(look.shC, look.shA), look.shB / 2, look.shX, look.shY, 1);
    if (look.glow > 0) paint(rgba(look.glowC, look.glowA), look.glow / 2, 0, 0, 3);
    c.drawImage(body, 0, 0);
    body = all;
  }
  return { canvas: body, x: -ox, y: -oy, w: W, h: H, k, layout: L };
}

function through(src, filter) {
  const out = canvas(src.width, src.height);
  const c = out.getContext('2d');
  c.filter = filter;
  c.drawImage(src, 0, 0);
  return out;
}

function smear(src, len, angle) {
  const out = canvas(src.width, src.height);
  const c = out.getContext('2d');
  const n = Math.max(3, Math.min(60, Math.round(len)));
  const a = (angle * Math.PI) / 180;
  for (let i = 0; i < n; i++) {
    const d = (i / (n - 1) - 0.5) * len;
    // Каждый слой весит одинаково: 1, 1/2, 1/3…
    c.globalAlpha = 1 / (i + 1);
    c.globalCompositeOperation = i ? 'source-over' : 'copy';
    c.drawImage(src, Math.cos(a) * d, Math.sin(a) * d);
  }
  return out;
}

/** Деформация столбцами: сдвиг и растяжение по высоте вдоль строки. */
function warp(src, kind, k, { x, w, mid, h }) {
  const out = canvas(src.width, src.height);
  const c = out.getContext('2d');
  c.imageSmoothingQuality = 'high';
  for (let i = 0; i < src.width; i++) {
    const u = Math.max(-0.2, Math.min(1.2, (i - x) / w));
    const v = 2 * u - 1;
    let dy = 0;
    let sy = 1;
    if (kind === 'arc') dy = (v * v - 0.5) * k * w * 0.5;
    if (kind === 'wave') dy = Math.sin(u * Math.PI * 2) * k * w * 0.18;
    if (kind === 'slant') dy = -v * k * w * 0.35;
    if (kind === 'bulge') sy = 1 + k * (1 - v * v) * 0.9 - k * 0.3;
    if (kind === 'pinch') sy = 1 + k * v * v * 0.9 - k * 0.3;
    if (kind === 'grow') sy = 1 + k * v * 0.75;
    if (kind === 'fade') sy = 1 - k * v * 0.75;
    sy = Math.max(0.08, sy);
    c.drawImage(src, i, 0, 1, src.height, i, mid - mid * sy + dy, 1, src.height * sy);
  }
  return out;
}
