// SPDX-License-Identifier: GPL-3.0-or-later
use jni::{
    objects::{JClass, JFloatArray, JIntArray},
    sys::{jboolean, jintArray},
    JNIEnv,
};

pub(crate) fn ints(env: &JNIEnv, a: JIntArray) -> jni::errors::Result<Vec<i32>> {
    let mut v = vec![0; env.get_array_length(&a)? as usize];
    env.get_int_array_region(a, 0, &mut v)?;
    Ok(v)
}

// The project rectangle is dense. Outside it Dimension.getHeightAt returns -Float.MAX_VALUE.
fn slopes_with_border(h: &[f32], w: usize) -> Vec<f32> {
    let stride = w + 2;
    let mut halo = vec![-f32::MAX; stride * (h.len() / w + 2)];
    for (z, row) in h.chunks_exact(w).enumerate() {
        let i = (z + 1) * stride + 1;
        halo[i..i + w].copy_from_slice(row);
    }
    let mut slopes = vec![0.; halo.len()];
    crate::slopes(&halo, stride, &mut slopes);
    slopes
        .chunks_exact(stride)
        .skip(1)
        .take(h.len() / w)
        .flat_map(|row| row[1..w + 1].iter().copied())
        .collect()
}

#[no_mangle]
pub extern "system" fn Java_org_pepsoft_worldpainter_panels_NativeMap_compose(
    mut env: JNIEnv,
    _class: JClass,
    width: i32,
    count: i32,
    samples: JIntArray,
    table: JIntArray,
    constant: i32,
    selector: JIntArray,
    required: i32,
    invert: jboolean,
    heights: JFloatArray,
    below: i32,
    slope: f32,
    allowed: JIntArray,
) -> jintArray {
    let result = (|| -> Result<_, String> {
        let read = |a| ints(&env, a).map_err(|e| e.to_string());
        let samples = read(samples)?;
        let table = read(table)?;
        let sel = read(selector)?;
        let allowed = read(allowed)?;
        let n = count as usize;
        let mut h = vec![0.; env.get_array_length(&heights).map_err(|e| e.to_string())? as usize];
        env.get_float_array_region(heights, 0, &mut h)
            .map_err(|e| e.to_string())?;
        if count <= 0
            || width < 3
            || count % width != 0
            || (!allowed.is_empty() && allowed.len() != n)
            || (!samples.is_empty() && samples.len() != n)
            || (!sel.is_empty() && sel.len() != n)
            || ((below != i32::MIN || slope >= 0.) && h.len() != n)
        {
            return Err("Invalid raster dimensions".into());
        }
        let slopes = (slope >= 0.).then(|| slopes_with_border(&h, width as usize));
        let mut out = vec![-1; n];
        for (i, pixel) in out.iter_mut().enumerate() {
            let v = if samples.is_empty() {
                constant
            } else {
                *table
                    .get(samples[i] as usize)
                    .ok_or("Mask value outside mapping")?
            };
            if v < 0
                || (!allowed.is_empty() && allowed[i] == 0)
                || (!sel.is_empty() && ((sel[i] == required) == (invert != 0)))
                || (below != i32::MIN && (h[i] + 0.5).floor() > below as f32)
                || slopes.as_ref().is_some_and(|s| s[i] < slope)
            {
                continue;
            }
            *pixel = v;
        }
        let result = env.new_int_array(count).map_err(|e| e.to_string())?;
        env.set_int_array_region(&result, 0, &out)
            .map_err(|e| e.to_string())?;
        Ok(result.into_raw())
    })();
    result.unwrap_or_else(|msg| {
        let _ = env.throw_new("java/lang/IllegalArgumentException", msg);
        std::ptr::null_mut()
    })
}

// Surface finish uses the scripting terrain indices, not Java enum ordinals.
// A signed high byte of -1 leaves existing terrain alone. Low byte selects a water bed.
#[no_mangle]
pub extern "system" fn Java_org_pepsoft_worldpainter_panels_NativeMap_route(
    mut env: JNIEnv,
    _class: JClass,
    mode: i32,
    a: JIntArray,
    b: JIntArray,
    c: JIntArray,
    ground: JIntArray,
) -> jintArray {
    let result = (|| -> Result<_, String> {
        let read = |a| ints(&env, a).map_err(|e| e.to_string());
        let (mut a, b, c, g) = (read(a)?, read(b)?, read(c)?, read(ground)?);
        if a.len() != b.len() || (mode == 1 && (c.len() != a.len() || g.len() != a.len())) {
            return Err("Mismatched surface masks".into());
        }
        const SURFACE: [i32; 11] = [-1, 28, 28, 28, 27, 7, 9, 5, 34, 35, 28];
        for (i, v) in a.iter_mut().enumerate() {
            *v = match mode {
                0 => {
                    let terrain = *SURFACE.get(*v as usize).ok_or("Unknown rock face")?;
                    let bed = b[i];
                    if bed != 0 && (!(1..192).contains(&bed) || bed % 64 == 0) {
                        return Err("Invalid water profile".into());
                    }
                    (terrain << 8) | bed
                }
                1 => {
                    if !(0..=6).contains(v) || !(0..=5).contains(&b[i]) || !(0..=15).contains(&c[i])
                    {
                        return Err("Invalid forest floor".into());
                    }
                    // Terrain enum ordinals for GRASS, DIRT, BARE_GRASS and PODZOL are translated by the adapter.
                    if g[i] == 1 {
                        (*v << 16) | (c[i] << 8) | b[i]
                    } else {
                        0
                    }
                }
                _ => return Err("Unknown finishing pass".into()),
            };
        }
        let result = env
            .new_int_array(a.len() as i32)
            .map_err(|e| e.to_string())?;
        env.set_int_array_region(&result, 0, &a)
            .map_err(|e| e.to_string())?;
        Ok(result.into_raw())
    })();
    result.unwrap_or_else(|msg| {
        let _ = env.throw_new("java/lang/IllegalArgumentException", msg);
        std::ptr::null_mut()
    })
}

// MCEM delivers integer samples displaced by the lower build limit. The
// importer also supports ranges whose image and world endpoints differ.
#[no_mangle]
pub extern "system" fn Java_org_pepsoft_worldpainter_panels_NativeMap_elevation(
    mut env: JNIEnv,
    _class: JClass,
    samples: JIntArray,
    low: f64,
    scale: f64,
    world_low: i32,
    min: i32,
    max: i32,
) -> jni::sys::jfloatArray {
    let converted = (|| -> jni::errors::Result<_> {
        let samples = ints(&env, samples)?;
        let values: Vec<_> = samples
            .into_iter()
            .map(|v| {
                let height = (v as f64 - low) * scale + world_low as f64;
                (height as f32).max(min as f32).min(max as f32)
            })
            .collect();
        let arr = env.new_float_array(values.len() as i32)?;
        env.set_float_array_region(&arr, 0, &values)?;
        Ok(arr.into_raw())
    })();
    converted.unwrap_or_else(|e| {
        let _ = env.throw_new("java/lang/IllegalStateException", e.to_string());
        std::ptr::null_mut()
    })
}
