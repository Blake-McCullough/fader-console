//! The few image operations the Python app does with Pillow, ported step for step from Pillow's
//! C code (`Resample.c`, `Reduce.c`, `AlphaComposite.c`, `Convert.c`) so the icons the console
//! gets are the same pixels the Python app sent: `thumbnail()` (Lanczos with Pillow's two-step
//! "reducing gap"), `resize()` (bicubic, for the accent colour) and compositing onto black.
//!
//! Images here are RGBA with straight alpha, like Pillow's "RGBA" mode; resampling works on
//! premultiplied pixels ("RGBa") exactly as Pillow does.

use image::RgbaImage;

/// Pillow's resampling filters that the app uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Bicubic,
    Lanczos,
}

impl Filter {
    fn support(self) -> f64 {
        match self {
            Filter::Bicubic => 2.0,
            Filter::Lanczos => 3.0,
        }
    }

    fn weight(self, x: f64) -> f64 {
        match self {
            Filter::Bicubic => bicubic(x),
            Filter::Lanczos => lanczos(x),
        }
    }
}

fn bicubic(x: f64) -> f64 {
    const A: f64 = -0.5;
    let x = x.abs();
    if x < 1.0 {
        ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0
    } else if x < 2.0 {
        (((x - 5.0) * x + 8.0) * x - 4.0) * A
    } else {
        0.0
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    let x = x * std::f64::consts::PI;
    x.sin() / x
}

fn lanczos(x: f64) -> f64 {
    if (-3.0..3.0).contains(&x) {
        sinc(x) * sinc(x / 3.0)
    } else {
        0.0
    }
}

// ---------------------------------------------------------------- RGBA <-> RGBa

fn muldiv255(a: u32, b: u32) -> u8 {
    let tmp = a * b + 128;
    (((tmp >> 8) + tmp) >> 8) as u8
}

/// "RGBA" -> "RGBa" (`rgbA2rgba`).
fn premultiply(img: &RgbaImage) -> RgbaImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        let a = p[3] as u32;
        for c in 0..3 {
            p[c] = muldiv255(p[c] as u32, a);
        }
    }
    out
}

/// "RGBa" -> "RGBA" (`rgba2rgbA`).
fn unpremultiply(img: &mut RgbaImage) {
    for p in img.pixels_mut() {
        let a = p[3] as u32;
        if a != 255 && a != 0 {
            for c in 0..3 {
                p[c] = ((255 * p[c] as u32) / a).min(255) as u8;
            }
        }
    }
}

// ---------------------------------------------------------------- Resample.c

const PRECISION_BITS: u32 = 32 - 8 - 2;

struct Coeffs {
    ksize: usize,
    /// (first input pixel, number of input pixels) for each output pixel
    bounds: Vec<(usize, usize)>,
    /// `ksize` fixed-point weights for each output pixel
    kk: Vec<i32>,
}

fn precompute_coeffs(in_size: usize, in0: f32, in1: f32, out_size: usize, f: Filter) -> Coeffs {
    let scale = (in1 - in0) as f64 / out_size as f64;
    let filterscale = scale.max(1.0);
    let support = f.support() * filterscale;
    let ksize = support.ceil() as usize * 2 + 1;
    let inv_filterscale = 1.0 / filterscale;
    let mut bounds = Vec::with_capacity(out_size);
    let mut kk = vec![0i32; out_size * ksize];
    let mut k = vec![0f64; ksize];
    for xx in 0..out_size {
        let center = in0 as f64 + (xx as f64 + 0.5) * scale;
        let xmin = ((center - support + 0.5) as i64).max(0);
        let xmax = ((center + support + 0.5) as i64).min(in_size as i64) - xmin;
        let xmax = xmax.max(0) as usize;
        let mut ww = 0.0;
        k.iter_mut().for_each(|w| *w = 0.0);
        for (x, w) in k.iter_mut().enumerate().take(xmax) {
            *w = f.weight(((x as i64 + xmin) as f64 - center + 0.5) * inv_filterscale);
            ww += *w;
        }
        if ww != 0.0 {
            k.iter_mut().take(xmax).for_each(|w| *w /= ww);
        }
        for (x, w) in k.iter().enumerate() {
            let scaled = w * (1u32 << PRECISION_BITS) as f64;
            kk[xx * ksize + x] = if *w < 0.0 {
                (-0.5 + scaled) as i32
            } else {
                (0.5 + scaled) as i32
            };
        }
        bounds.push((xmin as usize, xmax));
    }
    Coeffs { ksize, bounds, kk }
}

fn clip8(ss: i32) -> u8 {
    (ss >> PRECISION_BITS).clamp(0, 255) as u8
}

fn horizontal(
    img: &RgbaImage,
    out_w: usize,
    rows: std::ops::Range<usize>,
    c: &Coeffs,
) -> RgbaImage {
    let in_w = img.width() as usize;
    let src = img.as_raw();
    let mut out = RgbaImage::new(out_w as u32, rows.len() as u32);
    let dst: &mut [u8] = &mut out;
    for (oy, y) in rows.enumerate() {
        let line = &src[y * in_w * 4..(y + 1) * in_w * 4];
        for xx in 0..out_w {
            let (xmin, xmax) = c.bounds[xx];
            let k = &c.kk[xx * c.ksize..];
            let mut ss = [1i32 << (PRECISION_BITS - 1); 4];
            for x in 0..xmax {
                let p = &line[(x + xmin) * 4..(x + xmin) * 4 + 4];
                for b in 0..4 {
                    ss[b] = ss[b].wrapping_add((p[b] as i32).wrapping_mul(k[x]));
                }
            }
            let o = (oy * out_w + xx) * 4;
            for b in 0..4 {
                dst[o + b] = clip8(ss[b]);
            }
        }
    }
    out
}

fn vertical(img: &RgbaImage, out_h: usize, c: &Coeffs) -> RgbaImage {
    let w = img.width() as usize;
    let src = img.as_raw();
    let mut out = RgbaImage::new(w as u32, out_h as u32);
    let dst: &mut [u8] = &mut out;
    for yy in 0..out_h {
        let (ymin, ymax) = c.bounds[yy];
        let k = &c.kk[yy * c.ksize..];
        for xx in 0..w {
            let mut ss = [1i32 << (PRECISION_BITS - 1); 4];
            for (y, &weight) in k.iter().enumerate().take(ymax) {
                let o = ((y + ymin) * w + xx) * 4;
                for b in 0..4 {
                    ss[b] = ss[b].wrapping_add((src[o + b] as i32).wrapping_mul(weight));
                }
            }
            let o = (yy * w + xx) * 4;
            for b in 0..4 {
                dst[o + b] = clip8(ss[b]);
            }
        }
    }
    out
}

/// `ImagingResample` on 8-bit, 4-band pixels; `bx` is the source box (x0, y0, x1, y1).
fn resample(img: &RgbaImage, xsize: usize, ysize: usize, f: Filter, bx: [f32; 4]) -> RgbaImage {
    let (in_w, in_h) = (img.width() as usize, img.height() as usize);
    let need_h = xsize != in_w || bx[0] != 0.0 || bx[2] != xsize as f32;
    let need_v = ysize != in_h || bx[1] != 0.0 || bx[3] != ysize as f32;
    let dy = in_h as i64 - ysize as i64;
    let dx = in_w as i64 - xsize as i64;
    let horizontal_first = !(dy > 0 && dy > dx * 2);

    let mut vert = if (need_h && horizontal_first) || need_v {
        Some(precompute_coeffs(in_h, bx[1], bx[3], ysize, f))
    } else {
        None
    };
    let mut rows = 0..in_h;
    if need_h && horizontal_first {
        if let Some(v) = &mut vert {
            let first = v.bounds[0].0;
            let (lmin, llen) = v.bounds[ysize - 1];
            rows = first..lmin + llen;
            for b in &mut v.bounds {
                b.0 -= first;
            }
        }
    }
    let horiz = need_h.then(|| precompute_coeffs(in_w, bx[0], bx[2], xsize, f));

    let mut cur: Option<RgbaImage> = None;
    if horizontal_first {
        if let Some(h) = &horiz {
            cur = Some(horizontal(img, xsize, rows, h));
        }
        if need_v {
            let v = vert.as_ref().expect("vertical coefficients");
            cur = Some(vertical(cur.as_ref().unwrap_or(img), ysize, v));
        }
    } else {
        if need_v {
            let v = vert.as_ref().expect("vertical coefficients");
            cur = Some(vertical(img, ysize, v));
        }
        if let Some(h) = &horiz {
            let src = cur.as_ref().unwrap_or(img);
            let n = src.height() as usize;
            cur = Some(horizontal(src, xsize, 0..n, h));
        }
    }
    cur.unwrap_or_else(|| img.clone())
}

// ---------------------------------------------------------------- Reduce.c

fn division_u32(divider: u32) -> u32 {
    let max_dividend = ((1u32 << 8) * divider) as f32;
    (4294967296.0f32 / max_dividend) as u32
}

/// `Image.reduce(factor, box)`: the average of each `fx` x `fy` block (smaller blocks at the
/// right and bottom edges), with Pillow's fixed-point rounding.
fn reduce(img: &RgbaImage, fx: usize, fy: usize, bx: [usize; 4]) -> RgbaImage {
    let w = img.width() as usize;
    let src = img.as_raw();
    let (bw, bh) = (bx[2] - bx[0], bx[3] - bx[1]);
    let (ow, oh) = ((bw - 1) / fx + 1, (bh - 1) / fy + 1);
    let mut out = RgbaImage::new(ow as u32, oh as u32);
    let dst: &mut [u8] = &mut out;
    for y in 0..oh {
        let y0 = bx[1] + y * fy;
        let y1 = (y0 + fy).min(bx[1] + bh);
        for x in 0..ow {
            let x0 = bx[0] + x * fx;
            let x1 = (x0 + fx).min(bx[0] + bw);
            let count = ((x1 - x0) * (y1 - y0)) as u32;
            let multiplier = division_u32(count);
            let amend = count / 2;
            let mut ss = [amend; 4];
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let o = (yy * w + xx) * 4;
                    for b in 0..4 {
                        ss[b] = ss[b].wrapping_add(src[o + b] as u32);
                    }
                }
            }
            let o = (y * ow + x) * 4;
            for b in 0..4 {
                dst[o + b] = (ss[b].wrapping_mul(multiplier) >> 24) as u8;
            }
        }
    }
    out
}

// ---------------------------------------------------------------- Image.py

/// `Image.resize(size, filter, reducing_gap=gap)` on an "RGBA" image.
pub fn resize(
    img: &RgbaImage,
    size: (u32, u32),
    f: Filter,
    reducing_gap: Option<f64>,
) -> RgbaImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let (sw, sh) = (size.0 as usize, size.1 as usize);
    if (w, h) == (sw, sh) {
        return img.clone();
    }
    let mut im = premultiply(img);
    let mut bx = [0.0f64, 0.0, w as f64, h as f64];
    if let Some(gap) = reducing_gap {
        let factor_x = ((w as f64 / sw as f64 / gap) as usize).max(1);
        let factor_y = ((h as f64 / sh as f64 / gap) as usize).max(1);
        if factor_x > 1 || factor_y > 1 {
            // _get_safe_box
            let support = f.support() - 0.5;
            let support_x = support * (bx[2] - bx[0]) / sw as f64;
            let support_y = support * (bx[3] - bx[1]) / sh as f64;
            let safe = [
                ((bx[0] - support_x) as i64).max(0) as usize,
                ((bx[1] - support_y) as i64).max(0) as usize,
                ((bx[2] + support_x).ceil() as usize).min(w),
                ((bx[3] + support_y).ceil() as usize).min(h),
            ];
            im = reduce(&im, factor_x, factor_y, safe);
            bx = [
                (bx[0] - safe[0] as f64) / factor_x as f64,
                (bx[1] - safe[1] as f64) / factor_y as f64,
                (bx[2] - safe[0] as f64) / factor_x as f64,
                (bx[3] - safe[1] as f64) / factor_y as f64,
            ];
        }
    }
    let fbox = bx.map(|v| v as f32);
    // _imaging.c: a whole-pixel box of the requested size is just a crop
    let mut out = if fbox[0].fract() == 0.0
        && fbox[2] - fbox[0] == sw as f32
        && fbox[1].fract() == 0.0
        && fbox[3] - fbox[1] == sh as f32
    {
        image::imageops::crop_imm(&im, fbox[0] as u32, fbox[1] as u32, sw as u32, sh as u32)
            .to_image()
    } else {
        resample(&im, sw, sh, f, fbox)
    };
    unpremultiply(&mut out);
    out
}

/// The size `Image.thumbnail(size)` makes, or None when the image already fits.
pub fn thumbnail_size(w: u32, h: u32, size: u32) -> Option<(u32, u32)> {
    let (x, y) = (size as f64, size as f64);
    if size >= w && size >= h {
        return None;
    }
    let aspect = w as f64 / h as f64;
    // round_aspect: the floor or ceil that keeps the aspect closest, at least 1
    let round_aspect = |number: f64, key: &dyn Fn(f64) -> f64| -> u32 {
        let (lo, hi) = (number.floor(), number.ceil());
        let pick = if key(hi) < key(lo) { hi } else { lo };
        (pick as u32).max(1)
    };
    Some(if x / y >= aspect {
        (round_aspect(y * aspect, &|n| (aspect - n / y).abs()), size)
    } else {
        let n = round_aspect(x / aspect, &|n| {
            if n == 0.0 {
                0.0
            } else {
                (aspect - x / n).abs()
            }
        });
        (size, n)
    })
}

/// `img.thumbnail((size, size), Image.LANCZOS)`: shrinks to fit, keeping the aspect; never
/// enlarges.
pub fn thumbnail(img: &RgbaImage, size: u32) -> RgbaImage {
    match thumbnail_size(img.width(), img.height(), size) {
        None => img.clone(),
        Some(s) if s == img.dimensions() => img.clone(),
        Some(s) => resize(img, s, Filter::Lanczos, Some(2.0)),
    }
}

/// `canvas.alpha_composite(img, (x, y))` onto an opaque canvas.
pub fn alpha_composite(canvas: &mut RgbaImage, img: &RgbaImage, x: u32, y: u32) {
    const P: u32 = 7;
    let shift = |a: u32| ((a >> 8) + a) >> 8;
    for (sx, sy, s) in img.enumerate_pixels() {
        let (cx, cy) = (x + sx, y + sy);
        if cx >= canvas.width() || cy >= canvas.height() {
            continue;
        }
        let d = canvas.get_pixel_mut(cx, cy);
        let sa = s[3] as u32;
        if sa == 0 {
            continue;
        }
        let blend = d[3] as u32 * (255 - sa);
        let outa255 = sa * 255 + blend;
        let coef1 = sa * 255 * 255 * (1 << P) / outa255;
        let coef2 = 255 * (1 << P) - coef1;
        for c in 0..3 {
            let tmp = s[c] as u32 * coef1 + d[c] as u32 * coef2;
            d[c] = (shift(tmp + (0x80 << P)) >> P) as u8;
        }
        d[3] = shift(outa255 + 0x80) as u8;
    }
}
