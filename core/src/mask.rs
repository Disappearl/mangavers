//! Двоичные маски в окне страницы: расширение, связные пятна, дырки.

#[derive(Clone)]
pub struct Mask {
    pub x: i32,
    pub y: i32,
    pub w: usize,
    pub h: usize,
    pub d: Vec<u8>,
}

pub struct Blob {
    pub area: usize,
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Mask {
    pub fn new(x: i32, y: i32, w: usize, h: usize) -> Mask {
        Mask { x, y, w, h, d: vec![0; w * h] }
    }

    /// Значение по координатам страницы; вне окна — ноль.
    pub fn at(&self, px: i32, py: i32) -> bool {
        let (x, y) = (px - self.x, py - self.y);
        x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h && self.d[y as usize * self.w + x as usize] != 0
    }

    pub fn is_empty(&self) -> bool {
        !self.d.iter().any(|&v| v != 0)
    }

    pub fn count(&self) -> usize {
        self.d.iter().filter(|&&v| v != 0).count()
    }

    /// Рамка закрашенного: [x0, y0, x1, y1) в координатах страницы.
    pub fn bbox(&self) -> Option<[i32; 4]> {
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for y in 0..self.h {
            let row = &self.d[y * self.w..(y + 1) * self.w];
            if let Some(a) = row.iter().position(|&v| v != 0) {
                let b = row.iter().rposition(|&v| v != 0).unwrap_or(a);
                x0 = x0.min(a);
                x1 = x1.max(b + 1);
                y0 = y0.min(y);
                y1 = y + 1;
            }
        }
        (x1 > 0).then(|| [self.x + x0 as i32, self.y + y0 as i32, self.x + x1 as i32, self.y + y1 as i32])
    }

    /// Расширение кругом радиуса `r`.
    pub fn dilate(&self, r: i32) -> Mask {
        if r <= 0 {
            return self.clone();
        }
        let (w, h) = (self.w as i32, self.h as i32);
        // Для каждой точки — расстояние по строке до ближайшей закрашенной.
        let far = r + 1;
        let mut near = vec![far; self.d.len()];
        for y in 0..self.h {
            let row = y * self.w;
            let mut last = far;
            for x in 0..self.w {
                last = if self.d[row + x] != 0 { 0 } else { (last + 1).min(far) };
                near[row + x] = last;
            }
            last = far;
            for x in (0..self.w).rev() {
                last = if self.d[row + x] != 0 { 0 } else { (last + 1).min(far) };
                near[row + x] = near[row + x].min(last);
            }
        }
        let mut out = Mask::new(self.x, self.y, self.w, self.h);
        for dy in -r..=r {
            let reach = (((r * r - dy * dy) as f32).sqrt() + 0.35) as i32;
            for y in 0.max(-dy)..h.min(h - dy) {
                let src = (y + dy) as usize * self.w;
                let dst = y as usize * self.w;
                for x in 0..w as usize {
                    if near[src + x] <= reach {
                        out.d[dst + x] = 1;
                    }
                }
            }
        }
        out
    }

    /// Стирает прямоугольник [x0, y0, x1, y1) страницы.
    /// Оставляет только то, что внутри прямоугольника.
    pub fn clip(&mut self, b: [i32; 4]) {
        let (x0, y0, w) = (self.x, self.y, self.w.max(1));
        for (i, v) in self.d.iter_mut().enumerate() {
            let (x, y) = (x0 + (i % w) as i32, y0 + (i / w) as i32);
            *v &= (x >= b[0] && x < b[2] && y >= b[1] && y < b[3]) as u8;
        }
    }

    pub fn cut(&mut self, b: [i32; 4]) {
        for y in (b[1] - self.y).max(0)..(b[3] - self.y).min(self.h as i32) {
            for x in (b[0] - self.x).max(0)..(b[2] - self.x).min(self.w as i32) {
                self.d[y as usize * self.w + x as usize] = 0;
            }
        }
    }

    /// Расстояние каждой закрашенной точки до края пятна, в третях точки.
    pub fn depth(&self) -> Vec<u16> {
        let (w, h) = (self.w as i32, self.h as i32);
        let mut d: Vec<u16> = self.d.iter().map(|&v| if v != 0 { u16::MAX / 2 } else { 0 }).collect();
        let mut pass = |xs: &mut dyn Iterator<Item = (i32, i32)>, near: [(i32, i32, u16); 4]| {
            for (x, y) in xs {
                let i = (y * w + x) as usize;
                for (dx, dy, c) in near {
                    let (u, v) = (x + dx, y + dy);
                    let o = if u < 0 || v < 0 || u >= w || v >= h { u16::MAX / 2 } else { d[(v * w + u) as usize] };
                    d[i] = d[i].min(o.saturating_add(c));
                }
            }
        };
        pass(&mut (0..h).flat_map(|y| (0..w).map(move |x| (x, y))), [(-1, 0, 3), (0, -1, 3), (-1, -1, 4), (1, -1, 4)]);
        pass(&mut (0..h).rev().flat_map(|y| (0..w).rev().map(move |x| (x, y))), [(1, 0, 3), (0, 1, 3), (1, 1, 4), (-1, 1, 4)]);
        d
    }

    pub fn or(&mut self, o: &Mask) {
        for y in 0..self.h {
            for x in 0..self.w {
                if o.at(self.x + x as i32, self.y + y as i32) {
                    self.d[y * self.w + x] = 1;
                }
            }
        }
    }

    /// Связные пятна (8 соседей): номер пятна каждой точки, с единицы.
    pub fn blobs(&self) -> (Vec<u32>, Vec<Blob>) {
        let (w, h) = (self.w, self.h);
        let mut label = vec![0u32; w * h];
        let mut out = Vec::new();
        let mut stack = Vec::new();
        for start in 0..w * h {
            if self.d[start] == 0 || label[start] != 0 {
                continue;
            }
            let id = out.len() as u32 + 1;
            let mut b = Blob { area: 0, x0: w, y0: h, x1: 0, y1: 0 };
            label[start] = id;
            stack.push(start);
            while let Some(p) = stack.pop() {
                let (x, y) = (p % w, p / w);
                b.area += 1;
                b.x0 = b.x0.min(x);
                b.y0 = b.y0.min(y);
                b.x1 = b.x1.max(x + 1);
                b.y1 = b.y1.max(y + 1);
                for ny in y.saturating_sub(1)..(y + 2).min(h) {
                    for nx in x.saturating_sub(1)..(x + 2).min(w) {
                        let q = ny * w + nx;
                        if self.d[q] != 0 && label[q] == 0 {
                            label[q] = id;
                            stack.push(q);
                        }
                    }
                }
            }
            out.push(b);
        }
        (label, out)
    }
}

/// Маска мазка кистью: круги радиуса `r` вдоль ломаной.
pub fn stroke(points: &[[f32; 2]], r: f32, w: u32, h: u32) -> Mask {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in points {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    let mut m = window([x0 - r - 1.0, y0 - r - 1.0, x1 + r + 2.0, y1 + r + 2.0], w, h);
    let one = [points[0], points[0]];
    let pairs: Vec<&[[f32; 2]]> = if points.len() == 1 { vec![&one[..]] } else { points.windows(2).collect() };
    for s in pairs {
        let (a, b) = (s[0], s[1]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let ya = (a[1].min(b[1]) - r) as i32 - m.y;
        let yb = (a[1].max(b[1]) + r) as i32 + 1 - m.y;
        let xa = (a[0].min(b[0]) - r) as i32 - m.x;
        let xb = (a[0].max(b[0]) + r) as i32 + 1 - m.x;
        for y in ya.max(0)..=yb.min(m.h as i32 - 1) {
            for x in xa.max(0)..=xb.min(m.w as i32 - 1) {
                let (px, py) = ((x + m.x) as f32 + 0.5 - a[0], (y + m.y) as f32 + 0.5 - a[1]);
                let t = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
                let (ex, ey) = (px - t * dx, py - t * dy);
                if ex * ex + ey * ey <= r * r {
                    m.d[y as usize * m.w + x as usize] = 1;
                }
            }
        }
    }
    m
}

/// Маска замкнутого контура (лассо, прямоугольник): чётность пересечений.
pub fn polygon(points: &[[f32; 2]], w: u32, h: u32) -> Mask {
    let fold = |f: fn(f32, f32) -> f32, i: usize, s: f32| points.iter().fold(s, |a, p| f(a, p[i]));
    let mut m = window(
        [fold(f32::min, 0, f32::MAX), fold(f32::min, 1, f32::MAX), fold(f32::max, 0, f32::MIN) + 1.0, fold(f32::max, 1, f32::MIN) + 1.0],
        w,
        h,
    );
    let mut cross = Vec::new();
    for y in 0..m.h {
        let py = (y as i32 + m.y) as f32 + 0.5;
        cross.clear();
        for i in 0..points.len() {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            if (a[1] <= py) != (b[1] <= py) {
                cross.push(a[0] + (py - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
            }
        }
        cross.sort_by(f32::total_cmp);
        for c in cross.chunks_exact(2) {
            let xa = ((c[0] - 0.5).ceil() as i32 - m.x).max(0);
            let xb = ((c[1] - 0.5).floor() as i32 - m.x).min(m.w as i32 - 1);
            for x in xa..=xb {
                m.d[y * m.w + x as usize] = 1;
            }
        }
    }
    m
}

/// Пустая маска по рамке, обрезанной краями страницы.
pub fn window(b: [f32; 4], w: u32, h: u32) -> Mask {
    let x0 = (b[0].floor().max(0.0) as i32).min(w as i32);
    let y0 = (b[1].floor().max(0.0) as i32).min(h as i32);
    let x1 = (b[2].ceil().max(0.0) as i32).min(w as i32);
    let y1 = (b[3].ceil().max(0.0) as i32).min(h as i32);
    Mask::new(x0, y0, (x1 - x0).max(0) as usize, (y1 - y0).max(0) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_knows_a_stroke_from_a_blot() {
        let mut m = Mask::new(0, 0, 60, 40);
        for y in 0..40 {
            for x in 0..60 {
                m.d[y * 60 + x] = ((5..11).contains(&x) || (25..55).contains(&x)) as u8;
            }
        }
        let d = m.depth();
        assert_eq!(d[20 * 60 + 5], 3);
        assert_eq!(d[20 * 60 + 7], 9);
        assert_eq!(d[20 * 60 + 40], 45);
        m.cut([0, 0, 30, 100]);
        assert_eq!(m.bbox(), Some([30, 0, 55, 40]));
    }


    #[test]
    fn dilation_makes_a_disc() {
        let mut m = Mask::new(10, 20, 21, 21);
        m.d[10 * 21 + 10] = 1;
        let d = m.dilate(5);
        assert!(d.at(25, 30) && d.at(15, 30) && d.at(20, 25) && d.at(20, 35));
        assert!(!d.at(26, 30) && !d.at(24, 34));
        assert_eq!(d.bbox(), Some([15, 25, 26, 36]));
    }

    #[test]
    fn blobs_are_separate() {
        let mut m = Mask::new(0, 0, 10, 3);
        for i in [0, 1, 11, 25, 26] {
            m.d[i] = 1;
        }
        let (_, b) = m.blobs();
        assert_eq!(b.iter().map(|b| b.area).collect::<Vec<_>>(), [3, 2]);
    }

    #[test]
    fn stroke_and_polygon_stay_on_the_page() {
        let s = stroke(&[[0.0, 0.0], [50.0, 0.0]], 10.0, 40, 40);
        assert_eq!((s.x, s.y), (0, 0));
        assert!(s.at(39, 5) && !s.at(5, 12));
        let p = polygon(&[[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]], 40, 40);
        assert_eq!(p.count(), 100);
    }
}
