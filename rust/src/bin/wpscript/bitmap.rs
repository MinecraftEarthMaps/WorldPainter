// SPDX-License-Identifier: GPL-3.0-or-later
pub mod rgb;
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
    palette: Option<Vec<u32>>,
    pub alpha: bool,
}

/// Co-registered byte masks in scanline order. Each slice belongs to a
/// single WorldPainter tile, even when the image starts at a negative offset.
pub(super) fn mask_runs<const N: usize>(
    masks: [&Bitmap; N],
    [dx, dy]: [i32; 2],
) -> Option<impl Iterator<Item = (i32, i32, [&[u8]; N])>> {
    let (width, height) = (masks[0].width, masks[0].height);
    let mut data: [&[u8]; N] = [&[]; N];
    for (dst, mask) in data.iter_mut().zip(masks) {
        let DecodingResult::U8(samples) = &mask.samples else {
            return None;
        };
        if mask.stride != 1 || (mask.width, mask.height) != (width, height) {
            return None;
        }
        *dst = samples;
    }
    let (mut x, mut y) = (0, 0);
    Some(std::iter::from_fn(move || {
        while y < height && width != 0 {
            let (wx, wy) = (dx.wrapping_add(x as i32), dy.wrapping_add(y as i32));
            let len = (width - x).min(128 - (wx as usize & 127));
            let start = y * width + x;
            let rows = data.map(|bytes| &bytes[start..start + len]);
            x += len;
            if x == width {
                x = 0;
                y += 1;
            }
            // Empty spans also skip copy-on-write tile access.
            if rows.iter().any(|row| *row != &[0u8; 128][..len]) {
                return Some((wx, wy, rows));
            }
        }
        None
    }))
}

// A single MC Earth Maps elevation grid can exceed the decoder's
// 256 MiB default. Retain the strip, metadata and signed index limits.
fn budget_tiff<R: std::io::Read + std::io::Seek>(
    mut image: Decoder<R>,
    w: u32,
    h: u32,
    bands: u16,
) -> Result<Decoder<R>> {
    let Some(budget) = super::launcher::raster_budget() else {
        return Ok(image);
    };
    let pixels = u64::from(w) * u64::from(h);
    if bands == 0 {
        return Err("TIFF has no sample bands".into());
    }
    if pixels > i32::MAX as u64 / u64::from(bands) {
        return Err("java.lang.OutOfMemoryError: TIFF exceeds Java raster sample capacity".into());
    }
    // Packed sample masks expand to one byte per sample after decoding.
    let bytes = image.image_buffer_layout()?.complete_len;
    if bytes > budget || pixels * u64::from(bands) > budget as u64 {
        return Err(format!(
            "java.lang.OutOfMemoryError: TIFF {w}x{h} exceeds the {budget}-byte raster budget"
        )
        .into());
    }
    let mut limits = tiff::decoder::Limits::default();
    if bytes > limits.decoding_buffer_size {
        limits.decoding_buffer_size = bytes;
        image = image.with_limits(limits);
    }
    Ok(image)
}

impl Bitmap {
    pub fn load(file: &str) -> Result<Self> {
        Self::read_image(file)?.ok_or_else(|| format!("Unsupported image: {file}").into())
    }
    // ImageIO.read returns null when no reader recognises the stream.
    // Errors from a recognised decoder must still reach the script.
    pub fn read_image(file: &str) -> Result<Option<Self>> {
        Self::decode(reader(file)?)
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
        Self::decode(Cursor::new(data))
    }
    fn decode(mut input: impl BufRead + std::io::Seek) -> Result<Option<Self>> {
        let header = input.fill_buf()?;
        let mut palette = None;
        let mut indexed_alpha = false;
        let (w, h, bits, stride, samples) =
            if matches!(header, [73, 73, 42 | 43, 0, ..] | [77, 77, 0, 42 | 43, ..]) {
                let mut image = Decoder::new(input)?;
                let (w, h) = image.dimensions()?;
                let color = image.colortype()?;
                let bits = color.bit_depth();
                let mut image = budget_tiff(image, w, h, color.num_samples())?;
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
                    // ImageIO pads short PLTEs to 2^bits entries. RGB repeats
                    // the last entry, while missing tRNS samples are opaque.
                    let last = (colors.len() / 3)
                        .checked_sub(1)
                        .ok_or("empty PNG palette")?;
                    palette = Some(
                        (0..1usize << bits)
                            .map(|i| {
                                let p = i.min(last) * 3;
                                u32::from_be_bytes([
                                    alpha.get(i).copied().unwrap_or(255),
                                    colors[p],
                                    colors[p + 1],
                                    colors[p + 2],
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
                let stride = info.color_type.samples();
                let (samples, bits, stride) = match (info.color_type, png.info().trns.as_deref()) {
                    (png::ColorType::Rgb | png::ColorType::Grayscale, Some(key)) => {
                        // ImageIO supplies a separate alpha band on colour-key PNGs.
                        let samples = match samples {
                            DecodingResult::U8(mut data) => {
                                if bits < 8 {
                                    let scale = 255 / ((1 << bits) - 1);
                                    for v in &mut data {
                                        *v *= scale;
                                    }
                                }
                                insert_alpha(&mut data, stride, key, u8::MAX)?;
                                DecodingResult::U8(data)
                            }
                            DecodingResult::U16(mut data) => {
                                let key = key
                                    .chunks_exact(2)
                                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                                    .collect::<Vec<_>>();
                                insert_alpha(&mut data, stride, &key, u16::MAX)?;
                                DecodingResult::U16(data)
                            }
                            _ => unreachable!(),
                        };
                        (samples, bits.max(8), stride + 1)
                    }
                    _ => (samples, bits, stride),
                };
                (info.width, info.height, bits, stride, samples)
            } else {
                let reader = image::ImageReader::new(input).with_guessed_format()?;
                if !reader
                    .format()
                    .is_some_and(|format| format.reading_enabled())
                {
                    return Ok(None);
                }
                let image = reader.decode()?;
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
        let n = match &samples {
            DecodingResult::U8(v) if bits <= 8 => v.len(),
            DecodingResult::U16(v) => v.len(),
            DecodingResult::I16(v) => v.len(),
            DecodingResult::U32(v) => v.len(),
            DecodingResult::F32(v) => v.len(),
            DecodingResult::F64(v) => v.len(),
            _ => return Err("unsupported height map sample type".into()),
        };
        if stride == 0
            || (w as usize)
                .checked_mul(h as usize)
                .and_then(|n| n.checked_mul(stride))
                != Some(n)
        {
            return Err("invalid height map raster".into());
        }
        Ok(Some(Self {
            width: w as usize,
            height: h as usize,
            bits,
            samples,
            stride,
            palette,
            alpha: indexed_alpha || matches!(stride, 2 | 4),
        }))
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
    pub fn byte_grid(&self) -> Option<(&[u8], usize)> {
        match &self.samples {
            DecodingResult::U8(data) if self.stride == 1 && self.width > 0 => {
                Some((data, self.width))
            }
            _ => None,
        }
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
        self.band(x, y, 0)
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
            return Ok(palette
                .get(self.band(x, y, 0) as usize)
                .copied()
                .unwrap_or(0));
        }
        let offset = (x as usize + self.width * y as usize) * self.stride;
        let channel = |i: usize| -> Result<u32> {
            Ok(match &self.samples {
                DecodingResult::U8(v) => u32::from(v[offset + i]),
                DecodingResult::U16(v) => (u32::from(v[offset + i]) + 128) / 257,
                DecodingResult::I16(v) => {
                    (v[offset + i].max(0) as f32 * (255. / 32767.)).round() as u32
                }
                DecodingResult::F32(v) => (v[offset + i].clamp(0., 1.) * 255.).round() as u32,
                DecodingResult::F64(v) => (v[offset + i].clamp(0., 1.) * 255.).round() as u32,
                DecodingResult::U32(v) => {
                    (f64::from(v[offset + i]) * (255. / f64::from(u32::MAX))).round() as u32
                }
                _ => return Err("unsupported colour raster".into()),
            })
        };
        let (r, g, b) = if self.stride >= 3 {
            (channel(0)?, channel(1)?, channel(2)?)
        } else {
            let value = match &self.samples {
                DecodingResult::U8(v) if self.bits < 8 => {
                    u32::from(v[offset]) * 255 / ((1 << self.bits) - 1)
                }
                DecodingResult::U8(v) => u32::from(rgb::SRGB[usize::from(v[offset]) * 257]),
                DecodingResult::U16(v) => u32::from(rgb::SRGB[usize::from(v[offset])]),
                DecodingResult::I16(v) => u32::from(
                    rgb::SRGB[(v[offset] as f32 / 32767. * 65535.)
                        .round()
                        .clamp(0., 65535.) as usize],
                ),
                DecodingResult::U32(v) => u32::from(
                    rgb::SRGB[(v[offset] as f64 / u32::MAX as f64 * 65535.).round() as usize],
                ),
                DecodingResult::F32(v) => {
                    u32::from(rgb::SRGB[(v[offset].clamp(0., 1.) * 65535.).round() as usize])
                }
                DecodingResult::F64(v) => {
                    u32::from(rgb::SRGB[(v[offset].clamp(0., 1.) * 65535.).round() as usize])
                }
                _ => return Err("unsupported colour raster".into()),
            };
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

// Expand backwards so a large mask needs only the extra alpha samples.
fn insert_alpha<T: Copy + PartialEq + Default>(
    data: &mut Vec<T>,
    bands: usize,
    key: &[T],
    opaque: T,
) -> Result<()> {
    let key = key.get(..bands).ok_or("invalid PNG transparency key")?;
    let count = data.len() / bands;
    data.try_reserve_exact(count)?;
    data.resize(data.len() + count, T::default());
    for i in (0..count).rev() {
        let src = i * bands;
        let dest = src + i;
        let transparent = &data[src..src + bands] == key;
        data.copy_within(src..src + bands, dest);
        data[dest + bands] = if transparent { T::default() } else { opaque };
    }
    Ok(())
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
            alpha: self.alpha,
            palette: self.palette.clone(),
            samples,
        }
    }
}
impl Bitmap {
    pub fn new(width: usize, height: usize, kind: i32) -> Result<Self> {
        let (bits, stride) = match kind {
            1 | 4 | 5 => (8, 3),
            6 => (8, 4),
            12 => (1, 1),
            13 => (8, 1),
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
            alpha: stride == 4,
            palette: rgb::default_palette(kind),
            samples,
        })
    }
    pub fn set_palette(&mut self, kind: i32, colors: Vec<u32>) -> Result<()> {
        if !matches!(kind, 12 | 13) || colors.is_empty() || colors.len() > 256 {
            return Err("invalid index colour model".into());
        }
        if kind == 12 {
            self.bits = match colors.len() {
                1..=2 => 1,
                3..=4 => 2,
                5..=16 => 4,
                _ => return Err("binary image palette exceeds 16 entries".into()),
            };
        }
        self.alpha = colors.iter().any(|c| c >> 24 != 255);
        self.palette = Some(colors);
        Ok(())
    }
    pub fn palette(&self) -> Option<&[u32]> {
        self.palette.as_deref()
    }
    pub fn indexed(&self) -> bool {
        self.palette.is_some()
    }
    pub fn write_png(&self, path: &str) -> Result<()> {
        use std::{
            fs::File,
            io::{BufWriter, Write},
        };
        if !matches!(self.bits, 1 | 2 | 4 | 8 | 16)
            || (self.bits < 8 && self.stride != 1)
            || !matches!(self.samples, DecodingResult::U8(_) | DecodingResult::U16(_))
        {
            return super::canvas::Canvas::from_bitmap(self)?.write(path);
        }
        let mut out = BufWriter::new(File::create(path)?);
        let mut enc = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        if let Some(palette) = &self.palette {
            enc.set_color(png::ColorType::Indexed);
            enc.set_palette(
                palette
                    .iter()
                    .flat_map(|c| {
                        let [_, r, g, b] = c.to_be_bytes();
                        [r, g, b]
                    })
                    .collect::<Vec<_>>(),
            );
            if self.alpha {
                enc.set_trns(palette.iter().map(|c| (c >> 24) as u8).collect::<Vec<_>>());
            }
        } else {
            enc.set_color(match self.stride {
                1 => png::ColorType::Grayscale,
                2 => png::ColorType::GrayscaleAlpha,
                3 => png::ColorType::Rgb,
                4 => png::ColorType::Rgba,
                _ => return Err("unsupported PNG bands".into()),
            });
        }
        enc.set_depth(match self.bits {
            1 => png::BitDepth::One,
            2 => png::BitDepth::Two,
            4 => png::BitDepth::Four,
            8 => png::BitDepth::Eight,
            16 => png::BitDepth::Sixteen,
            _ => unreachable!(),
        });
        let mut writer = enc.write_header()?;
        match &self.samples {
            DecodingResult::U8(a) if self.bits < 8 => {
                // PNG packs the first sample into the high bits, padding
                // each row separately even for a partial final byte.
                let per_byte = 8 / self.bits as usize;
                let mut row = vec![0u8; self.width.div_ceil(per_byte)];
                let mut stream = writer.stream_writer()?;
                for line in a.chunks_exact(self.width) {
                    row.fill(0);
                    for (x, &v) in line.iter().enumerate() {
                        row[x / per_byte] |=
                            v << ((per_byte - 1 - x % per_byte) * self.bits as usize);
                    }
                    stream.write_all(&row)?;
                }
                stream.finish()?;
            }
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
