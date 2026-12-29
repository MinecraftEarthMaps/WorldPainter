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
