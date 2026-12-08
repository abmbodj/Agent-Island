//! Anti-aliased drawing through GDI+, which ships with Windows (no new dependency): the island's
//! silhouette, the agents' official marks, the session glyphs and Mote, drawn from the same shapes as macOS.
use super::util::color;
use crate::model::{Mood, State};
use std::sync::Once;
use windows_sys::Win32::Foundation::COLORREF;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::GdiPlus::*;

const PIXEL_FORMAT_32BPP_PARGB: i32 = 0xE200B;

static START: Once = Once::new();

/// Start GDI+ once for the process; it stays up until exit.
pub fn start() {
    START.call_once(|| {
        let input = GdiplusStartupInput { GdiplusVersion: 1, DebugEventCallback: 0, SuppressBackgroundThread: 0, SuppressExternalCodecs: 0 };
        let mut token = 0usize;
        unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
    });
}

/// A COLORREF (0x00BBGGRR) with an alpha, as GDI+ ARGB.
pub fn argb(c: COLORREF, a: u8) -> u32 {
    let r = c & 0xFF;
    let g = (c >> 8) & 0xFF;
    let b = (c >> 16) & 0xFF;
    (a as u32) << 24 | r << 16 | g << 8 | b
}

/// A GDI+ drawing surface: a window's DC, or premultiplied pixels for a layered window.
pub struct Canvas {
    g: *mut GpGraphics,
    bitmap: *mut GpBitmap,
}

impl Canvas {
    pub fn hdc(dc: HDC) -> Canvas {
        start();
        let mut g = std::ptr::null_mut();
        unsafe { GdipCreateFromHDC(dc, &mut g) };
        Self::smooth(g);
        Canvas { g, bitmap: std::ptr::null_mut() }
    }

    /// Top-down 32-bit premultiplied pixels, `width * 4` bytes a row.
    pub fn pixels(width: i32, height: i32, bits: *mut u8) -> Canvas {
        start();
        let mut bitmap = std::ptr::null_mut();
        let mut g = std::ptr::null_mut();
        unsafe {
            GdipCreateBitmapFromScan0(width, height, width * 4, PIXEL_FORMAT_32BPP_PARGB, bits, &mut bitmap);
            GdipGetImageGraphicsContext(bitmap.cast(), &mut g);
        }
        Self::smooth(g);
        Canvas { g, bitmap }
    }

    fn smooth(g: *mut GpGraphics) {
        unsafe {
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias8x8);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        }
    }

    pub fn fill(&self, path: &Path, c: u32) {
        brush(c, |b| unsafe { GdipFillPath(self.g, b, path.0) });
    }

    pub fn ellipse(&self, x: f32, y: f32, w: f32, h: f32, c: u32) {
        brush(c, |b| unsafe { GdipFillEllipse(self.g, b, x, y, w, h) });
    }

    pub fn round_rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32) {
        let mut p = Path::new();
        p.round_rect(x, y, w, h, r);
        self.fill(&p, c);
    }

    pub fn lines(&self, pts: &[(f32, f32)], width: f32, c: u32) {
        let pts: Vec<PointF> = pts.iter().map(|(x, y)| PointF { X: *x, Y: *y }).collect();
        pen(c, width, |p| unsafe { GdipDrawLines(self.g, p, pts.as_ptr(), pts.len() as i32) });
    }

    /// A ring of `size` at (x, y), round or (for Codex) a rounded square.
    pub fn ring(&self, x: f32, y: f32, size: f32, width: f32, c: u32, square: bool) {
        let mut path = Path::new();
        let i = width / 2.0;
        let d = size - width;
        if square {
            path.round_rect(x + i, y + i, d, d, d * 0.25);
        } else {
            unsafe { GdipAddPathEllipse(path.0, x + i, y + i, d, d) };
        }
        pen(c, width, |p| unsafe { GdipDrawPath(self.g, p, path.0) });
    }

    /// Clip what follows to `path` until `unclip`.
    pub fn clip(&self, path: &Path) {
        unsafe { GdipSetClipPath(self.g, path.0, CombineModeReplace) };
    }

    pub fn unclip(&self) {
        unsafe { GdipResetClip(self.g) };
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.g);
            if !self.bitmap.is_null() {
                GdipDisposeImage(self.bitmap.cast());
            }
        }
    }
}

fn brush(c: u32, f: impl FnOnce(*mut GpBrush) -> Status) {
    let mut b = std::ptr::null_mut();
    unsafe {
        GdipCreateSolidFill(c, &mut b);
        f(b.cast());
        GdipDeleteBrush(b.cast());
    }
}

fn pen(c: u32, width: f32, f: impl FnOnce(*mut GpPen) -> Status) {
    let mut p = std::ptr::null_mut();
    unsafe {
        GdipCreatePen1(c, width, UnitPixel, &mut p);
        GdipSetPenLineCap197819(p, LineCapRound, LineCapRound, DashCapRound);
        GdipSetPenLineJoin(p, LineJoinRound);
        f(p);
        GdipDeletePen(p);
    }
}

/// A filled outline built from moves, lines and curves.
pub struct Path(*mut GpPath);

impl Path {
    pub fn new() -> Path {
        start();
        let mut p = std::ptr::null_mut();
        unsafe { GdipCreatePath(FillModeAlternate, &mut p) };
        Path(p)
    }

    pub fn winding() -> Path {
        start();
        let mut p = std::ptr::null_mut();
        unsafe { GdipCreatePath(FillModeWinding, &mut p) };
        Path(p)
    }

    pub fn move_to(&mut self, _x: f32, _y: f32) {
        unsafe { GdipStartPathFigure(self.0) };
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32)) {
        unsafe { GdipAddPathLine(self.0, a.0, a.1, b.0, b.1) };
    }

    pub fn cubic(&mut self, a: (f32, f32), c1: (f32, f32), c2: (f32, f32), b: (f32, f32)) {
        unsafe { GdipAddPathBezier(self.0, a.0, a.1, c1.0, c1.1, c2.0, c2.1, b.0, b.1) };
    }

    pub fn quad(&mut self, a: (f32, f32), c: (f32, f32), b: (f32, f32)) {
        let c1 = (a.0 + 2.0 / 3.0 * (c.0 - a.0), a.1 + 2.0 / 3.0 * (c.1 - a.1));
        let c2 = (b.0 + 2.0 / 3.0 * (c.0 - b.0), b.1 + 2.0 / 3.0 * (c.1 - b.1));
        self.cubic(a, c1, c2, b);
    }

    pub fn close(&mut self) {
        unsafe { GdipClosePathFigure(self.0) };
    }

    pub fn ellipse(&mut self, x: f32, y: f32, w: f32, h: f32) {
        unsafe { GdipAddPathEllipse(self.0, x, y, w, h) };
    }

    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        let (x1, y1) = (x + w, y + h);
        self.move_to(x + r, y);
        self.line((x + r, y), (x1 - r, y));
        self.quad((x1 - r, y), (x1, y), (x1, y + r));
        self.line((x1, y + r), (x1, y1 - r));
        self.quad((x1, y1 - r), (x1, y1), (x1 - r, y1));
        self.line((x1 - r, y1), (x + r, y1));
        self.quad((x + r, y1), (x, y1), (x, y1 - r));
        self.line((x, y1 - r), (x, y + r));
        self.quad((x, y + r), (x, y), (x + r, y));
        self.close();
    }

    /// An SVG path's `d`, mapped through `x * scale + dx`, `y * sy + dy`.
    pub fn svg(d: &str, scale: f32, sy: f32, dx: f32, dy: f32) -> Path {
        let mut p = Path::winding();
        let map = |x: f32, y: f32| (x * scale + dx, y * sy + dy);
        let mut cur = (0.0f32, 0.0f32);
        let mut start = (0.0f32, 0.0f32);
        let mut last_c: Option<(f32, f32)> = None;
        let mut last_q: Option<(f32, f32)> = None;
        let mut t = Tokens { s: d.as_bytes(), i: 0 };
        let mut cmd = b'M';
        while let Some(next) = t.peek_cmd() {
            if let Some(c) = next {
                cmd = c;
                t.i += 1;
            }
            let rel = cmd.is_ascii_lowercase();
            let base = if rel { cur } else { (0.0, 0.0) };
            match cmd.to_ascii_uppercase() {
                b'M' => {
                    let (Some(x), Some(y)) = (t.num(), t.num()) else { break };
                    cur = (base.0 + x, base.1 + y);
                    start = cur;
                    p.move_to(0.0, 0.0);
                    // Further pairs after a move are lines.
                    cmd = if rel { b'l' } else { b'L' };
                    last_c = None;
                    last_q = None;
                    continue;
                }
                b'L' => {
                    let (Some(x), Some(y)) = (t.num(), t.num()) else { break };
                    let to = (base.0 + x, base.1 + y);
                    p.line(map(cur.0, cur.1), map(to.0, to.1));
                    cur = to;
                    last_c = None;
                    last_q = None;
                }
                b'H' => {
                    let Some(x) = t.num() else { break };
                    let to = (base.0 + x, cur.1);
                    p.line(map(cur.0, cur.1), map(to.0, to.1));
                    cur = to;
                    last_c = None;
                    last_q = None;
                }
                b'V' => {
                    let Some(y) = t.num() else { break };
                    let to = (cur.0, base.1 + y);
                    p.line(map(cur.0, cur.1), map(to.0, to.1));
                    cur = to;
                    last_c = None;
                    last_q = None;
                }
                b'C' | b'S' => {
                    let c1 = if cmd.eq_ignore_ascii_case(&b'C') {
                        let (Some(x), Some(y)) = (t.num(), t.num()) else { break };
                        (base.0 + x, base.1 + y)
                    } else {
                        last_c.map_or(cur, |c| (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1))
                    };
                    let (Some(x2), Some(y2), Some(x), Some(y)) = (t.num(), t.num(), t.num(), t.num()) else { break };
                    let c2 = (base.0 + x2, base.1 + y2);
                    let to = (base.0 + x, base.1 + y);
                    p.cubic(map(cur.0, cur.1), map(c1.0, c1.1), map(c2.0, c2.1), map(to.0, to.1));
                    last_c = Some(c2);
                    last_q = None;
                    cur = to;
                }
                b'Q' | b'T' => {
                    let c = if cmd.eq_ignore_ascii_case(&b'Q') {
                        let (Some(x), Some(y)) = (t.num(), t.num()) else { break };
                        (base.0 + x, base.1 + y)
                    } else {
                        last_q.map_or(cur, |c| (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1))
                    };
                    let (Some(x), Some(y)) = (t.num(), t.num()) else { break };
                    let to = (base.0 + x, base.1 + y);
                    p.quad(map(cur.0, cur.1), map(c.0, c.1), map(to.0, to.1));
                    last_q = Some(c);
                    last_c = None;
                    cur = to;
                }
                b'A' => {
                    let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (t.num(), t.num(), t.num(), t.flag(), t.flag(), t.num(), t.num()) else { break };
                    let to = (base.0 + x, base.1 + y);
                    for (c1, c2, b) in arc(cur, rx, ry, rot, large, sweep, to) {
                        p.cubic(map(cur.0, cur.1), map(c1.0, c1.1), map(c2.0, c2.1), map(b.0, b.1));
                        cur = b;
                    }
                    cur = to;
                    last_c = None;
                    last_q = None;
                }
                b'Z' => {
                    p.close();
                    cur = start;
                    last_c = None;
                    last_q = None;
                    // A new subpath may follow without a move.
                    p.move_to(0.0, 0.0);
                    continue;
                }
                _ => break,
            }
        }
        p
    }
}

impl Default for Path {
    fn default() -> Path {
        Path::new()
    }
}

impl Drop for Path {
    fn drop(&mut self) {
        unsafe { GdipDeletePath(self.0) };
    }
}

struct Tokens<'a> {
    s: &'a [u8],
    i: usize,
}

impl Tokens<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i] == b',' || self.s[self.i].is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    /// The next command letter (`Some(Some(c))`), more numbers for the current one (`Some(None)`), or the end.
    fn peek_cmd(&mut self) -> Option<Option<u8>> {
        self.skip();
        let c = *self.s.get(self.i)?;
        Some(c.is_ascii_alphabetic().then_some(c))
    }

    fn num(&mut self) -> Option<f32> {
        self.skip();
        let start = self.i;
        let s = self.s;
        if self.i < s.len() && (s[self.i] == b'-' || s[self.i] == b'+') {
            self.i += 1;
        }
        let mut dot = false;
        while self.i < s.len() {
            let c = s[self.i];
            if c.is_ascii_digit() {
                self.i += 1;
            } else if c == b'.' && !dot {
                dot = true;
                self.i += 1;
            } else if (c == b'e' || c == b'E') && self.i > start {
                self.i += 1;
                if self.i < s.len() && (s[self.i] == b'-' || s[self.i] == b'+') {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
        std::str::from_utf8(&s[start..self.i]).ok()?.parse().ok()
    }

    /// An arc flag: a single 0 or 1, which may run into the next number.
    fn flag(&mut self) -> Option<f32> {
        self.skip();
        let c = *self.s.get(self.i)?;
        self.i += 1;
        match c {
            b'0' => Some(0.0),
            b'1' => Some(1.0),
            _ => None,
        }
    }
}

type Seg = ((f32, f32), (f32, f32), (f32, f32));

/// An SVG elliptical arc as cubic segments (the endpoint-to-centre conversion from the SVG spec).
fn arc(from: (f32, f32), rx: f32, ry: f32, rot: f32, large: f32, sweep: f32, to: (f32, f32)) -> Vec<Seg> {
    let (mut rx, mut ry) = (rx.abs() as f64, ry.abs() as f64);
    let (x1, y1, x2, y2) = (from.0 as f64, from.1 as f64, to.0 as f64, to.1 as f64);
    if rx == 0.0 || ry == 0.0 || (x1 == x2 && y1 == y2) {
        return vec![(from, to, to)];
    }
    let phi = (rot as f64).to_radians();
    let (sin, cos) = phi.sin_cos();
    let dx = (x1 - x2) / 2.0;
    let dy = (y1 - y2) / 2.0;
    let x1p = cos * dx + sin * dy;
    let y1p = -sin * dx + cos * dy;
    let l = x1p * x1p / (rx * rx) + y1p * y1p / (ry * ry);
    if l > 1.0 {
        rx *= l.sqrt();
        ry *= l.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut k = (num / den).max(0.0).sqrt();
    if (large != 0.0) == (sweep != 0.0) {
        k = -k;
    }
    let cxp = k * rx * y1p / ry;
    let cyp = -k * ry * x1p / rx;
    let cx = cos * cxp - sin * cyp + (x1 + x2) / 2.0;
    let cy = sin * cxp + cos * cyp + (y1 + y2) / 2.0;
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| {
        (ux * vy - uy * vx).atan2(ux * vx + uy * vy)
    };
    let t1 = angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dt = angle((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
    if sweep == 0.0 && dt > 0.0 {
        dt -= std::f64::consts::TAU;
    } else if sweep != 0.0 && dt < 0.0 {
        dt += std::f64::consts::TAU;
    }
    let n = (dt.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = dt / n as f64;
    let alpha = 4.0 / 3.0 * (step / 4.0).tan();
    let point = |t: f64| {
        let (s, c) = t.sin_cos();
        (cx + rx * c * cos - ry * s * sin, cy + rx * c * sin + ry * s * cos)
    };
    let deriv = |t: f64| {
        let (s, c) = t.sin_cos();
        (-rx * s * cos - ry * c * sin, -rx * s * sin + ry * c * cos)
    };
    let f = |p: (f64, f64)| (p.0 as f32, p.1 as f32);
    (0..n)
        .map(|i| {
            let a = t1 + step * i as f64;
            let b = a + step;
            let (pa, pb, da, db) = (point(a), point(b), deriv(a), deriv(b));
            let c1 = (pa.0 + alpha * da.0, pa.1 + alpha * da.1);
            let c2 = (pb.0 - alpha * db.0, pb.1 - alpha * db.1);
            (f(c1), f(c2), f(pb))
        })
        .collect()
}

const CLAUDE: &str = "m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z";

const CODEX: &str = "M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z";

/// The agent's official mark (24-unit viewBox) in a `size` square at (x, y): Claude in its clay, Codex in ink.
pub fn mark(c: &Canvas, agent: &str, x: f32, y: f32, size: f32) {
    let s = size / 24.0;
    let (d, ink) = if agent == "codex" { (CODEX, color::INK) } else { (CLAUDE, color::CLAY) };
    let p = Path::svg(d, s, s, x, y);
    c.fill(&p, argb(ink, 255));
}

/// A session glyph, as `Glyph.style` on macOS: shape is the agent (Claude circle, Codex rounded square),
/// color is the state. Working holds still here (macOS breathes it in Core Animation; a Win32 timer would
/// cost CPU while agents work).
fn tick() -> u32 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() }
}

/// Whether Windows' "Show animations" is off: motion then holds still, as macOS's Reduce Motion.
pub fn reduced() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on: i32 = 1;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut i32).cast(), 0) };
    on == 0
}

/// A working glyph's opacity now: 1 to 0.35 and back, 0.8 s each way, eased in and out, as macOS's
/// autoreversing `breathe` animation. Every glyph reads the same clock, so they breathe together.
pub fn breath() -> f32 {
    let t = (tick() % 1600) as f32 / 1600.0;
    let p = if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 };
    1.0 - 0.65 * (p * p * (3.0 - 2.0 * p))
}

thread_local! {
    /// When Mote's current blink starts (a tick count), as `SpriteBeat.blink`.
    static BLINK_AT: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// Blink once, 0.12 s from now: Mote does on every change of pose.
pub fn blink() {
    if !reduced() {
        BLINK_AT.with(|b| b.set(Some(tick().wrapping_add(120))));
    }
}

/// A blink is still under way.
pub fn blinking() -> bool {
    BLINK_AT.with(|b| match b.get() {
        Some(at) => {
            let done = (tick().wrapping_sub(at) as i32) > 220;
            if done {
                b.set(None);
            }
            !done
        }
        None => false,
    })
}

/// How open eye `n` is mid-blink: 1, down to 0.08 at 40%, back to 1 over 0.17 s; the right eye 25 ms later.
fn lid_open(n: usize) -> f32 {
    let Some(at) = BLINK_AT.with(|b| b.get()) else { return 1.0 };
    let t = (tick().wrapping_sub(at) as i32 - n as i32 * 25) as f32 / 170.0;
    if !(0.0..1.0).contains(&t) {
        return 1.0;
    }
    if t < 0.4 { 1.0 - 0.92 * (t / 0.4) } else { 0.08 + 0.92 * ((t - 0.4) / 0.6) }
}

pub fn glyph(c: &Canvas, agent: &str, state: State, x: f32, y: f32, size: f32) {
    let square = agent == "codex";
    let solid = |col: COLORREF, a: u8| {
        if square {
            c.round_rect(x, y, size, size, size * 0.25, argb(col, a));
        } else {
            c.ellipse(x, y, size, size, argb(col, a));
        }
    };
    match state {
        // Breathing; held still as an ink ring when motion is reduced, as on macOS.
        State::Working if reduced() => c.ring(x, y, size, 1.2, argb(color::INK, 255), square),
        State::Working => solid(color::INK, (255.0 * breath()).round() as u8),
        State::Idle => solid(color::INK, 89),
        State::NeedsInput => solid(color::AMBER, 255),
        State::Finished => {
            let s = size / 6.0;
            let ox = x - 0.25 * s;
            let pts = [(ox, y + size - 3.2 * s), (ox + 2.3 * s, y + size - 0.8 * s), (ox + 6.5 * s, y + size - 5.6 * s)];
            c.lines(&pts, (size / 4.0).max(1.6), argb(color::GREEN, 255));
        }
        State::Stale => c.ring(x, y, size, 1.0, argb(color::MUTED, 255), square),
        State::Ended | State::Error => solid(color::MUTED, 153),
    }
}

/// Mote's body outline (from `docs/images/mote.svg`), in a 28-unit box with y pointing up.
const MOTE: &str = "M21.57 12.65Q23.29 12.95 24.61 12.56Q25.02 12.99 24.71 13.48Q23.34 13.56 21.64 14.31L21.51 15.12Q22.14 16.29 22.78 16.81Q22.97 17.30 22.48 17.55Q21.94 16.84 20.88 16.75L20.24 17.70Q21.01 19.31 21.96 20.29Q21.91 20.85 21.33 20.95Q20.58 19.79 18.98 18.91L18.71 19.10Q19.01 20.99 19.60 22.33Q19.37 22.85 18.79 22.78Q18.49 21.30 17.27 19.87L17.17 19.91Q17.24 21.45 17.80 22.55Q17.51 23.01 16.97 22.84Q16.72 21.64 15.73 20.33L14.76 20.47Q14.39 21.94 14.67 23.11Q14.24 23.46 13.80 23.13Q13.87 21.95 13.34 20.47L13.02 20.44Q10.17 22.29 7.47 23.21Q6.84 23.19 6.63 22.61Q9.59 22.02 11.48 20.13L11.19 20.04Q9.78 20.45 9.03 20.89Q8.50 20.94 8.40 20.44Q9.27 20.13 9.59 19.29L9.49 19.23Q8.04 20.05 7.43 21.12Q6.85 21.07 6.78 20.53Q7.55 19.59 8.06 18.04L7.46 17.29Q5.68 17.45 4.57 18.13Q4.06 17.85 4.22 17.31Q5.43 16.85 6.65 15.67L6.65 15.67Q5.38 14.68 4.51 14.25Q4.16 13.84 4.53 13.44Q5.35 14.05 6.34 13.83L6.34 13.86Q5.49 13.32 4.78 13.47Q4.47 13.04 4.87 12.68Q5.56 12.79 6.52 12.28L6.67 11.75Q6.05 11.18 5.30 11.37Q5.10 10.89 5.58 10.64Q6.30 10.62 7.51 10.11L8.20 9.29Q7.71 8.04 6.85 7.45Q6.93 6.91 7.50 6.86Q8.20 7.61 9.63 8.14L8.98 8.59Q8.93 7.14 8.44 6.26Q8.63 5.75 9.19 5.82Q9.51 6.79 10.65 7.61L11.35 7.35Q11.66 5.83 11.46 4.72Q11.83 4.30 12.34 4.54Q12.20 5.71 12.84 7.01L14.02 6.93Q14.85 5.97 15.02 5.17Q15.50 4.89 15.86 5.29Q15.40 6.04 15.62 7.08L15.41 7.05Q16.43 6.43 16.74 5.82Q17.24 5.63 17.50 6.09Q16.99 6.61 17.12 7.52L18.14 8.01Q19.81 7.87 20.79 7.59Q21.35 7.66 21.37 8.20Q20.27 8.30 19.64 9.12L19.73 9.21Q21.33 8.74 22.25 7.92Q22.81 8.09 22.79 8.65Q21.68 9.21 20.74 10.49L21.05 11.07Q22.75 11.02 23.86 10.33Q24.36 10.65 24.17 11.19Q22.97 11.68 21.61 12.91Z";

/// oklch(0.31 0.008 70): the charcoal Mote is made of.
const CHARCOAL: COLORREF = super::util::rgb(43, 40, 37);
const EYE: COLORREF = super::util::rgb(238, 235, 229);
const PUPIL: COLORREF = super::util::rgb(19, 17, 16);

/// Mote, centred on (cx, cy) with its body about `size` across, in the pose its mood gives (`open` when
/// the panel is). A still frame of the macOS sprite: same body, eyes, lids and gaze, without the motion.
pub fn mote(c: &Canvas, cx: f32, cy: f32, size: f32, mood: Mood, open: bool) {
    // The body spans about 4.2..24.7 by 4.3..23.5 units; its centre is (14.4, 13.9) after the flip.
    let s = size / 20.5;
    let ox = cx - 14.4 * s;
    let oy = cy - 13.9 * s;
    let body = Path::svg(MOTE, s, -s, ox, oy + 28.0 * s);
    c.fill(&body, argb(CHARCOAL, 255));
    let (gaze, lids): ((f32, f32), (f32, f32)) = match mood {
        Mood::Asking => (if open { (0.5, -1.0) } else { (1.0, -0.1) }, (0.0, 0.0)),
        Mood::Concerned => ((-0.4, -0.8), (0.34, 0.22)),
        Mood::Composing => ((0.7, -1.0), (0.1, 0.1)),
        Mood::Working => (if open { (0.6, -0.9) } else { (1.0, -0.3) }, (0.16, 0.12)),
        Mood::Resting => ((0.15, 0.05), (0.3, 0.36)),
    };
    let len = (gaze.0 * gaze.0 + gaze.1 * gaze.1).sqrt().max(1.0);
    let (gx, gy) = (gaze.0 / len, -gaze.1 / len);
    // Left eye larger, as drawn: (centre, radii, pupil radius), then its lid.
    let eyes = [((11.1, 13.1), (2.5, 2.9), 1.3, lids.0), ((17.0, 12.7), (2.25, 2.6), 1.2, lids.1)];
    for (n, ((ex, ey), (rx, ry), pr, lid)) in eyes.into_iter().enumerate() {
        let (x, y) = (ox + ex * s, oy + ey * s);
        let (rx, ry, pr) = (rx * s, ry * s * lid_open(n), pr * s);
        let mut white = Path::new();
        white.ellipse(x - rx, y - ry, rx * 2.0, ry * 2.0);
        c.fill(&white, argb(EYE, 255));
        c.clip(&white);
        let reach = (rx - pr) * 0.8;
        c.ellipse(x + gx * reach - pr, y + gy * reach * 0.9 + 0.3 * s - pr, pr * 2.0, pr * 2.0, argb(PUPIL, 255));
        if lid > 0.0 {
            // The lid's lower edge, from above the eye (open) toward its lower rim (shut).
            let edge = y - ry + lid * ry * 2.0;
            c.ellipse(x - rx * 2.6 / 2.0, edge - ry * 2.4, rx * 2.6, ry * 2.4, argb(CHARCOAL, 255));
        }
        c.unclip();
    }
}
