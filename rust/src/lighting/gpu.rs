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
use std::{ptr, sync::Mutex, time::Instant};

type DeviceResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Gpu {
    context: Context,
    queue: CommandQueue,
    seed: Kernel,
    spread: Kernel,
}

impl Gpu {
    fn open() -> DeviceResult<Self> {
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
        let context = Context::from_device(&device)?;
        let queue = CommandQueue::create_default(&context, 0)?;
        let program =
            Program::create_and_build_from_source(&context, include_str!("propagate.cl"), "")?;
        let seed = Kernel::create(&program, "seed")?;
        let spread = Kernel::create(&program, "spread")?;
        eprintln!(
            "=== GPU lighting: {} (skylight, block light and leaves)",
            device.name()?
        );
        Ok(Self {
            context,
            queue,
            seed,
            spread,
        })
    }

    fn run(
        &self,
        cells: &[u16],
        neighbors: &[[u32; 4]],
        stride: u32,
        emitters: u32,
    ) -> DeviceResult<Vec<u16>> {
        let n = cells.len();
        let mut result = vec![0; n];
        // SAFETY: the in-order queue reads and writes exactly n words per
        // plane, and one uint4 per column. All host transfers are blocking.
        // Prefix/suffix sentinels and prevalidated column offsets keep each
        // neighbour access in range. The queue and kernels have one owner.
        unsafe {
            let mut input =
                Buffer::<u16>::create(&self.context, CL_MEM_READ_ONLY, n, ptr::null_mut())?;
            let mut adj = Buffer::<[u32; 4]>::create(
                &self.context,
                CL_MEM_READ_ONLY,
                neighbors.len(),
                ptr::null_mut(),
            )?;
            let mut a =
                Buffer::<u16>::create(&self.context, CL_MEM_READ_WRITE, n, ptr::null_mut())?;
            let mut b =
                Buffer::<u16>::create(&self.context, CL_MEM_READ_WRITE, n, ptr::null_mut())?;
            self.queue
                .enqueue_write_buffer(&mut input, CL_BLOCKING, 0, cells, &[])?;
            self.queue
                .enqueue_write_buffer(&mut adj, CL_BLOCKING, 0, neighbors, &[])?;
            self.seed.set_arg(0, &input.get())?;
            self.seed.set_arg(1, &a.get())?;
            self.queue.enqueue_nd_range_kernel(
                self.seed.get(),
                1,
                ptr::null(),
                &n,
                ptr::null(),
                &[],
            )?;
            self.spread.set_arg(0, &input.get())?;
            self.spread.set_arg(1, &adj.get())?;
            self.spread.set_arg(4, &stride)?;
            self.spread.set_arg(5, &emitters)?;
            // Each edge loses at least one level. Sources begin at 15,
            // so fourteen synchronous sweeps reach the last lit voxel.
            for _ in 0..14 {
                self.spread.set_arg(2, &a.get())?;
                self.spread.set_arg(3, &b.get())?;
                self.queue.enqueue_nd_range_kernel(
                    self.spread.get(),
                    1,
                    ptr::null(),
                    &n,
                    ptr::null(),
                    &[],
                )?;
                std::mem::swap(&mut a, &mut b);
            }
            self.queue
                .enqueue_read_buffer(&a, CL_BLOCKING, 0, &mut result, &[])?;
        }
        Ok(result)
    }
}

// One region at a time, with at most three 96 MiB device planes. Other
// workers continue on the CPU without waiting for the accelerator.
const MAX_CELLS: usize = 48 * 1024 * 1024;
enum Slot {
    Cold,
    Ready(Gpu),
    Disabled,
}
static DEVICE: Mutex<Slot> = Mutex::new(Slot::Cold);

fn initialize(handle: &mut Slot) {
    if matches!(*handle, Slot::Cold) {
        *handle = match Gpu::open() {
            Ok(gpu) => Slot::Ready(gpu),
            Err(e) => {
                eprintln!("=== GPU lighting unavailable, using CPU: {e}");
                Slot::Disabled
            }
        };
    }
}

/// Build the OpenCL program while the scripting host imports terrain.
pub fn warm_up() {
    if let Ok(mut slot) = DEVICE.try_lock() {
        initialize(&mut slot);
    }
}

fn dispatch(
    handle: &mut Slot,
    volume: &LightVolume,
    low: usize,
    stride: usize,
) -> Option<Vec<u16>> {
    initialize(handle);
    let Slot::Ready(gpu) = &*handle else {
        return None;
    };
    let count = volume.adjacent.len();
    let mut cells = vec![15u16; count * stride];
    let mut neighbors = Vec::with_capacity(count);
    for (i, &near) in volume.adjacent.iter().enumerate() {
        neighbors.push(near.map(|col| (col * stride) as u32));
        if i == 0 {
            continue;
        }
        let start = i * volume.stride + low + 1;
        let end = start + stride - 2;
        let to = &mut cells[i * stride + 1..(i + 1) * stride - 1];
        for ((dst, &kind), &light) in to
            .iter_mut()
            .zip(&volume.cells[start..end])
            .zip(&volume.light[start..end])
        {
            *dst = u16::from_le_bytes([kind, light]);
        }
        // Opaque sentinel that supplies daylight to the uppermost level.
        cells[(i + 1) * stride - 1] = 0x0f0f;
    }
    let emitters = volume.limits.iter().any(|l| l.block_cap.is_some());
    match gpu.run(&cells, &neighbors, stride as u32, emitters as u32) {
        Ok(result) => Some(result),
        Err(e) => {
            eprintln!("=== GPU lighting failed, using CPU: {e}");
            *handle = Slot::Disabled;
            None
        }
    }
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
    // Keep ownership through copy-back so only one pair of host buffers
    // can be resident. Another region can always take the normal CPU path.
    let Ok(mut slot) = DEVICE.try_lock() else {
        return Ok(false);
    };
    let start_time = Instant::now();
    let Some(result) = dispatch(&mut slot, volume, low, stride) else {
        return Ok(false);
    };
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
            let values = &result[src..src + end - begin];
            for (dst, &v) in volume.light[offset + begin..offset + end]
                .iter_mut()
                .zip(values)
            {
                *dst = v as u8;
            }
            let leaves = volume.final_ranges[col];
            for j in
                (begin.max(leaves.low as usize)..end.min((leaves.high + 1).max(0) as usize)).rev()
            {
                if volume.cells[offset + j] >> 4 == UNSET_LEAF {
                    let distance = (result[src + j - begin] >> 8) as u8;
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
            "=== GPU propagated region {:?}: {} cells in {:.3}s",
            r.coords,
            result.len(),
            start_time.elapsed().as_secs_f64()
        );
    }
    Ok(true)
}
