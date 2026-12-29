// SPDX-License-Identifier: GPL-3.0-or-later
//! BufferedImage colour-model conversions. Raster samples remain independent
//! of the default ARGB colour space used by getRGB and setRGB.
use super::{Bitmap, DecodingResult, Result};
use super::super::canvas::Canvas;
use std::sync::{Arc, LazyLock};

pub(super) fn default_palette(kind: i32) -> Option<Vec<u32>> {
    match kind {
        12 => Some(vec![0xff000000, 0xffffffff]),
        13 => Some(
            (0..256)
                .map(|i| {
                    let rgb = if i < 216 {
                        (i / 36 * 51) << 16 | ((i / 6) % 6 * 51) << 8 | i % 6 * 51
                    } else {
                        (18 + (i - 216) * 6) * 0x010101
                    };
                    0xff000000 | rgb
                })
                .collect(),
        ),
        _ => None,
    }
}

// ComponentColorModel converts sRGB through a 16-bit linear lookup table
// before weighting the channels, including on an 8-bit gray destination.
static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let n = i as f32 / 255.;
        let value = if n <= 0.04045 {
            n / 12.92
        } else {
            f64::from((n + 0.055) / 1.055).powf(2.4) as f32
        };
        (value * 65535.).round()
    })
});

// Both byte and ushort gray share the 16-bit lookup. Every byte sample
// scaled by 257 lands at the same normalised value in the ushort table.
pub(super) static SRGB: LazyLock<Vec<u8>> = LazyLock::new(|| {
    (0..=65535)
        .map(|i| {
            let n = i as f32 / 65535.;
            let out = if n <= 0.0031308 {
                n * 12.92
            } else {
                1.055 * f64::from(n).powf(1. / 2.4) as f32 - 0.055
            };
            (out * 255.).round() as u8
        })
        .collect()
});

fn gray([_, r, g, b]: [u8; 4]) -> f32 {
    (0.2125 * LINEAR[r as usize] + 0.7154 * LINEAR[g as usize] + 0.0721 * LINEAR[b as usize])
        / 65535.
}

fn luma([_, r, g, b]: [u8; 4]) -> i32 {
    (77 * i32::from(r) + 150 * i32::from(g) + 29 * i32::from(b) + 128) >> 8
}

fn palette_index(palette: &[u32], alpha: bool, argb: [u8; 4]) -> u8 {
    if argb[0] == 0 && alpha {
        if let Some(i) = palette.iter().position(|v| v >> 24 == 0) {
            return i as u8;
        }
    }
    let gray_palette = !alpha
        && palette.iter().all(|v| {
            let [_, r, g, b] = v.to_be_bytes();
            r == g && g == b
        });
    let intensity = luma(argb);
    let mut best = 0;
    let mut distance = u32::MAX;
    for (i, color) in palette.iter().enumerate() {
        let c = color.to_be_bytes();
        let error = if gray_palette {
            intensity.abs_diff(c[1] as i32)
        } else {
            (usize::from(!alpha)..4)
                .map(|j| u32::from(c[j].abs_diff(argb[j])).pow(2))
                .sum()
        };
        if error < distance {
            best = i;
            distance = error;
            if error == 0 {
                break;
            }
        }
    }
    best as u8
}

impl Bitmap {
    // Graphics2D paints onto a temporary ARGB canvas. Quantise only the
    // affected pixels and keep the cached canvas in the destination gamut.
    pub fn sync_draw(&mut self, canvas: &mut Canvas, [x, y, w, h]: [i32; 4]) -> Result<()> {
        if canvas.size() != (self.width, self.height) {
            return Err("incompatible image dimensions".into());
        }
        let right = x.saturating_add(w).min(self.width as i32);
        let bottom = y.saturating_add(h).min(self.height as i32);
        for v in y.max(0)..bottom {
            for u in x.max(0)..right {
                let c = canvas.pixel(u as usize, v as usize)?;
                // A transparent source might leave a high-precision DEM sample
                // unchanged. Avoid an unnecessary round trip through sRGB.
                if self.colour(u, v)? == c as u32 {
                    continue;
                }
                self.set_colour(u as usize, v as usize, c)?;
                let [a, r, g, b] = self.colour(u, v)?.to_be_bytes();
                canvas.put(u, v, [r, g, b, a]);
            }
        }
        Ok(())
    }

    pub fn set_colour(&mut self, x: usize, y: usize, value: i32) -> Result<()> {
        if x >= self.width || y >= self.height {
            return Err("pixel outside image".into());
        }
        if !(1..=4).contains(&self.stride) {
            return Err("unsupported colour bands".into());
        }
        let base = (y * self.width + x) * self.stride;
        let argb = value.to_be_bytes();
        let [a, r, g, b] = argb;
        let channels = if self.stride <= 2 {
            [0, a, 0, 0]
        } else {
            [r, g, b, a]
        };
        match &mut self.samples {
            DecodingResult::U8(data) => {
                if let Some(colors) = &self.palette {
                    data[base] = palette_index(colors, self.alpha, argb);
                } else if self.bits < 8 {
                    data[base] = ((luma(argb) * ((1 << self.bits) - 1) + 127) / 255) as u8;
                } else if self.stride <= 2 {
                    data[base] = (gray(argb) * 255. + 0.5) as u8;
                    if self.stride == 2 {
                        data[base + 1] = a;
                    }
                } else {
                    data[base..base + self.stride].copy_from_slice(&[r, g, b, a][..self.stride]);
                }
            }
            DecodingResult::U16(data) => {
                if self.stride <= 2 {
                    data[base] = (gray(argb) * 65535. + 0.5) as u16;
                    if self.stride == 2 {
                        data[base + 1] = a as u16 * 257;
                    }
                } else {
                    for (v, c) in data[base..base + self.stride].iter_mut().zip([r, g, b, a]) {
                        *v = u16::from(c) * 257;
                    }
                }
            }
            DecodingResult::I16(data) => {
                for (v, c) in data[base..base + self.stride].iter_mut().zip(channels) {
                    *v = (f32::from(c) * (32767. / 255.) + 0.5) as i16;
                }
                if self.stride <= 2 {
                    data[base] = (gray(argb) * 32767. + 0.5) as i16;
                }
            }
            DecodingResult::F32(data) => {
                for (v, c) in data[base..base + self.stride].iter_mut().zip(channels) {
                    *v = f32::from(c) * (1. / 255.);
                }
                if self.stride <= 2 {
                    data[base] = gray(argb);
                }
            }
            DecodingResult::F64(data) => {
                for (v, c) in data[base..base + self.stride].iter_mut().zip(channels) {
                    *v = f64::from(c) * (1. / 255.);
                }
                if self.stride <= 2 {
                    data[base] = (0.2125 * f64::from(LINEAR[r as usize])
                        + 0.7154 * f64::from(LINEAR[g as usize])
                        + 0.0721 * f64::from(LINEAR[b as usize]))
                        / 65535.;
                }
            }
            DecodingResult::U32(data) => {
                for (v, c) in data[base..base + self.stride].iter_mut().zip(channels) {
                    *v = u32::from(c) * 0x01010101;
                }
                if self.stride <= 2 {
                    data[base] = (f64::from(gray(argb)) * f64::from(u32::MAX)).round() as u32;
                }
            }
            _ => return Err("unsupported colour raster".into()),
        }
        Ok(())
    }
}

pub enum Target<'a> {
    Bitmap(&'a mut Arc<Bitmap>),
    Canvas(&'a mut Canvas),
}

impl Target<'_> {
    pub fn transfer(
        self,
        [x, y, w, h]: [usize; 4],
        offset: i32,
        pitch: i32,
        values: rquickjs::TypedArray<'_, i32>,
        write: bool,
    ) -> Result<()> {
        if w == 0 || h == 0 {
            return Ok(());
        }
        let (width, height) = match &self {
            Self::Bitmap(b) => (b.width, b.height),
            Self::Canvas(c) => c.size(),
        };
        if x >= width || y >= height || w > width - x || h > height - y {
            return Err("pixel outside image".into());
        }
        let mut raw = values.as_raw().ok_or("Detached RGB buffer")?;
        // SAFETY: the typed array stays rooted for the whole transfer. The
        // single-threaded runtime cannot detach or alias it during this loop.
        let bytes = unsafe { raw.as_mut() };
        let first = i64::from(offset);
        let last = first + (h as i64 - 1) * i64::from(pitch);
        if first.min(last) < 0 || first.max(last) + w as i64 > (bytes.len() / 4) as i64 {
            return Err("invalid RGB buffer range".into());
        }
        // Keep the copy-on-write check and dispatch outside the pixel loop.
        fn visit(
            bytes: &mut [u8],
            [x, y, w, h]: [usize; 4],
            first: i64,
            pitch: i64,
            mut op: impl FnMut(usize, usize, &mut [u8; 4]) -> Result<()>,
        ) -> Result<()> {
            for j in 0..h {
                let base = (first + j as i64 * pitch) as usize * 4;
                let row = &mut bytes[base..base + 4 * w];
                for (i, buf) in row.chunks_exact_mut(4).enumerate() {
                    op(x + i, y + j, buf.try_into().unwrap())?;
                }
            }
            Ok(())
        }
        let rect = [x, y, w, h];
        let pitch = i64::from(pitch);
        match (self, write) {
            (Self::Bitmap(b), true) => {
                let image = Arc::make_mut(b);
                visit(bytes, rect, first, pitch, |u, v, buf| {
                    image.set_colour(u, v, i32::from_ne_bytes(*buf))
                })
            }
            (Self::Canvas(c), true) => visit(bytes, rect, first, pitch, |u, v, buf| {
                let [a, r, g, b] = i32::from_ne_bytes(*buf).to_be_bytes();
                c.put(u as i32, v as i32, [r, g, b, a]);
                Ok(())
            }),
            (Self::Bitmap(b), false) => visit(bytes, rect, first, pitch, |u, v, buf| {
                *buf = b.colour(u as i32, v as i32)?.to_ne_bytes();
                Ok(())
            }),
            (Self::Canvas(c), false) => visit(bytes, rect, first, pitch, |u, v, buf| {
                *buf = c.pixel(u, v)?.to_ne_bytes();
                Ok(())
            }),
        }
    }
}
