//! A tiny RGBA8 canvas for UI plots (tree of life, forecast fans).

pub struct Raster {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

pub type Rgb = [u8; 3];

pub const fn hex(c: u32) -> Rgb {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

impl Raster {
    pub fn new(w: usize, h: usize) -> Self {
        Raster { w, h, px: vec![0; w * h * 4] }
    }

    /// Blend a colour over a pixel with opacity `a`.
    pub fn put(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let i = (y as usize * self.w + x as usize) * 4;
        let p = &mut self.px[i..i + 4];
        for k in 0..3 {
            p[k] = (p[k] as f32 * (1.0 - a) + c[k] as f32 * a) as u8;
        }
        p[3] = (p[3] as f32 + (255.0 - p[3] as f32) * a) as u8;
    }

    pub fn hline(&mut self, x0: i32, x1: i32, y: i32, thick: i32, c: Rgb, a: f32) {
        for dy in 0..thick.max(1) {
            for x in x0..=x1.max(x0) {
                self.put(x, y + dy - thick / 2, c, a);
            }
        }
    }

    pub fn vline(&mut self, x: i32, y0: i32, y1: i32, c: Rgb, a: f32) {
        for y in y0.min(y1)..=y0.max(y1) {
            self.put(x, y, c, a);
        }
    }

    /// A line with coverage-based anti-aliasing (Wu-style, simplified).
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb, a: f32) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let n = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let (x, y) = (x0 + dx * t, y0 + dy * t);
            // Split each sample between the two nearest rows (or columns).
            if dx.abs() >= dy.abs() {
                let (yf, fy) = (y.floor(), y - y.floor());
                self.put(x.round() as i32, yf as i32, c, a * (1.0 - fy));
                self.put(x.round() as i32, yf as i32 + 1, c, a * fy);
            } else {
                let (xf, fx) = (x.floor(), x - x.floor());
                self.put(xf as i32, y.round() as i32, c, a * (1.0 - fx));
                self.put(xf as i32 + 1, y.round() as i32, c, a * fx);
            }
        }
    }

    pub fn dot(&mut self, x: i32, y: i32, c: Rgb) {
        for dy in -1..=1 {
            for dx in -1..=1 {
                self.put(x + dx, y + dy, c, if dx == 0 || dy == 0 { 1.0 } else { 0.5 });
            }
        }
    }
}
