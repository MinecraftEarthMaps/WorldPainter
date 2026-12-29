// SPDX-License-Identifier: GPL-3.0-or-later
//! Chunk-local Bo2LayerExporter placement and Bo2ObjectTube weighted sampling.
use crate::compositor::ints;
use jni::{
    objects::{JIntArray, JObject, JValue},
    JNIEnv,
};
use std::f64::consts::TAU;

struct Random(u64);
impl Random {
    const MULT: u64 = 0x5deece66d;
    fn new(seed: i64) -> Self {
        Self(seed as u64 ^ Self::MULT)
    }
    fn next(&mut self, bits: u32) -> u32 {
        self.0 = self.0.wrapping_mul(Self::MULT).wrapping_add(11) & ((1 << 48) - 1);
        (self.0 >> (48 - bits)) as u32
    }
    fn bounded(&mut self, n: i32) -> i32 {
        if n.count_ones() == 1 {
            return ((n as i64 * self.next(31) as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next(31) as i32;
            let v = bits % n;
            if (bits - v).checked_add(n - 1).is_some() {
                return v;
            }
        }
    }
    fn fraction(&mut self) -> f64 {
        (((self.next(26) as u64) << 27) + self.next(27) as u64) as f64 / (1u64 << 53) as f64
    }
}

const RELATIVE: i32 = 1;
const LAND: i32 = 2;
const FOUNDATION: i32 = 4;
const IN_WATER: i32 = 8;
const ON_WATER: i32 = 16;
const IN_LAVA: i32 = 32;
const ON_LAVA: i32 = 64;
const RANDOM: i32 = 128;
const ROTATE: i32 = 256;
const MIRROR: i32 = 512;

fn orientation(r: &mut Random, flags: i32) -> i32 {
    let mut bits = 0;
    if flags & (RANDOM | MIRROR) != 0 && r.next(1) != 0 {
        bits |= 4;
        if flags & RANDOM == 0 && r.next(1) != 0 {
            bits |= 8;
        }
    }
    if flags & (RANDOM | ROTATE) != 0 {
        bits |= r.bounded(4)
    }
    bits
}

#[no_mangle]
pub extern "system" fn Java_org_pepsoft_worldpainter_layers_bo2_NativeObjects_generate(
    mut env: JNIEnv,
    host: JObject,
    seed: i64,
    cx: i32,
    cy: i32,
    min: i32,
    max: i32,
    density: i32,
    gx: i32,
    gy: i32,
    jitter: i32,
    coverage: JIntArray,
    models: JIntArray,
) {
    let process = || -> jni::errors::Result<()> {
        let coverage = ints(&env, coverage)?;
        let attributes = ints(&env, models)?;
        let mut sum = 0i64;
        let mut limits = Vec::new();
        for a in attributes.as_chunks::<4>().0 {
            sum += a[0] as i64;
            if a[0] <= 0 || a[2] < 0 || a[2] == i32::MAX || sum > i32::MAX as i64 {
                return env.throw_new(
                    "java/lang/IllegalArgumentException",
                    "Invalid object weights or variation",
                );
            }
            limits.push(sum as i32);
        }
        if limits.is_empty()
            || coverage.len() != 256
            || gx <= 0
            || gy <= 0
            || !(1..=i32::MAX / 64).contains(&density)
        {
            return env.throw_new(
                "java/lang/IllegalArgumentException",
                "Invalid layer geometry",
            );
        }
        let seed = seed.wrapping_add((cx >> 4) as i64 * 65537 + (cy >> 4) as i64 * 4099);
        let (mut r, mut provider) = (Random::new(seed), Random::new(seed));
        for (i, strength) in coverage.into_iter().enumerate() {
            let (mut x, mut y) = (cx + i as i32 / 16, cy + i as i32 % 16);
            if x % gx != 0
                || y % gy != 0
                || strength <= 0
                || r.bounded(density * 64) > strength * strength
            {
                continue;
            }
            if jitter > 0 {
                let angle = r.fraction() * TAU;
                let distance = r.fraction() * jitter as f64;
                x = (x as f64 + angle.sin() * distance + 0.5).floor() as i32;
                y = (y as f64 + angle.cos() * distance + 0.5).floor() as i32;
            }
            let terrain = env
                .call_method(&host, "terrain", "(II)I", &[JValue::Int(x), JValue::Int(y)])?
                .i()?;
            if terrain == i32::MIN {
                continue;
            }
            // TreeMap.tailMap(draw) includes the boundary key in WorldPainter.
            let draw = provider.bounded(sum as i32);
            let index = limits.partition_point(|&k| k < draw);
            let a = &attributes[index * 4..];
            let flags = a[3];
            let relative = flags & RELATIVE != 0;
            let mut z = if relative { terrain + 1 } else { 0 };
            z += a[1];
            if a[2] > 0 {
                z += r.bounded(a[2] + 1) - (a[2] + 1) / 2
            }
            if z < min || z >= max {
                continue;
            }
            let site = env
                .call_method(
                    &host,
                    "site",
                    "(III)J",
                    &[JValue::Int(x), JValue::Int(y), JValue::Int(z)],
                )?
                .j()?;
            let water = (site >> 2) as i32;
            let floating = if water >= z && (relative || z > terrain) {
                let (under, on) = if site & 2 != 0 {
                    (IN_LAVA, ON_LAVA)
                } else {
                    (IN_WATER, ON_WATER)
                };
                match (flags & under != 0, flags & on != 0) {
                    (false, false) => continue,
                    (true, true) => r.next(1) == 0,
                    (_, on) => on,
                }
            } else {
                if (site & 1 == 0 && flags & LAND == 0)
                    || (site & 1 != 0 && flags & FOUNDATION != 0)
                {
                    continue;
                }
                false
            };
            let transform = orientation(&mut r, flags);
            if floating {
                z = water + 1
            }
            env.call_method(
                &host,
                "stamp",
                "(IIIIIZ)V",
                &[
                    JValue::Int(index as i32),
                    JValue::Int(x),
                    JValue::Int(y),
                    JValue::Int(z),
                    JValue::Int(transform),
                    JValue::Bool(floating as u8),
                ],
            )?;
        }
        Ok(())
    };
    if let Err(e) = process() {
        if !env.exception_check().unwrap_or(true) {
            let _ = env.throw_new("java/lang/IllegalStateException", e.to_string());
        }
    }
}

// Only substantial model blocks participate in the collision test. WorldPainter
// distinguishes empty air on land from the exact air/water/lava set when afloat.
#[no_mangle]
pub extern "system" fn Java_org_pepsoft_worldpainter_layers_exporters_WPObjectExporter_fits(
    mut env: JNIEnv,
    _class: jni::objects::JClass,
    cells: JIntArray,
    count: i32,
    mode: i32,
    floating: u8,
    floor: u8,
) -> u8 {
    let mut flags = vec![0; count as usize];
    if let Err(e) = env.get_int_array_region(cells, 0, &mut flags) {
        let _ = env.throw_new("java/lang/IllegalArgumentException", e.to_string());
        return 0;
    }
    flags.into_iter().all(|v| {
        if v & 1 != 0 {
            return false;
        }
        if v & 2 != 0 {
            return floating == 0 || floor == 0;
        }
        if mode == 3 {
            return true;
        }
        let clear = if mode == 2 {
            v & 4 != 0
        } else if floating != 0 {
            v & 16 != 0
        } else {
            v & (8 | 16) != 0
        };
        clear && v & 32 == 0
    }) as u8
}

#[no_mangle]
pub extern "system" fn Java_org_pepsoft_worldpainter_layers_exporters_WPObjectExporter_decisions(
    mut env: JNIEnv,
    _class: jni::objects::JClass,
    cells: JIntArray,
    mode: i32,
    extend: u8,
    obliterate: u8,
) -> jni::sys::jintArray {
    let plan = (|| -> jni::errors::Result<_> {
        let mut flags = ints(&env, cells)?;
        for v in &mut flags {
            if *v == 0 {
                continue;
            }
            let buried = *v & 2 != 0;
            let solid = *v & 4 == 0;
            let replaceable = *v & 8 != 0;
            let bottom = *v & 16 != 0;
            let write = obliterate != 0
                || match (buried, mode) {
                    (true, 1) => true,
                    (true, 2) => solid,
                    _ => replaceable,
                };
            let leg = extend != 0 && bottom && solid && !buried;
            *v = i32::from(write) | (i32::from(leg) << 1);
        }
        let out = env.new_int_array(flags.len() as i32)?;
        env.set_int_array_region(&out, 0, &flags)?;
        Ok(out.into_raw())
    })();
    plan.unwrap_or_else(|e| {
        let _ = env.throw_new("java/lang/IllegalStateException", e.to_string());
        std::ptr::null_mut()
    })
}
