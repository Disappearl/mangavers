// Холст: страница плитками, тексты поверх, выделение и всё, что видно во время работы.

import { $, S, page, texts, selected, lookOf, fitOf, clamp } from './state.js';
import { render, rgba } from './draw.js';
import { rowsOf } from './script.js';

export const view = { z: 1, x: 0, y: 0 };
const cv = $('#cv');
const ctx = cv.getContext('2d');
const TILE = 1024;
const BLUE = '#1592c9';
let dpr = 1;
let asked = false;

export function redraw() {
  if (asked) return;
  asked = true;
  requestAnimationFrame(() => {
    asked = false;
    paint();
  });
}
new ResizeObserver(() => {
  dpr = devicePixelRatio || 1;
  const keep = cv.clientWidth && view.x ? center() : null;
  cv.width = cv.clientWidth * dpr;
  cv.height = cv.clientHeight * dpr;
  if (S.chapter && !view.set) fitPage();
  else if (keep) redraw();
}).observe(cv);
const center = () => [cv.clientWidth / 2, cv.clientHeight / 2];

export const toPage = (e) => {
  const r = cv.getBoundingClientRect();
  return [(e.clientX - r.left - view.x) / view.z, (e.clientY - r.top - view.y) / view.z];
};

/** Ленту вписывает по ширине, обычную страницу — целиком. */
export function fitPage() {
  const p = page();
  if (!p || !cv.clientWidth) return;
  const W = cv.clientWidth - 164;
  const H = cv.clientHeight - 24;
  const strip = p.h > p.w * 2;
  view.z = strip ? Math.min(1, W / p.w) : Math.min(W / p.w, H / p.h);
  view.x = (cv.clientWidth - p.w * view.z) / 2;
  view.y = strip ? 12 : (cv.clientHeight - p.h * view.z) / 2;
  moved();
}
export function zoomAt(z, cx = cv.clientWidth / 2, cy = cv.clientHeight / 2) {
  z = clamp(z, 0.04, 16);
  view.x = cx - ((cx - view.x) * z) / view.z;
  view.y = cy - ((cy - view.y) * z) / view.z;
  view.z = z;
  moved();
}
export function pan(dx, dy) {
  view.x += dx;
  view.y += dy;
  moved();
}
export let onMove = () => {};
export const setOnMove = (f) => (onMove = f);
function moved() {
  const p = page();
  if (!p) return;
  view.set = true;
  // Страница не уезжает из окна целиком.
  const keep = 90;
  view.x = clamp(view.x, keep - p.w * view.z, cv.clientWidth - keep);
  view.y = clamp(view.y, keep - p.h * view.z, cv.clientHeight - keep);
  onMove();
  redraw();
}
export function reveal(x, y) {
  const sx = x * view.z + view.x;
  const sy = y * view.z + view.y;
  if (sx < 60 || sy < 60 || sx > cv.clientWidth - 60 || sy > cv.clientHeight - 60) pan(cv.clientWidth / 2 - sx, cv.clientHeight / 2 - sy);
}

// ---------- плитки ----------

let tiles = new Map();
let owner = '';
let loading = 0;

export function dropTiles() {
  tiles = new Map();
}
/** Помечает устаревшим всё, что задел прямоугольник [x, y, w, h]; старая картинка видна, пока едет новая. */
export function stale(at) {
  for (const [k, t] of tiles) {
    if (k.startsWith('clean') && t.x < at[0] + at[2] && t.x + t.w > at[0] && t.y < at[1] + at[3] && t.y + t.h > at[1]) t.old = true;
  }
  redraw();
}

function tile(layer, tx, ty) {
  const p = page();
  const k = `${layer}:${tx}:${ty}`;
  let t = tiles.get(k);
  if (!t) {
    const x = tx * TILE;
    const y = ty * TILE;
    t = { x, y, w: Math.min(TILE, p.w - x), h: Math.min(TILE, p.h - y), img: null, old: true, busy: false };
    tiles.set(k, t);
  }
  if (t.old && !t.busy && loading < 6) load(t, layer);
  return t;
}
async function load(t, layer) {
  const from = tiles;
  const i = S.page;
  t.busy = true;
  t.old = false;
  loading++;
  try {
    const r = await fetch(`/api/page/${i}/tile?layer=${layer}&x=${t.x}&y=${t.y}&w=${t.w}&h=${t.h}&c=${S.chapter.id}&rev=${layer === 'orig' ? page().sum : page().rev}`);
    if (!r.ok) throw new Error('плитка не пришла');
    const img = await createImageBitmap(new ImageData(new Uint8ClampedArray(await r.arrayBuffer()), t.w, t.h));
    if (from === tiles) t.img = img;
  } catch (e) {
    console.warn(e);
    setTimeout(() => ((t.old = true), redraw()), 1500);
  } finally {
    t.busy = false;
    loading--;
    redraw();
  }
}

// ---------- тексты ----------

const cache = new Map();
/** Готовая картинка текста в нужном масштабе; пока текст не менялся, берётся прошлая. */
export function picture(t) {
  const on = scene.edit?.id === t.id;
  if (on) t = { ...t, text: scene.edit.text, fit: { ...t.fit, lines: rowsOf(scene.edit.text) } };
  // Гнутый текст на время правки ровный: иначе курсор не попадёт в буквы.
  const look = on ? { ...lookOf(t), warp: 'none' } : lookOf(t);
  const f = fitOf(t);
  const p = page();
  const key = JSON.stringify([t.text, t.w, t.h, t.shape, look, f, p.w, p.h]);
  const k = clamp(view.z * dpr, 0.1, 6);
  let e = cache.get(t.id);
  if (!e || e.key !== key || Math.abs(e.k - k) > e.k * 0.02) {
    e = { key, k, pic: render(t, look, f, p, k), alpha: look.alpha / 100 };
    cache.set(t.id, e);
    if (cache.size > 300) cache.delete(cache.keys().next().value);
  }
  return e;
}
export const forgetTexts = () => cache.clear();

/** Место текста на странице без учёта поворота. */
export function boundsOf(t) {
  const L = picture(t).pic?.layout;
  return L ? [L.x0 - 6, L.y0 - 4, L.x1 + 6, L.y1 + 2] : [-t.w / 2, -t.h / 2, t.w / 2, t.h / 2];
}
/** Точка страницы в осях текста. */
export function local(t, [x, y]) {
  const a = (-t.rot * Math.PI) / 180;
  const [dx, dy] = [x - t.x, y - t.y];
  return [dx * Math.cos(a) - dy * Math.sin(a), dx * Math.sin(a) + dy * Math.cos(a)];
}
export function textAt(pt) {
  return texts().findLast((t) => {
    const [x, y] = local(t, pt);
    const b = boundsOf(t);
    return x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3];
  });
}

// ---------- места ----------

function outline(r, grow = 0) {
  const p = new Path2D();
  if (r.kind === 'bubble' && r.spans.length > 3) {
    const rows = r.spans.map((s, i) => [s, r.top + (i + 0.5) * r.step]).filter(([s]) => s[1] - s[0] > 4);
    if (rows.length > 3) {
      rows.forEach(([s, y], i) => p[i ? 'lineTo' : 'moveTo'](s[0] - grow, y));
      rows.reverse().forEach(([s, y]) => p.lineTo(s[1] + grow, y));
      p.closePath();
      return p;
    }
  }
  const [a, b, c, d] = r.text;
  const m = 8 + grow;
  p.roundRect(a - m, b - m, c - a + 2 * m, d - b + 2 * m, 10);
  return p;
}
/** Место под точкой. Отключённые видят только клин и меню правой кнопки. */
export function regionAt([x, y], all = S.tool !== 'type') {
  const inside = (b, m) => x >= b[0] - m && x < b[2] + m && y >= b[1] - m && y < b[3] + m;
  const list = page().regions.filter((r) => {
    if (r.off && !all) return false;
    if (inside(r.text, 6)) return true;
    if (r.kind !== 'bubble') return false;
    const s = r.spans[Math.floor((y - r.top) / r.step)];
    return s && x >= s[0] && x < s[1];
  });
  return list.sort((a, b) => size(a) - size(b))[0];
}
const size = (r) => (r.area[2] - r.area[0]) * (r.area[3] - r.area[1]);

// ---------- кадр ----------

export const scene = { stroke: null, frame: null, cursor: null, pending: [], numbers: false, edit: null };

/** Растр, как на странице манги: им закрашено то, над чем сейчас работает клин. */
let toneTile = null;
function tone() {
  if (!toneTile) {
    toneTile = new OffscreenCanvas(18, 18);
    const c = toneTile.getContext('2d');
    c.fillStyle = 'rgba(134,205,235,.30)';
    c.fillRect(0, 0, 18, 18);
    c.fillStyle = BLUE;
    for (const [x, y] of [[0, 0], [18, 0], [9, 9], [0, 18], [18, 18]]) {
      c.beginPath();
      c.arc(x, y, 3.6, 0, 7);
      c.fill();
    }
  }
  const p = ctx.createPattern(toneTile, 'repeat');
  const t = matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : (performance.now() / 45) % 18;
  p.setTransform(new DOMMatrix().translate(t, t).scale(1 / (view.z * dpr)).scale(dpr));
  return p;
}

function paint() {
  const p = page();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, cv.width, cv.height);
  if (!S.chapter || !p || !cv.width) return;
  const name = `${S.chapter.id}:${S.page}`;
  if (owner !== name) {
    owner = name;
    dropTiles();
    cache.clear();
  }
  const { z, x, y } = view;
  ctx.setTransform(z * dpr, 0, 0, z * dpr, x * dpr, y * dpr);
  ctx.imageSmoothingQuality = 'high';
  ctx.imageSmoothingEnabled = z * dpr < 3;
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, p.w, p.h);

  const layer = S.compare ? 'orig' : 'clean';
  const [x0, y0] = [Math.max(0, Math.floor(-x / z / TILE)), Math.max(0, Math.floor(-y / z / TILE))];
  const x1 = Math.min(Math.ceil(p.w / TILE), Math.ceil((cv.clientWidth - x) / z / TILE));
  const y1 = Math.min(Math.ceil(p.h / TILE), Math.ceil((cv.clientHeight - y) / z / TILE));
  for (let ty = y0; ty < y1; ty++) {
    for (let tx = x0; tx < x1; tx++) {
      const t = tile(layer, tx, ty);
      // Полпикселя внахлёст, чтобы между плитками не светились швы.
      if (t.img) ctx.drawImage(t.img, t.x, t.y, t.w + 0.5 / z, t.h + 0.5 / z);
    }
  }
  if (S.compare) return;

  for (const t of texts()) {
    const { pic, alpha } = picture(t);
    if (!pic) continue;
    ctx.save();
    ctx.globalAlpha = alpha;
    ctx.translate(t.x, t.y);
    ctx.rotate((t.rot * Math.PI) / 180);
    ctx.drawImage(pic.canvas, pic.x, pic.y, pic.canvas.width / pic.k, pic.canvas.height / pic.k);
    ctx.restore();
  }
  marks(p);
}

function marks(p) {
  const px = 1 / view.z;
  ctx.lineWidth = 2 * px;
  ctx.strokeStyle = BLUE;
  if (scene.numbers) {
    for (const [n, r] of p.regions.entries()) {
      if (r.off) {
        ctx.save();
        ctx.strokeStyle = '#8a9097';
        ctx.setLineDash([2 * px, 5 * px]);
        ctx.stroke(outline(r));
        ctx.restore();
        continue;
      }
      ctx.setLineDash(r.kind === 'bubble' ? [] : [6 * px, 5 * px]);
      ctx.globalAlpha = 0.75;
      ctx.stroke(outline(r));
      ctx.globalAlpha = 1;
      const R = 10 * px;
      const [cx, cy] = [r.text[2], r.text[1]];
      ctx.setLineDash([]);
      ctx.fillStyle = r.cleaned ? '#fff' : BLUE;
      ctx.beginPath();
      ctx.arc(cx, cy, R, 0, 7);
      ctx.fill();
      ctx.stroke();
      ctx.fillStyle = r.cleaned ? BLUE : '#fff';
      ctx.font = `600 ${11 * px}px Bahnschrift, sans-serif`;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(n + 1, cx, cy + px);
    }
  }
  const hot = S.hover && p.regions.find((r) => r.id === S.hover);
  if (hot && !scene.stroke && !scene.frame) {
    const o = outline(hot);
    ctx.fillStyle = 'rgba(134,205,235,.20)';
    ctx.fill(o);
    ctx.setLineDash(hot.kind === 'bubble' ? [] : [7 * px, 5 * px]);
    ctx.stroke(o);
    ctx.setLineDash([]);
  }
  for (const w of scene.pending) {
    if (w.page !== S.page) continue;
    ctx.save();
    if (w.region) ctx.clip(outline(w.region));
    else ctx.clip(strokePath(w.stroke), 'nonzero');
    ctx.fillStyle = tone();
    ctx.fillRect(0, 0, p.w, p.h);
    ctx.restore();
  }
  if (scene.pending.length) redraw();
  if (scene.stroke) {
    const s = scene.stroke;
    ctx.save();
    ctx.fillStyle = s.tool === 'paint' ? rgba(s.hex, 100) : s.tool === 'restore' ? 'rgba(255,255,255,.55)' : 'rgba(21,146,201,.42)';
    ctx.fill(strokePath(s));
    if (s.shape !== 'brush') {
      ctx.lineWidth = 1.5 * px;
      ctx.stroke(strokePath(s));
    }
    ctx.restore();
  }
  if (scene.frame) {
    const [a, b, c, d] = scene.frame;
    ctx.setLineDash([7 * px, 5 * px]);
    ctx.strokeRect(Math.min(a, c), Math.min(b, d), Math.abs(c - a), Math.abs(d - b));
    ctx.setLineDash([]);
  }
  for (const t of selected()) {
    ctx.save();
    ctx.translate(t.x, t.y);
    ctx.rotate((t.rot * Math.PI) / 180);
    const over = picture(t).pic?.layout.over;
    ctx.strokeStyle = over ? '#e5383b' : BLUE;
    ctx.lineWidth = 1.5 * px;
    ctx.strokeRect(-t.w / 2, -t.h / 2, t.w, t.h);
    if (scene.edit?.id === t.id) scene.edit.draw(ctx, px);
    if (S.sel.length === 1 && S.tool === 'type') {
      ctx.beginPath();
      ctx.moveTo(0, -t.h / 2);
      ctx.lineTo(0, -t.h / 2 - 24 * px);
      ctx.stroke();
      ctx.fillStyle = '#fff';
      for (const [hx, hy, kind] of handles(t)) {
        ctx.beginPath();
        if (kind === 'rot') ctx.arc(hx, hy, 5.5 * px, 0, 7);
        else ctx.roundRect(hx - 4.5 * px, hy - 4.5 * px, 9 * px, 9 * px, 2 * px);
        ctx.fill();
        ctx.stroke();
      }
    }
    ctx.restore();
  }
  if (scene.cursor && ['clean', 'back', 'paint'].includes(S.tool) && (S.tool !== 'clean' || S.settings.shape === 'brush')) {
    const [x, y] = scene.cursor;
    const r = S.settings.brush;
    for (const [color, w] of [['rgba(0,0,0,.65)', 3], ['#fff', 1.3]]) {
      ctx.strokeStyle = color;
      ctx.lineWidth = w * px;
      ctx.beginPath();
      ctx.arc(x, y, r, 0, 7);
      ctx.stroke();
    }
  }
}

export function handles(t) {
  const [w, h, up] = [t.w / 2, t.h / 2, t.h / 2 + 24 / view.z];
  return [
    [0, -up, 'rot'], [-w, -h, 'nw'], [0, -h, 'n'], [w, -h, 'ne'], [w, 0, 'e'], [w, h, 'se'], [0, h, 's'], [-w, h, 'sw'], [-w, 0, 'w'],
  ];
}

function strokePath(s) {
  const p = new Path2D();
  if (s.shape !== 'brush') {
    s.points.forEach(([x, y], i) => p[i ? 'lineTo' : 'moveTo'](x, y));
    p.closePath();
    return p;
  }
  // Каждый отрезок кисти — «таблетка»; вместе они дают ровный мазок без наложения прозрачности.
  const pts = s.points;
  for (let i = 0; i < pts.length; i++) {
    const [x, y] = pts[i];
    p.moveTo(x + s.r, y);
    p.arc(x, y, s.r, 0, Math.PI * 2);
    if (i) {
      const [a, b] = pts[i - 1];
      const len = Math.hypot(x - a, y - b);
      if (len > 0.01) {
        const nx = (-(y - b) / len) * s.r;
        const ny = ((x - a) / len) * s.r;
        p.moveTo(a - nx, b - ny);
        p.lineTo(x - nx, y - ny);
        p.lineTo(x + nx, y + ny);
        p.lineTo(a + nx, b + ny);
        p.closePath();
      }
    }
  }
  return p;
}
