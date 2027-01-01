import test from 'node:test';
import assert from 'node:assert/strict';

// Библиотеке нужен холст браузера только затем, чтобы завести пустую картинку.
globalThis.document = { createElement: () => ({ getContext: () => ({ createImageData: (width, height) => ({ width, height, data: new Uint8ClampedArray(width * height * 4) }) }) }) };
const { psdOf } = await import('../ui/psd.js');

const W = 40, H = 30;
const paper = (v) => new Uint8ClampedArray(W * H * 4).fill(v);
const look = { align: 'center', width: 80, track: 0, color: '#102030', bold: true, italic: false, alpha: 100, stroke: 2, strokeC: '#ffffff', stroke2: 1, stroke2C: '#ff0000', shadow: true, shX: 2, shY: 2, shB: 3, shC: '#000000', shA: 50, glow: 2, glowC: '#00ff00', glowA: 60, grad: true, color2: '#ffffff', gradA: 90, blur: 0, motion: 0, warp: 'none' };
const line = (s, y) => ({ x: -5, y, w: 10, shift: 0, segs: [{ s, x: 0, mark: 0 }] });
const text = (more = {}) => {
  const pic = { x: 4, y: 4, data: { width: 10, height: 10, data: new Uint8ClampedArray(400).fill(200) } };
  return { t: { x: 20, y: 15, rot: 10 }, look: { ...look, ...more }, ps: 'Arial-BoldMT', layout: { size: 9, lead: 1.2, lines: [line('Эй,', 0), line('стой!', 11)] }, bare: pic, full: pic };
};
/** Имена слоёв и текст лежат в файле в UTF-16: ищем их там как есть. */
const has = (file, s) => Buffer.from(file).includes(Buffer.from(s, 'utf16le').swap16());

test('страница PSD: размер, слои и живой текст', () => {
  const done = paper(255);
  done[0] = 0;
  const file = psdOf({ w: W, h: H }, paper(255), done, paper(255), [text()]);
  const b = Buffer.from(file);
  assert.deepEqual([b.toString('latin1', 0, 4), b.readUInt32BE(14), b.readUInt32BE(18)], ['8BPS', H, W]);
  assert.ok(has(file, 'Скан') && has(file, 'Клин') && has(file, 'Эй, стой!') && has(file, 'Эй,\rстой!'));
  assert.ok(has(file, 'Arial-BoldMT') && !has(file, '(рисунок)'));
});

test('без клина слоя «Клин» нет, а изогнутая реплика идёт ещё и рисунком', () => {
  const file = psdOf({ w: W, h: H }, paper(255), paper(255), paper(255), [text({ warp: 'arc' })]);
  assert.ok(!has(file, 'Клин') && has(file, 'Эй, стой! (рисунок)') && has(file, 'Эй,\rстой!'));
});
