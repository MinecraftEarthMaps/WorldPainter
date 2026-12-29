// SPDX-License-Identifier: GPL-3.0-or-later
use super::host::reader;
use tiff::decoder::{Decoder, DecodingResult};
use wp_slope::anvil::Result;

pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub bits: u8,
    samples: DecodingResult,
    stride: usize,
    channel: usize,
}

impl Bitmap {
    pub fn load(file: &str, channel: Option<usize>) -> Result<Self> {
        let mut image = Decoder::new(reader(file)?)?;
        let (w, h) = image.dimensions()?;
        let color = image.colortype()?;
        let stride = usize::from(color.num_samples());
        let bits = color.bit_depth();
        if channel.is_some() && stride < 3 {
            return Err("Colour channel selected for grey scale image".into());
        }
        let channel = channel.unwrap_or(0);
        let samples = image.read_image()?;
        let n = match &samples {
            DecodingResult::U8(v) if bits == 8 => v.len(),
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
        })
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
            let srgb = if linear <= 0.0031308 {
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
