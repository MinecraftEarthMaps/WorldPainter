// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional regional skylight and leaf-distance propagation. Keep the native
//! first pass, material palette, finalisation, light packing and local fixups.
use super::*;
use opencl3::{
    command_queue::CommandQueue,
    context::Context,
    device::{get_all_devices, Device, CL_DEVICE_TYPE_GPU},
    kernel::Kernel,
    memory::{Buffer, ClMem, CL_MEM_READ_ONLY, CL_MEM_READ_WRITE},
    program::Program,
    types::CL_BLOCKING,
};
use std::{
    ptr,
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};

type DeviceResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const MAX_CELLS: usize = 48 * 1024 * 1024;
type Queue = Mutex<Option<Gpu>>;
static POOL: OnceLock<Vec<Queue>> = OnceLock::new();

struct Planes {
    input: Buffer<u16>,
    a: Buffer<u16>,
    b: Buffer<u16>,
    capacity: usize,
}

struct Gpu {
    context: Arc<Context>,
    queue: CommandQueue,
    kernels: [(Kernel, Kernel); 2],
    planes: Option<Planes>,
    adj: Option<(usize, Buffer<[u32; 4]>)>,
    cells: Vec<u16>,
    result: Vec<u16>,
    neighbors: Vec<[u32; 4]>,
}

impl Gpu {
    fn open() -> DeviceResult<Vec<Queue>> {
        let id = get_all_devices(CL_DEVICE_TYPE_GPU)?
            .into_iter()
            .find(|id| {
                let d = Device::new(*id);
                d.available().unwrap_or(false)
                    && d.compiler_available().unwrap_or(false)
                    && d.endian_little().ok() == Some(cfg!(target_endian = "little"))
                    && d.global_mem_size().unwrap_or(0) >= 8 * MAX_CELLS as u64
                    && d.max_mem_alloc_size().unwrap_or(0) >= 2 * MAX_CELLS as u64
            })
            .ok_or("no available OpenCL GPU")?;
        let device = Device::new(id);
        let context = Arc::new(Context::from_device(&device)?);
        let program =
            Program::create_and_build_from_source(&context, include_str!("propagate.cl"), "")?;
        let two = std::env::var("MCEM_LIGHTING_QUEUES").as_deref() == Ok("2")
            && device.global_mem_size()? >= 16 * MAX_CELLS as u64;
        let mut queues = Vec::new();
        for _ in 0..if two { 2 } else { 1 } {
            let kernels = [
                (
                    Kernel::create(&program, "seed")?,
                    Kernel::create(&program, "spread")?,
                ),
                (
                    Kernel::create(&program, "seed_sky")?,
                    Kernel::create(&program, "spread_sky")?,
                ),
            ];
            queues.push(Mutex::new(Some(Self {
                context: context.clone(),
                queue: CommandQueue::create_default(&context, 0)?,
                kernels,
                planes: None,
                adj: None,
                cells: Vec::new(),
                result: Vec::new(),
                neighbors: Vec::new(),
            })));
        }
        eprintln!(
            "=== GPU lighting: {} ({} queues, skylight, block light and leaves)",
            device.name()?,
            queues.len()
        );
        Ok(queues)
    }

    fn run(&mut self, n: usize, stride: u32, compact: bool) -> DeviceResult<()> {
        let (seed, spread) = &self.kernels[compact as usize];
        let words = self.cells.len();
        self.result
            .try_reserve_exact(words.saturating_sub(self.result.len()))?;
        self.result.resize(words, 0);
        let neighbors = &self.neighbors;
        // SAFETY: the in-order queue reads and writes exactly ceil(n * bytes_per_cell / 2) words per
        // plane, and one uint4 per column. All host transfers are blocking.
        // Prefix/suffix sentinels and prevalidated column offsets keep each
        // neighbour access in range. The queue and kernels have one owner.
        unsafe {
            // One capacity per queue, shared by byte and word kernels. Drop
            // old buffers before growing so a larger region never doubles VRAM.
            if self.planes.as_ref().is_none_or(|p| p.capacity < words) {
                self.planes = None;
                let capacity = words.next_multiple_of(1024 * 1024).min(MAX_CELLS);
                self.planes = Some(Planes {
                    capacity,
                    input: Buffer::create(
                        &self.context,
                        CL_MEM_READ_ONLY,
                        capacity,
                        ptr::null_mut(),
                    )?,
                    a: Buffer::create(&self.context, CL_MEM_READ_WRITE, capacity, ptr::null_mut())?,
                    b: Buffer::create(&self.context, CL_MEM_READ_WRITE, capacity, ptr::null_mut())?,
                });
            }
            if self
                .adj
                .as_ref()
                .is_none_or(|(len, _)| *len < neighbors.len())
            {
                self.adj = None;
                self.adj = Some((
                    neighbors.len(),
                    Buffer::create(
                        &self.context,
                        CL_MEM_READ_ONLY,
                        neighbors.len(),
                        ptr::null_mut(),
                    )?,
                ));
            }
            let Planes { input, a, b, .. } = self.planes.as_mut().unwrap();
            let (_, adj) = self.adj.as_mut().unwrap();
            self.queue
                .enqueue_write_buffer(input, CL_BLOCKING, 0, &self.cells, &[])?;
            self.queue
                .enqueue_write_buffer(adj, CL_BLOCKING, 0, neighbors, &[])?;
            seed.set_arg(0, &input.get())?;
            seed.set_arg(1, &a.get())?;
            self.queue
                .enqueue_nd_range_kernel(seed.get(), 1, ptr::null(), &n, ptr::null(), &[])?;
            spread.set_arg(0, &input.get())?;
            spread.set_arg(1, &adj.get())?;
            spread.set_arg(4, &stride)?;
            if !compact {
                spread.set_arg(5, &1u32)?;
            }
            // Each edge loses at least one level. Sources begin at 15,
            // so fourteen synchronous sweeps reach the last lit voxel.
            for _ in 0..14 {
                spread.set_arg(2, &a.get())?;
                spread.set_arg(3, &b.get())?;
                self.queue.enqueue_nd_range_kernel(
                    spread.get(),
                    1,
                    ptr::null(),
                    &n,
                    ptr::null(),
                    &[],
                )?;
                std::mem::swap(a, b);
            }
            self.queue
                .enqueue_read_buffer(a, CL_BLOCKING, 0, &mut self.result, &[])?;
        }
        Ok(())
    }

    fn dispatch(
        &mut self,
        volume: &LightVolume,
        low: usize,
        stride: usize,
        compact: bool,
    ) -> DeviceResult<()> {
        let count = volume.adjacent.len();
        let n = count * stride;
        let words = if compact { n.div_ceil(2) } else { n };
        self.cells
            .try_reserve_exact(words.saturating_sub(self.cells.len()))?;
        self.cells.resize(words, 0);
        let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut self.cells);
        let step = if compact { 1 } else { 2 };
        self.neighbors.clear();
        self.neighbors.try_reserve_exact(count)?;
        for (i, &near) in volume.adjacent.iter().enumerate() {
            self.neighbors.push(near.map(|col| (col * stride) as u32));
            let dst = &mut bytes[i * stride * step..(i + 1) * stride * step];
            if i == 0 {
                if compact {
                    dst.fill(15)
                } else {
                    bytemuck::cast_slice_mut::<u8, u16>(dst).fill(15);
                }
                continue;
            }
            let start = i * volume.stride + low + 1;
            let end = start + stride - 2;
            let kinds = &volume.cells[start..end];
            let light = &volume.light[start..end];
            if compact {
                dst[0] = 15;
                dst[stride - 1] = 15 | 64;
                for ((d, &m), &v) in dst[1..stride - 1].iter_mut().zip(kinds).zip(light) {
                    *d = m | ((v & 1) << 6);
                }
            } else {
                let dst = bytemuck::cast_slice_mut::<u8, u16>(dst);
                dst[0] = 15;
                dst[stride - 1] = 0x0f0f;
                for ((d, &m), &v) in dst[1..stride - 1].iter_mut().zip(kinds).zip(light) {
                    *d = u16::from_le_bytes([m, v]);
                }
            }
        }
        self.run(n, stride as u32, compact)
    }
}

pub fn warm_up() {
    POOL.get_or_init(|| {
        Gpu::open().unwrap_or_else(|e| {
            eprintln!("=== GPU lighting unavailable, using CPU: {e}");
            Vec::new()
        })
    });
}

pub(super) fn propagate(
    r: &mut Region,
    p: &mut NamedPalette,
    volume: &mut LightVolume,
) -> Result<bool> {
    if volume.high < volume.low || volume.stride <= 2 {
        return Ok(false);
    }
    let low = volume.low.saturating_sub(1);
    let high = volume
        .limits
        .iter()
        .filter_map(|l| l.block_cap)
        .max()
        .unwrap_or(0)
        .max(volume.high)
        .min(volume.stride - 3);
    let stride = high - low + 3;
    let count = volume.adjacent.len();
    if !(262144..=MAX_CELLS).contains(&(count * stride)) {
        return Ok(false);
    }
    // Try every queue before falling back. Never wait behind another
    // region. The lock also protects the reusable readback through copy-back.
    if POOL.get().is_none() {
        warm_up();
    }
    let Some((queue, mut slot)) = POOL.get().unwrap().iter().enumerate().find_map(|(i, q)| {
        q.try_lock()
            .ok()
            .filter(|slot| slot.is_some())
            .map(|slot| (i, slot))
    }) else {
        return Ok(false);
    };
    let gpu = slot.as_mut().unwrap();
    let compact = !volume.limits.iter().any(|l| l.block_cap.is_some());
    let start_time = Instant::now();
    if let Err(e) = gpu.dispatch(volume, low, stride, compact) {
        eprintln!("=== GPU lighting queue {queue} failed, using CPU: {e}");
        *slot = None;
        return Ok(false);
    }
    let result = &gpu.result;
    let packed: &[u8] = bytemuck::cast_slice(result);
    // Only publish a complete successful readback. Preserve the CPU's
    // palette and removal order, including the final distance-seven pass.
    for limit in &volume.limits {
        let chunk = r.chunks.get_mut(&limit.key).unwrap();
        for i in 0..256 {
            let col = limit.start + i;
            let range = volume.sweep_ranges[col];
            let begin = low.max(range.low as usize);
            let end = ((range.high + 1).max(0) as usize)
                .max(limit.block_cap.map_or(0, |z| z + 1))
                .min(limit.cap + 1)
                .min(high + 1);
            if begin >= end {
                continue;
            }
            let offset = col * volume.stride + 1;
            let src = col * stride + 1 + begin - low;
            let dst = &mut volume.light[offset + begin..offset + end];
            if compact {
                for (v, &src) in dst.iter_mut().zip(&packed[src..src + end - begin]) {
                    *v = src & 15;
                }
            } else {
                for (v, &src) in dst.iter_mut().zip(&result[src..src + end - begin]) {
                    *v = src as u8;
                }
            }
            let leaves = volume.final_ranges[col];
            for j in
                (begin.max(leaves.low as usize)..end.min((leaves.high + 1).max(0) as usize)).rev()
            {
                if volume.cells[offset + j] >> 4 == UNSET_LEAF {
                    let distance = if compact {
                        packed[src + j - begin] >> 4
                    } else {
                        (result[src + j - begin] >> 8) as u8
                    };
                    let id = &mut chunk.columns[i][j];
                    *id = volume.variants.get(p, *id, distance)?;
                    volume.cells[offset + j] = (distance << 4) | (volume.cells[offset + j] & 15);
                }
            }
        }
    }
    static REPORT: std::sync::Once = std::sync::Once::new();
    REPORT.call_once(|| eprintln!("=== GPU lighting active alongside CPU export workers"));
    if std::env::var("MCEM_EXPORT_PROFILE").as_deref() == Ok("1") {
        eprintln!(
            "=== GPU propagated region {:?}: {} cells in {:.3}s (queue {queue}, {} bytes/plane)",
            r.coords,
            count * stride,
            start_time.elapsed().as_secs_f64(),
            result.len() * 2
        );
    }
    Ok(true)
}
