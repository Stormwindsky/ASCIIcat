use crate::vm::{Engine, Sprite};
use resvg::tiny_skia::{Color, FilterQuality, Pixmap, PixmapPaint, Transform};

type Rect = (f32, f32, f32, f32); // stage pixels: 480x360, origin top-left

impl Engine {
    fn transform(&self, c: &Sprite) -> Transform {
        let k = &self.targets[c.t].costumes[c.costume];
        let scale = c.size as f32 / 100.0 / k.res;
        let (rot, flip) = match c.style.as_str() {
            "left-right" => (0.0, if c.dir.rem_euclid(360.0) > 180.0 { -1.0 } else { 1.0 }),
            "don't rotate" => (0.0, 1.0),
            _ => (c.dir as f32 - 90.0, 1.0),
        };
        Transform::from_translate(-k.cx, -k.cy).post_scale(scale * flip, scale).post_concat(Transform::from_rotate(rot))
            .post_translate(240.0 + c.x as f32, 180.0 - c.y as f32)
    }

    fn paint(&self, out: &mut Pixmap, c: &Sprite, view: Transform, opacity: f32) {
        let Some(k) = self.targets[c.t].costumes.get(c.costume) else { return };
        let paint = PixmapPaint { opacity, quality: FilterQuality::Bilinear, ..Default::default() };
        out.draw_pixmap(0, 0, k.pix.as_ref(), &paint, self.transform(c).post_concat(view), None);
    }

    pub fn render(&self, w: u32, h: u32) -> Pixmap {
        let mut out = Pixmap::new(w, h).unwrap();
        out.fill(Color::WHITE);
        let view = Transform::from_scale(w as f32 / 480.0, h as f32 / 360.0);
        for (i, c) in self.sprites.iter().enumerate() {
            if c.visible || i == 0 { self.paint(&mut out, c, view, 1.0 - c.ghost as f32 / 100.0); }
        }
        out
    }

    fn bounds(&self, c: &Sprite) -> Rect {
        let k = &self.targets[c.t].costumes[c.costume];
        let t = self.transform(c);
        let (w, h) = (k.pix.width() as f32, k.pix.height() as f32);
        let p = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|(x, y)| (t.sx * x + t.kx * y + t.tx, t.ky * x + t.sy * y + t.ty));
        p.iter().fold((480.0, 360.0, 0.0, 0.0), |r: Rect, p| (r.0.min(p.0), r.1.min(p.1), r.2.max(p.0), r.3.max(p.1)))
    }

    fn mask(&self, c: &Sprite, r: Rect) -> Option<Pixmap> {
        let (x, y) = (r.0.max(0.0).floor(), r.1.max(0.0).floor());
        let (w, h) = (r.2.min(480.0).ceil() - x, r.3.min(360.0).ceil() - y);
        if w < 1.0 || h < 1.0 { return None; }
        let mut m = Pixmap::new(w as u32, h as u32)?;
        self.paint(&mut m, c, Transform::from_translate(-x, -y), 1.0);
        Some(m)
    }

    pub fn touching(&self, s: usize, name: &str) -> bool {
        let me = &self.sprites[s];
        if !me.visible { return false; }
        let a = self.bounds(me);
        if name == "_edge_" { return a.0 <= 0.0 || a.1 <= 0.0 || a.2 >= 480.0 || a.3 >= 360.0; }
        if name == "_mouse_" {
            let (x, y) = (240.0 + self.mouse.0 as f32, 180.0 - self.mouse.1 as f32);
            return self.mask(me, (x, y, x + 1.0, y + 1.0)).is_some_and(|m| m.pixels()[0].alpha() > 0);
        }
        self.sprites.iter().enumerate().any(|(j, o)| {
            if j == s || !o.visible || self.targets[o.t].name != name { return false; }
            let b = self.bounds(o);
            let r = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
            if r.0 >= r.2 || r.1 >= r.3 { return false; }
            match (self.mask(me, r), self.mask(o, r)) {
                (Some(x), Some(y)) => x.pixels().iter().zip(y.pixels()).any(|(p, q)| p.alpha() > 0 && q.alpha() > 0),
                _ => false,
            }
        })
    }

    pub fn touching_color(&self, s: usize, hex: &str) -> bool {
        let want = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
        let want = [(want >> 16) as u8, (want >> 8) as u8, want as u8];
        let me = &self.sprites[s];
        let r = self.bounds(me);
        let Some(mine) = self.mask(me, r) else { return false };
        let (x, y) = (r.0.max(0.0).floor(), r.1.max(0.0).floor());
        let mut rest = Pixmap::new(mine.width(), mine.height()).unwrap();
        rest.fill(Color::WHITE);
        for (j, o) in self.sprites.iter().enumerate() {
            if j != s && (o.visible || j == 0) { self.paint(&mut rest, o, Transform::from_translate(-x, -y), 1.0 - o.ghost as f32 / 100.0); }
        }
        mine.pixels().iter().zip(rest.pixels()).any(|(m, p)| m.alpha() > 0
            && p.red() >> 3 == want[0] >> 3 && p.green() >> 3 == want[1] >> 3 && p.blue() >> 4 == want[2] >> 4)
    }
}
