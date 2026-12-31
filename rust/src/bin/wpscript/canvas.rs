// SPDX-License-Identifier: GPL-3.0-or-later
//! BufferedImage.TYPE_INT_ARGB. Store straight RGBA for the PNG encoder.
//! Graphics2D scales premultiplied pixels and composites with SrcOver.
use std::{
    fs::File,
    io::{BufWriter, Write},
};
use worldpainter::anvil::Result;

#[derive(Clone)]
pub struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 4]>,
}
impl Canvas {
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }
    pub fn new(w: usize, h: usize) -> Result<Self> {
        let n = w
            .checked_mul(h)
            .filter(|&n| n > 0 && n <= i32::MAX as usize)
            .ok_or("invalid image dimensions")?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(n)?;
        pixels.resize(n, [0; 4]);
        Ok(Self {
            width: w,
            height: h,
            pixels,
        })
    }
    pub fn from_bitmap(b: &super::bitmap::Bitmap) -> Result<Self> {
        let mut canvas = Self::new(b.width, b.height)?;
        for y in 0..b.height as i32 {
            for x in 0..b.width as i32 {
                let [a, r, g, blue] = b.colour(x, y)?.to_be_bytes();
                canvas.put(x, y, [r, g, blue, a]);
            }
        }
        Ok(canvas)
    }
    pub fn snapshot(&self) -> super::bitmap::Bitmap {
        super::bitmap::Bitmap::rgba(self.width, self.height, self.pixels.as_flattened().to_vec())
    }
    pub fn put(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if (x as usize) < self.width && (y as usize) < self.height {
            self.pixels[y as usize * self.width + x as usize] = rgba;
        }
    }
    pub fn pixel(&self, x: usize, y: usize) -> Result<i32> {
        if x >= self.width || y >= self.height {
            return Err("pixel outside image".into());
        }
        let [r, g, b, a] = self.pixels[y * self.width + x];
        Ok(i32::from_be_bytes([a, r, g, b]))
    }
    pub fn draw(
        &mut self,
        src: Option<&Canvas>,
        [dx, dy, w, h]: [i32; 4],
        argb: i32,
        interpolation: &str,
    ) {
        let [a, r, g, b] = argb.to_be_bytes();
        if w <= 0 || h <= 0 || (src.is_none() && a == 0) {
            return;
        }
        for y in dy.max(0)..dy.saturating_add(h).min(self.height as i32) {
            for x in dx.max(0)..dx.saturating_add(w).min(self.width as i32) {
                let p = if let Some(src) = src {
                    let u = (f64::from(x - dx) + 0.5) * src.width as f64 / f64::from(w);
                    let v = (f64::from(y - dy) + 0.5) * src.height as f64 / f64::from(h);
                    match interpolation {
                        "bicubic" => src.bicubic(u - 0.5, v - 0.5),
                        "bilinear" => src.interpolate(u - 0.5, v - 0.5),
                        _ => src.pixels[v as usize * src.width + u as usize],
                    }
                } else {
                    [r, g, b, a]
                };
                let dest = &mut self.pixels[y as usize * self.width + x as usize];
                let alpha = u32::from(p[3]);
                if alpha == 0 {
                    continue;
                }
                if alpha == 255 || dest[3] == 0 {
                    *dest = p;
                    continue;
                }
                let back = (u32::from(dest[3]) * (255 - alpha) + 127) / 255;
                let total = alpha + back;
                for i in 0..3 {
                    dest[i] = ((u32::from(p[i]) * alpha + u32::from(dest[i]) * back + total / 2)
                        / total) as u8;
                }
                dest[3] = total as u8;
            }
        }
    }
    // IconUtils.scaleIcon requests bicubic interpolation. Interpolate in
    // premultiplied ARGB so transparent texels cannot tint opaque neighbours.
    fn bicubic(&self, u: f64, v: f64) -> [u8; 4] {
        fn taps(p: f64, n: usize) -> [(usize, f64); 4] {
            let base = p.floor();
            let t = p - base;
            let t2 = t * t;
            let t3 = t2 * t;
            let weights = [
                -0.5 * t + t2 - 0.5 * t3,
                1. - 2.5 * t2 + 1.5 * t3,
                0.5 * t + 2. * t2 - 1.5 * t3,
                -0.5 * t2 + 0.5 * t3,
            ];
            std::array::from_fn(|i| {
                (
                    (base as isize + i as isize - 1).clamp(0, n as isize - 1) as usize,
                    weights[i],
                )
            })
        }
        let cols = taps(u, self.width);
        let mut sum = [0.; 4];
        for (row, wy) in taps(v, self.height) {
            for (col, wx) in cols {
                let pixel = self.pixels[row * self.width + col];
                let alpha = f64::from(pixel[3]);
                for i in 0..3 {
                    sum[i] += (f64::from(pixel[i]) * alpha / 255.).round() * wx * wy;
                }
                sum[3] += alpha * wx * wy;
            }
        }
        let a = sum[3].round().clamp(0., 255.);
        if a == 0. {
            return [0; 4];
        }
        let colour = |i: usize| (sum[i].round().clamp(0., a) * 255. / a).round() as u8;
        [colour(0), colour(1), colour(2), a as u8]
    }
    fn interpolate(&self, u: f64, v: f64) -> [u8; 4] {
        let axis = |p: f64, n: usize| {
            let p = p.clamp(0., (n - 1) as f64);
            (
                p as usize,
                (p as usize + 1).min(n - 1),
                (p.fract() * 256.) as u32,
            )
        };
        let (x, x1, fx) = axis(u, self.width);
        let (y, y1, fy) = axis(v, self.height);
        let mut sum = [32768u32; 4];
        for (row, wy) in [(y, 256 - fy), (y1, fy)] {
            for (col, wx) in [(x, 256 - fx), (x1, fx)] {
                let p = self.pixels[row * self.width + col];
                let alpha = u32::from(p[3]);
                for i in 0..3 {
                    sum[i] += ((u32::from(p[i]) * alpha + 127) / 255) * wx * wy;
                }
                sum[3] += alpha * wx * wy;
            }
        }
        let a = sum[3] >> 16;
        if a == 0 {
            return [0; 4];
        }
        let c = |i: usize| (((sum[i] >> 16) * 255 + a / 2) / a).min(255) as u8;
        [c(0), c(1), c(2), a as u8]
    }
    pub fn write(&self, path: &str) -> Result<()> {
        self.encode_png(BufWriter::new(File::create(path)?))
    }
    pub fn from_rgba(image: &image::RgbaImage) -> Result<Self> {
        let mut canvas = Self::new(image.width() as usize, image.height() as usize)?;
        canvas
            .pixels
            .as_flattened_mut()
            .copy_from_slice(image.as_raw());
        Ok(canvas)
    }
    pub fn rgba(&self) -> image::RgbaImage {
        image::RgbaImage::from_raw(
            self.width as u32,
            self.height as u32,
            self.pixels.as_flattened().to_vec(),
        )
        .unwrap()
    }
    pub fn encode_png(&self, mut out: impl Write) -> Result<()> {
        let mut enc = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(self.pixels.as_flattened())?;
        writer.finish()?;
        out.flush()?;
        Ok(())
    }
}
