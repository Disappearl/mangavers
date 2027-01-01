// Страница слоями для фотошопа: скан, клин поверх него и каждая реплика живым текстом.

import { writePsdUint8Array } from './ag-psd.js';

const rgb = (hex) => ({ r: parseInt(hex.slice(1, 3), 16), g: parseInt(hex.slice(3, 5), 16), b: parseInt(hex.slice(5, 7), 16) });
const px = (value) => ({ units: 'Pixels', value });

/** Таких эффектов у живого текста нет: видимым остаётся рисунок, а текст лежит под ним скрытым. */
const drawn = (l) => l.warp !== 'none' || l.blur > 0 || l.motion > 0;

/** Строки ставим ровно туда, где они стоят в программе, поэтому каждая кончается своим переводом строки. */
function type(t, l, ps, L) {
  const a = (t.rot * Math.PI) / 180;
  // Висячей пунктуации у живого текста нет, поэтому сдвигаем весь столбец на её середину.
  const hang = L.lines.reduce((s, q) => s + q.shift, 0) / L.lines.length;
  const edge = hang + { left: Math.min(...L.lines.map((q) => q.x - q.shift)), right: Math.max(...L.lines.map((q) => q.x - q.shift + q.w)), center: 0 }[l.align];
  const y = L.lines[0].y;
  const style = {
    font: { name: ps }, fontSize: L.size, autoLeading: false, leading: L.lead * L.size, horizontalScale: l.width / 100,
    tracking: l.track * 10, autoKerning: true, fillColor: rgb(l.color), fauxBold: l.bold, fauxItalic: l.italic,
  };
  const styleRuns = [];
  L.lines.forEach((line, i) => line.segs.forEach((g, k) => styleRuns.push({
    length: g.s.length + (k === line.segs.length - 1 && i < L.lines.length - 1 ? 1 : 0),
    style: { fauxBold: l.bold !== !!(g.mark & 1), fauxItalic: l.italic !== !!(g.mark & 2) },
  })));
  return {
    text: L.lines.map((q) => q.segs.map((g) => g.s).join('')).join('\n'),
    transform: [Math.cos(a), Math.sin(a), -Math.sin(a), Math.cos(a), t.x + edge * Math.cos(a) - y * Math.sin(a), t.y + edge * Math.sin(a) + y * Math.cos(a)],
    antiAlias: 'smooth', style, styleRuns, paragraphStyle: { justification: l.align, autoHyphenate: false },
  };
}

/** Обводка, тень, свечение и переход цвета — настоящими эффектами слоя, их можно править. */
function effects(l) {
  const on = { present: true, showInDialog: true, enabled: true, blendMode: 'normal', opacity: 1 };
  // Без кривой контура и шума фотошоп не читает слой вовсе.
  const soft = { ...on, noise: 0, antialiased: false, contour: { name: 'Linear', curve: [{ x: 0, y: 0 }, { x: 255, y: 255 }] } };
  const line = (size, hex) => size > 0 && { ...on, size: px(size), position: 'outside', fillType: 'color', color: rgb(hex) };
  const e = { stroke: [line(l.stroke, l.strokeC), l.stroke2 > 0 && line(l.stroke + l.stroke2, l.stroke2C)].filter(Boolean) };
  if (l.shadow) e.dropShadow = [{ ...soft, color: rgb(l.shC), opacity: l.shA / 100, useGlobalLight: false, angle: (Math.atan2(l.shY, -l.shX) * 180) / Math.PI, distance: px(Math.hypot(l.shX, l.shY)), size: px(l.shB), choke: px(0), layerConceals: true }];
  if (l.glow > 0) e.outerGlow = { ...soft, color: rgb(l.glowC), opacity: l.glowA / 100, size: px(l.glow), choke: px(30), technique: 'softer', range: 50, jitter: 0 };
  if (l.grad) {
    const stop = (hex, location) => ({ color: rgb(hex), location, midpoint: 50 });
    e.gradientOverlay = [{ ...on, type: 'linear', align: true, scale: 1, angle: -l.gradA, gradient: { name: 'Чистовик', type: 'solid', smoothness: 4096, colorStops: [stop(l.color, 0.08), stop(l.color2, 0.92)], opacityStops: [{ opacity: 1, location: 0, midpoint: 50 }, { opacity: 1, location: 1, midpoint: 50 }] } }];
  }
  if (!e.stroke.length) delete e.stroke;
  return Object.keys(e).length ? e : undefined;
}

/** В слое «Клин» лежит только то, что он изменил: сотрёшь лишнее — под ним скан. */
function patch(scan, done) {
  const a = new Uint32Array(scan.buffer);
  const b = new Uint32Array(done.buffer);
  const out = new Uint32Array(b.length);
  let any = false;
  for (let i = 0; i < b.length; i++) if (a[i] !== b[i]) {
    out[i] = b[i];
    any = true;
  }
  return any && new Uint8ClampedArray(out.buffer);
}

/**
 * page — {w, h}; scan, done — точки RGBA до клина и после; flat — готовая страница вместе с текстом.
 * list — реплики: {t, look, ps, layout, bare, full}, где bare — чистые буквы без эффектов, full — как на странице.
 */
export function psdOf({ w, h }, scan, done, flat, list) {
  const whole = (data) => ({ left: 0, top: 0, imageData: { width: w, height: h, data } });
  const clean = patch(scan, done);
  const children = [{ name: 'Скан', ...whole(scan) }];
  if (clean) children.push({ name: 'Клин', ...whole(clean) });
  for (const { t, look, ps, layout, bare, full } of list) {
    const name = layout.lines.map((q) => q.segs.map((g) => g.s).join('')).join(' ').slice(0, 60);
    const at = ({ x, y, data }) => ({ left: x, top: y, imageData: data });
    const pic = drawn(look);
    if (bare) children.push({ name, ...at(bare), opacity: look.alpha / 100, hidden: pic, text: type(t, look, ps, layout), effects: effects(look) });
    if (pic) children.push({ name: `${name} (рисунок)`, ...at(full) });
  }
  return writePsdUint8Array({ width: w, height: h, children, imageData: { width: w, height: h, data: flat } }, { trimImageData: true, noBackground: true });
}
