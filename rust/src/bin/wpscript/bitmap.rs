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
    pub stride: usize,
    pub channel: usize,
    palette: Option<Vec<u32>>,
    pub alpha: bool,
}

impl Bitmap {
    pub fn load(file: &str, channel: Option<usize>) -> Result<Self> {
        Self::decode(reader(file)?, channel)
    }
    pub fn terrain_icon(key: &str) -> Result<Option<Self>> {
        use std::io::{Cursor, Read};
        let mut icons =
            zip::ZipArchive::new(Cursor::new(include_bytes!("terrain-icons.zip").as_slice()))?;
        let mut entry = match icons.by_name(&format!("{key}.png")) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        Ok(Some(Self::decode(Cursor::new(data), None)?))
    }
    fn decode(mut input: impl BufRead + std::io::Seek, channel: Option<usize>) -> Result<Self> {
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
    pub fn rgba(width: usize, height: usize, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            bits: 8,
            samples: DecodingResult::U8(pixels),
            stride: 4,
            channel: 0,
            palette: None,
            alpha: true,
        }
    }
    pub fn range(&self, band: usize) -> [f64; 2] {
        let mut range = [f64::MAX, f64::MIN];
        let limits = self.limits();
        for y in 0..self.height {
            for x in 0..self.width {
                let n = self.band(x as i32, y as i32, band);
                range = [range[0].min(n), range[1].max(n)];
                if range == limits {
                    return range;
                }
            }
        }
        range
    }
    // Integer samples already equal Math.round(getHeight(...)). Resolve
    // the sample format and bounds once for each vertical run of the mask.
    pub fn map_column(
        &self,
        x: i32,
        y: i32,
        channel: usize,
        table: &[i32],
        out: &mut [i32],
    ) -> bool {
        let (x, y) = (x as usize, y as usize);
        if x >= self.width || y >= self.height || out.len() > self.height - y {
            return false;
        }
        let start = (x + self.width * y) * self.stride + channel;
        let step = self.width * self.stride;
        fn map<T: Copy + Into<i64>>(samples: &[T], step: usize, table: &[i32], out: &mut [i32]) {
            for (level, sample) in out.iter_mut().zip(samples.iter().step_by(step)) {
                *level = table.get((*sample).into() as usize).copied().unwrap_or(-1);
            }
        }
        match &self.samples {
            DecodingResult::U8(v) => map(&v[start..], step, table, out),
            DecodingResult::U16(v) => map(&v[start..], step, table, out),
            DecodingResult::I16(v) => map(&v[start..], step, table, out),
            DecodingResult::U32(v) => map(&v[start..], step, table, out),
            _ => return false,
        }
        true
    }
    pub fn sample(&self, x: i32, y: i32) -> f64 {
        self.band(x, y, self.channel)
    }
    pub fn band(&self, x: i32, y: i32, channel: usize) -> f64 {
        let (x, y) = (x as usize, y as usize);
        if x >= self.width || y >= self.height {
            return match self.samples {
                DecodingResult::I16(_) => i16::MIN as f64,
                DecodingResult::F32(_) => f32::MIN as f64,
                DecodingResult::F64(_) => f64::MIN,
                _ => 0.,
            };
        }
        let i = (x + self.width * y) * self.stride + channel;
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
                .get(self.band(x, y, 0) as usize)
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
            let linear = self.band(x, y, 0) / ((1u64 << self.bits.min(32)) - 1) as f64;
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

// A compiled height map may retain a reference to a raster. Copy on the
// first subsequent write, never for a read-only channel or a repeated map.
impl Clone for Bitmap {
    fn clone(&self) -> Self {
        use DecodingResult::*;
        let samples = match &self.samples {
            U8(v) => U8(v.clone()),
            U16(v) => U16(v.clone()),
            I16(v) => I16(v.clone()),
            U32(v) => U32(v.clone()),
            F32(v) => F32(v.clone()),
            F64(v) => F64(v.clone()),
            _ => unreachable!("unsupported samples excluded at load"),
        };
        Self {
            width: self.width,
            height: self.height,
            bits: self.bits,
            stride: self.stride,
            channel: self.channel,
            alpha: self.alpha,
            palette: self.palette.clone(),
            samples,
        }
    }
}
impl Bitmap {
    pub fn new(width: usize, height: usize, kind: i32) -> Result<Self> {
        let (bits, stride) = match kind {
            1 => (8, 3),
            10 => (8, 1),
            11 => (16, 1),
            _ => return Err("unsupported image type".into()),
        };
        let n = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(stride))
            .filter(|&n| n > 0 && n <= i32::MAX as usize)
            .ok_or("invalid raster size")?;
        let samples = if bits == 16 {
            DecodingResult::U16(vec![0; n])
        } else {
            DecodingResult::U8(vec![0; n])
        };
        Ok(Self {
            width,
            height,
            bits,
            stride,
            channel: 0,
            alpha: false,
            palette: None,
            samples,
        })
    }
    pub fn indexed(&self) -> bool {
        self.palette.is_some()
    }
    pub fn write_png(&self, path: &str) -> Result<()> {
        use std::{
            fs::File,
            io::{BufWriter, Write},
        };
        if self.palette.is_some()
            || !matches!(self.bits, 8 | 16)
            || !matches!(self.samples, DecodingResult::U8(_) | DecodingResult::U16(_))
        {
            return super::canvas::Canvas::from_bitmap(self)?.write(path);
        }
        let mut out = BufWriter::new(File::create(path)?);
        let mut enc = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        enc.set_color(match self.stride {
            1 => png::ColorType::Grayscale,
            2 => png::ColorType::GrayscaleAlpha,
            3 => png::ColorType::Rgb,
            4 => png::ColorType::Rgba,
            _ => return Err("unsupported PNG bands".into()),
        });
        enc.set_depth(if self.bits == 16 {
            png::BitDepth::Sixteen
        } else {
            png::BitDepth::Eight
        });
        let mut writer = enc.write_header()?;
        match &self.samples {
            DecodingResult::U8(a) => writer.write_image_data(a)?,
            DecodingResult::U16(a) => {
                let mut stream = writer.stream_writer()?;
                let mut row = Vec::with_capacity(self.width * self.stride * 2);
                for values in a.chunks_exact(self.width * self.stride) {
                    row.clear();
                    row.extend(values.iter().flat_map(|n| n.to_be_bytes()));
                    stream.write_all(&row)?;
                }
                stream.finish()?;
            }
            _ => unreachable!(),
        }
        writer.finish()?;
        out.flush()?;
        Ok(())
    }
}

// WritableRaster.get/setSamples (one band) and get/setPixels (all bands).
// Process a view of the caller's array, including its byte offset. The array
// can be larger than the rectangle and the remaining elements must survive.
pub fn transfer(
    image: &mut std::sync::Arc<Bitmap>,
    [x, y, w, h]: [usize; 4],
    band: Option<usize>,
    values: rquickjs::Value<'_>,
    write: bool,
) -> Result<()> {
    use rquickjs::TypedArray;
    if x > image.width
        || y > image.height
        || w > image.width - x
        || h > image.height - y
        || band.is_some_and(|b| b >= image.stride)
    {
        return Err("Invalid sample bounds or band".into());
    }
    if w == 0 || h == 0 {
        return Ok(());
    }
    let stride = image.stride;
    let step = if band.is_some() { stride } else { 1 };
    let width = w * (stride / step);
    let start = (y * image.width + x) * stride + band.unwrap_or(0);
    let pitch = image.width * stride;
    let offsets = || {
        (0..h).flat_map(|row| {
            let base = start + row * pitch;
            (0..width).map(move |col| base + col * step)
        })
    };
    // Select both conversions outside the pixel loop. Use byte chunks so
    // that even an unaligned backing store requires no typed pointer cast.
    fn copy<const N: usize>(
        image: &mut std::sync::Arc<Bitmap>,
        offsets: impl Iterator<Item = usize>,
        bytes: &mut [u8],
        count: usize,
        write: bool,
        decode: impl Fn([u8; N]) -> f64,
        encode: impl Fn(f64) -> [u8; N],
    ) -> Result<()> {
        if bytes.len() / N < count {
            return Err("Sample buffer too small".into());
        }
        if write {
            let bitmap = std::sync::Arc::make_mut(image);
            let store = |put: &mut dyn FnMut(usize, f64)| {
                for (i, b) in offsets.zip(bytes.chunks_exact(N)) {
                    put(i, decode(b.try_into().unwrap()));
                }
            };
            let mask = ((1u16 << bitmap.bits.min(8)) - 1) as u8;
            match &mut bitmap.samples {
                DecodingResult::U8(a) => store(&mut |i, n| a[i] = n as i32 as u8 & mask),
                DecodingResult::U16(a) => store(&mut |i, n| a[i] = n as i32 as u16),
                DecodingResult::I16(a) => store(&mut |i, n| a[i] = n as i32 as i16),
                DecodingResult::U32(a) => store(&mut |i, n| a[i] = n as i32 as u32),
                DecodingResult::F32(a) => store(&mut |i, n| a[i] = n as f32),
                DecodingResult::F64(a) => store(&mut |i, n| a[i] = n),
                _ => unreachable!(),
            }
        } else {
            macro_rules! load {
                ($data:ident) => {
                    for (i, out) in offsets.zip(bytes.chunks_exact_mut(N)) {
                        out.copy_from_slice(&encode($data[i] as f64));
                    }
                };
            }
            match &image.samples {
                DecodingResult::U8(a) => load!(a),
                DecodingResult::U16(a) => load!(a),
                DecodingResult::I16(a) => load!(a),
                DecodingResult::U32(a) => load!(a),
                DecodingResult::F32(a) => load!(a),
                DecodingResult::F64(a) => load!(a),
                _ => unreachable!(),
            }
        }
        Ok(())
    }
    // The only callers are pinned typed arrays on this single-threaded
    // runtime. We never expose shared backing stores or call JS during copy.
    macro_rules! bytes {
        ($array:ident) => {{
            let mut ptr = $array.as_raw().ok_or("Detached sample buffer")?;
            // SAFETY: the owning array stays alive until copy returns. No
            // detachment, resizing or aliased access can occur in that scope.
            unsafe { ptr.as_mut() }
        }};
    }
    let count = width * h;
    if let Ok(a) = TypedArray::<i32>::from_value(values.clone()) {
        let uint = matches!(image.samples, DecodingResult::U32(_));
        copy(
            image,
            offsets(),
            bytes!(a),
            count,
            write,
            |v| i32::from_ne_bytes(v) as f64,
            |v| {
                if uint {
                    (v as u32 as i32).to_ne_bytes()
                } else {
                    (v as i32).to_ne_bytes()
                }
            },
        )
    } else if let Ok(a) = TypedArray::<f32>::from_value(values.clone()) {
        copy(
            image,
            offsets(),
            bytes!(a),
            count,
            write,
            |v| f32::from_ne_bytes(v) as f64,
            |v| (v as f32).to_ne_bytes(),
        )
    } else if let Ok(a) = TypedArray::<f64>::from_value(values) {
        copy(
            image,
            offsets(),
            bytes!(a),
            count,
            write,
            f64::from_ne_bytes,
            f64::to_ne_bytes,
        )
    } else {
        Err("Expected int[], float[] or double[]".into())
    }
}
