// SPDX-License-Identifier: GPL-3.0-or-later
use super::host::reader;
use image::DynamicImage;
use std::io::BufRead;
use tiff::decoder::{Decoder, DecodingResult};
use wp_slope::anvil::Result;

pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub bits: u8,
    samples: DecodingResult,
    stride: usize,
    pub channel: usize,
    palette: Option<Vec<u32>>,
    pub alpha: bool,
}

impl Bitmap {
    pub fn load(file: &str, channel: Option<usize>) -> Result<Self> {
        let mut input = reader(file)?;
        let header = input.fill_buf()?;
        let mut palette = None;
        let mut indexed_alpha = false;
        let (w, h, bits, stride, samples) =
            if header.starts_with(b"II") || header.starts_with(b"MM") {
                let mut image = Decoder::new(input)?;
                let (w, h) = image.dimensions()?;
                let color = image.colortype()?;
                let bits = color.bit_depth();
                let samples = match image.read_image()? {
                    DecodingResult::U8(raw) if bits < 8 => unpack(raw, w, bits)?,
                    DecodingResult::I32(raw) => {
                        DecodingResult::U32(raw.into_iter().map(|i| i as u32).collect())
                    }
                    DecodingResult::I8(raw) => {
                        DecodingResult::U8(raw.into_iter().map(|i| i as u8).collect())
                    }
                    samples => samples,
                };
                (w, h, bits, color.num_samples() as usize, samples)
            } else if header.starts_with(b"\x89PNG\r\n\x1a\n") {
                // ImageIO retains palette indices as raster samples. Expanding
                // them to RGB here would change fromLevel() and height imports.
                let mut png = png::Decoder::new(input).read_info()?;
                let mut bytes = vec![0; png.output_buffer_size().ok_or("PNG size overflow")?];
                let info = png.next_frame(&mut bytes)?;
                bytes.truncate(info.buffer_size());
                let bits = info.bit_depth as u8;
                if info.color_type == png::ColorType::Indexed {
                    let colors = png.info().palette.as_deref().ok_or("missing PNG palette")?;
                    let alpha = png.info().trns.as_deref().unwrap_or_default();
                    indexed_alpha = alpha.iter().any(|&n| n != 255);
                    palette = Some(
                        colors
                            .chunks_exact(3)
                            .enumerate()
                            .map(|(i, c)| {
                                u32::from_be_bytes([
                                    alpha.get(i).copied().unwrap_or(255),
                                    c[0],
                                    c[1],
                                    c[2],
                                ])
                            })
                            .collect(),
                    );
                }
                let samples = match bits {
                    16 => DecodingResult::U16(
                        bytes
                            .chunks_exact(2)
                            .map(|b| u16::from_be_bytes([b[0], b[1]]))
                            .collect(),
                    ),
                    8 => DecodingResult::U8(bytes),
                    _ => unpack(bytes, info.width, bits)?,
                };
                (
                    info.width,
                    info.height,
                    bits,
                    info.color_type.samples(),
                    samples,
                )
            } else {
                let image = image::ImageReader::new(input)
                    .with_guessed_format()?
                    .decode()?;
                let (w, h) = (image.width(), image.height());
                let stride = image.color().channel_count() as usize;
                let bits = (image.color().bits_per_pixel() as usize / stride) as u8;
                let samples = match image {
                    DynamicImage::ImageLuma8(v) => DecodingResult::U8(v.into_raw()),
                    DynamicImage::ImageLumaA8(v) => DecodingResult::U8(v.into_raw()),
                    DynamicImage::ImageRgb8(v) => DecodingResult::U8(v.into_raw()),
                    DynamicImage::ImageRgba8(v) => DecodingResult::U8(v.into_raw()),
                    DynamicImage::ImageLuma16(v) => DecodingResult::U16(v.into_raw()),
                    DynamicImage::ImageLumaA16(v) => DecodingResult::U16(v.into_raw()),
                    DynamicImage::ImageRgb16(v) => DecodingResult::U16(v.into_raw()),
                    DynamicImage::ImageRgba16(v) => DecodingResult::U16(v.into_raw()),
                    _ => return Err("unsupported image raster".into()),
                };
                (w, h, bits, stride, samples)
            };
        if channel.is_some() && stride < 3 && bits <= 8 && palette.is_none() {
            return Err("Colour channel selected for grey scale image".into());
        }
        let channel = channel.unwrap_or(0);
        let n = match &samples {
            DecodingResult::U8(v) if bits <= 8 => v.len(),
            DecodingResult::U16(v) => v.len(),
            DecodingResult::I16(v) => v.len(),
            DecodingResult::U32(v) => v.len(),
            DecodingResult::F32(v) => v.len(),
            DecodingResult::F64(v) => v.len(),
            _ => return Err("unsupported height map sample type".into()),
        };
        if channel >= stride
            || (w as usize)
                .checked_mul(h as usize)
                .and_then(|n| n.checked_mul(stride))
                != Some(n)
        {
            return Err("invalid height map raster".into());
        }
        Ok(Self {
            width: w as usize,
            height: h as usize,
            bits,
            samples,
            stride,
            channel,
            palette,
            alpha: indexed_alpha || matches!(stride, 2 | 4),
        })
    }
    pub fn limits(&self) -> [f64; 2] {
        match self.samples {
            DecodingResult::I16(_) => [i16::MIN as f64, i16::MAX as f64],
            DecodingResult::F32(_) => [f32::MIN as f64, f32::MAX as f64],
            DecodingResult::F64(_) => [f64::MIN, f64::MAX],
            _ => [0., ((1u64 << self.bits) - 1) as f64],
        }
    }
    pub fn floating(&self) -> bool {
        matches!(
            self.samples,
            DecodingResult::F32(_) | DecodingResult::F64(_)
        )
    }
    pub fn range(&self) -> [f64; 2] {
        let mut range = [f64::MAX, f64::MIN];
        let limits = self.limits();
        for y in 0..self.height {
            for x in 0..self.width {
                let n = self.sample(x as i32, y as i32);
                range = [range[0].min(n), range[1].max(n)];
                if range == limits {
                    return range;
                }
            }
        }
        range
    }
    pub fn sample(&self, x: i32, y: i32) -> f64 {
        let (x, y) = (x as usize, y as usize);
        if x >= self.width || y >= self.height {
            return match self.samples {
                DecodingResult::I16(_) => i16::MIN as f64,
                DecodingResult::F32(_) => f32::MIN as f64,
                DecodingResult::F64(_) => f64::MIN,
                _ => 0.,
            };
        }
        let i = (x + self.width * y) * self.stride + self.channel;
        match &self.samples {
            DecodingResult::U8(v) => v[i] as f64,
            DecodingResult::U16(v) => v[i] as f64,
            DecodingResult::U32(v) => v[i] as f64,
            DecodingResult::I16(v) => v[i] as f64,
            DecodingResult::F32(v) => v[i] as f64,
            DecodingResult::F64(v) => v[i],
            _ => unreachable!(),
        }
    }
}

impl Bitmap {
    pub fn colour(&self, x: i32, y: i32) -> Result<u32> {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return Ok(0);
        }
        if let Some(palette) = &self.palette {
            return palette
                .get(self.sample(x, y) as usize)
                .copied()
                .ok_or_else(|| "invalid palette index".into());
        }
        let offset = (x as usize + self.width * y as usize) * self.stride;
        let channel = |i: usize| -> Result<u32> {
            Ok(match &self.samples {
                DecodingResult::U8(v) => u32::from(v[offset + i]),
                DecodingResult::U16(v) => (u32::from(v[offset + i]) + 128) / 257,
                _ => return Err("unsupported colour raster".into()),
            })
        };
        let (r, g, b) = if self.stride >= 3 {
            (channel(0)?, channel(1)?, channel(2)?)
        } else {
            let linear = self.sample(x, y) / ((1u64 << self.bits.min(32)) - 1) as f64;
            let srgb = if self.bits < 8 {
                linear
            } else if linear <= 0.0031308 {
                12.92 * linear
            } else {
                1.055 * linear.powf(1. / 2.4) - 0.055
            };
            let value = (srgb.clamp(0., 1.) * 255.).round() as u32;
            (value, value, value)
        };
        let alpha = if matches!(self.stride, 2 | 4) {
            channel(self.stride - 1)?
        } else {
            255
        };
        Ok((alpha << 24) | (r << 16) | (g << 8) | b)
    }
}

// Packed low-bit-depth images pad each scanline to a byte boundary.
fn unpack(raw: Vec<u8>, width: u32, bits: u8) -> Result<DecodingResult> {
    if !matches!(bits, 1 | 2 | 4) || width == 0 {
        return Err("unsupported packed raster".into());
    }
    let width = width as usize;
    let per = 8 / bits as usize;
    let stride = width.div_ceil(per);
    let mut values = Vec::with_capacity(raw.len() / stride * width);
    for row in raw.chunks_exact(stride) {
        for x in 0..width {
            values
                .push((row[x / per] >> ((per - 1 - x % per) * bits as usize)) & ((1 << bits) - 1));
        }
    }
    Ok(DecodingResult::U8(values))
}
