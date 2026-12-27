//! From light to a photo: what is left of the noise goes away, then exposure, film and a last bit of sharpness.

use tiny_skia::Pixmap;

use crate::Raw;

type C = [f32; 3];
const LIGHT: C = [0.2126, 0.7152, 0.0722];

fn bright(c: C) -> f32 {
    c[0] * LIGHT[0] + c[1] * LIGHT[1] + c[2] * LIGHT[2]
}

fn rows<T: Send>(out: &mut [T], w: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let many = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let each = (out.len() / w).div_ceil(many * 4).max(1);
    let jobs = std::sync::Mutex::new(out.chunks_mut(w * each).enumerate());
    std::thread::scope(|s| {
        for _ in 0..many {
            s.spawn(|| {
                loop {
                    let Some((n, part)) = jobs.lock().unwrap_or_else(|e| e.into_inner()).next() else { return };
                    for (k, row) in part.chunks_mut(w).enumerate() {
                        work(n * each + k, row);
                    }
                }
            });
        }
    });
}

/// `ev` makes it brighter (+1 = twice the light). `clean` 0 to 1: how much noise is taken away.
pub fn develop(raw: &Raw, ev: f32, clean: f32) -> Option<Pixmap> {
    let (w, h) = (raw.w, raw.h);
    // Points that were easy got more rays than others.
    let own: Vec<f32> = raw.sum.iter().map(|s| s[3].max(1.0)).collect();
    // How much of a point is fog or spray. What lies behind it shows only by chance, ray by ray, so there it is no guide.
    let lone: Vec<f32> = raw.way.iter().zip(&own).map(|(s, many)| s[3] / many).collect();
    // With few rays a point in thin fog may have met none by luck, so it asks its neighbours.
    let fog: Vec<f32> = (0..w * h)
        .map(|at| {
            let (x, y) = ((at % w) as i32, (at / w) as i32);
            let mut sum = 0.0;
            for dy in -2..=2 {
                for dx in -2..=2 {
                    sum += lone[(y + dy).clamp(0, h as i32 - 1) as usize * w + (x + dx).clamp(0, w as i32 - 1) as usize];
                }
            }
            sum / 25.0
        })
        .collect();
    let skin: Vec<C> = raw.skin.iter().zip(&own).zip(&fog).map(|((s, many), f)| [0, 1, 2].map(|i| { let k = (s[i] / many).max(0.02); k + (1.0 - k) * (f * 5.0).min(1.0) })).collect();
    let far: Vec<f32> = raw.skin.iter().zip(&own).map(|(s, many)| s[3] / many).collect();
    let way: Vec<C> = raw.way.iter().zip(&own).map(|(s, many)| [0, 1, 2].map(|i| s[i] / many)).collect();
    // Only the light is made smooth. The pattern of the surfaces stays as sharp as it is.
    let mut light: Vec<C> = raw.sum.iter().zip(&skin).zip(&own).map(|((s, k), many)| [0, 1, 2].map(|i| s[i] / many / k[i])).collect();
    // Single sparks that no camera would see.
    let old = light.clone();
    rows(&mut light, w, |y, row| {
        for (x, c) in row.iter_mut().enumerate() {
            let mut around: Vec<f32> = Vec::with_capacity(8);
            for (dx, dy) in [(-1i32, -1i32), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let (a, b) = ((x as i32 + dx).clamp(0, w as i32 - 1) as usize, (y as i32 + dy).clamp(0, h as i32 - 1) as usize);
                around.push(bright(old[b * w + a]));
            }
            around.sort_by(f32::total_cmp);
            let (most, me) = (around[6] * 1.5 + 1e-6, bright(*c));
            if me > most {
                *c = c.map(|v| v * most / me);
            }
        }
    });
    if clean > 0.0 {
        for (step, width) in [1i32, 2, 4, 8].into_iter().enumerate() {
            let old = light.clone();
            rows(&mut light, w, |y, row| {
                const K: [f32; 3] = [0.375, 0.25, 0.0625];
                for (x, c) in row.iter_mut().enumerate() {
                    let at = y * w + x;
                    let (n, d, k, me) = (way[at], far[at], skin[at], old[at]);
                    let free = (fog[at] * 12.0).min(1.0);
                    let lum = bright(me);
                    let soft = (1.0 + free) * clean * 24.0 / (1 << step) as f32 / own[at].sqrt();
                    let (mut all, mut sum) = ([0.0; 3], 0.0);
                    for dy in -2i32..=2 {
                        for dx in -2i32..=2 {
                            let (a, b) = (x as i32 + dx * width, y as i32 + dy * width);
                            if a < 0 || b < 0 || a >= w as i32 || b >= h as i32 {
                                continue;
                            }
                            let i = b as usize * w + a as usize;
                            let (m, o) = (way[i], old[i]);
                            let turn = (n[0] * m[0] + n[1] * m[1] + n[2] * m[2]).clamp(0.0, 1.0).powi(48).max(free * 0.8);
                            let deep = (-(d - far[i]).abs() / (d * 0.01 * width as f32 + 1e-4)).exp().max(free * 0.8);
                            let same = (-((k[0] - skin[i][0]).abs() + (k[1] - skin[i][1]).abs() + (k[2] - skin[i][2]).abs()) * 6.0).exp();
                            let lights = (-(lum - bright(o)).abs() / (soft * (lum + bright(o)) * 0.5 + 1e-7)).exp();
                            let g = K[dx.unsigned_abs() as usize] * K[dy.unsigned_abs() as usize] * turn * deep * same * lights;
                            sum += g;
                            for j in 0..3 {
                                all[j] += o[j] * g;
                            }
                        }
                    }
                    if sum > 1e-6 {
                        *c = all.map(|v| v / sum);
                    }
                }
            });
        }
    }
    let mut px: Vec<C> = light.iter().zip(&skin).map(|(l, k)| [l[0] * k[0], l[1] * k[1], l[2] * k[2]]).collect();
    // Points on an edge belong to both sides, so nothing above could clean them. They may not be brighter or darker than what lies around them.
    if clean > 0.0 {
        let old = px.clone();
        rows(&mut px, w, |y, row| {
            for (x, c) in row.iter_mut().enumerate() {
                let at = y * w + x;
                let (n, d, k) = (way[at], far[at], skin[at]);
                let (mut alike, mut around) = (0, [[0.0f32; 8]; 3]);
                for (i, (dx, dy)) in [(-1i32, -1i32), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)].into_iter().enumerate() {
                    let o = (y as i32 + dy).clamp(0, h as i32 - 1) as usize * w + (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    let m = way[o];
                    let turned = n[0] * m[0] + n[1] * m[1] + n[2] * m[2] > 0.94;
                    alike += usize::from(turned && (d - far[o]).abs() < d * 0.02 && (0..3).all(|j| (k[j] - skin[o][j]).abs() < 0.1));
                    (0..3).for_each(|j| around[j][i] = old[o][j]);
                }
                if alike < 5 {
                    for j in 0..3 {
                        around[j].sort_by(f32::total_cmp);
                        c[j] = c[j].clamp(around[j][2], around[j][5]);
                    }
                }
            }
        });
    }
    // A camera measures the middle more than the corners.
    // It looks at fields, not at points: points without light yet would fool it.
    let field = (w / 80).max(1);
    let (mut sum, mut all, mut fields) = (0.0f32, 0.0f32, Vec::new());
    for y in (0..h).step_by(field) {
        for x in (0..w).step_by(field) {
            let (mut mean, mut many) = (0.0, 0.0);
            for b in y..(y + field).min(h) {
                for a in x..(x + field).min(w) {
                    mean += bright(px[b * w + a]).min(30.0);
                    many += 1.0;
                }
            }
            let (mean, u, v) = (mean / many, x as f32 / w as f32 - 0.5, y as f32 / h as f32 - 0.55);
            let g = (-(u * u + v * v) * 4.0).exp();
            sum += g * (mean + 1e-6).ln();
            all += g;
            fields.push(mean);
        }
    }
    // What is bright must still have its colour: nothing but lamps and the sun burns out.
    fields.sort_by(f32::total_cmp);
    let high = fields[fields.len() * 95 / 100].max(1e-6);
    let key = (0.17 / (sum / all).exp()).min(1.8 / high) * ev.exp2();
    // The lens lets a little light spill around what is very bright, and gives the corners less.
    let glare = blur(&px.iter().map(|c| c.map(|v| (v * key - 1.0).clamp(0.0, 40.0))).collect::<Vec<_>>(), w, h, (w / 90).max(2));
    rows(&mut px, w, |y, row| {
        for (x, c) in row.iter_mut().enumerate() {
            let (u, v) = (x as f32 / w as f32 - 0.5, (y as f32 - h as f32 * 0.5) / w as f32);
            let corner = 1.0 / (1.0 + (u * u + v * v) * 0.55).powi(2);
            let g = glare[y * w + x];
            let lit = [0, 1, 2].map(|i| (c[i] * key + g[i] * 0.03) * corner);
            *c = film(lit);
        }
    });
    let soft = blur(&px, w, h, 1);
    let mut out = Pixmap::new(w as u32, h as u32)?;
    for (i, o) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let mut s = (i as u32).wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
        s = (s ^ s >> 15).wrapping_mul(0x2c1b_3c6d);
        s = (s ^ s >> 12).wrapping_mul(0x297a_2d39);
        let grain = ((s >> 8 & 0xffff) as f32 / 65535.0 + (s >> 16) as f32 / 65535.0 - 1.0) * 0.012;
        for j in 0..3 {
            let v = px[i][j] + (px[i][j] - soft[i][j]) * 0.4 + grain * (1.0 - px[i][j] * 0.6);
            o[j] = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
        o[3] = 255;
    }
    Some(out)
}

/// Light on film: shadows keep a little, highlights roll off softly and lose their colour, as in a camera.
fn film(c: C) -> C {
    // Very bright colours bleed into the others.
    let m = [[0.86, 0.09, 0.05], [0.05, 0.89, 0.06], [0.04, 0.10, 0.86]];
    let c = m.map(|r: C| r[0] * c[0] + r[1] * c[1] + r[2] * c[2]);
    let curve = |x: f32| {
        let x = x * 0.82;
        ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
    };
    let c = c.map(curve);
    let g = bright(c);
    let c = c.map(|v| (g + (v - g) * 1.08).clamp(0.0, 1.0));
    c.map(|v| if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 })
}

fn blur(px: &[C], w: usize, h: usize, r: usize) -> Vec<C> {
    let mut now = px.to_vec();
    for _ in 0..if r > 1 { 2 } else { 1 } {
        for flat in [true, false] {
            let old = now.clone();
            rows(&mut now, w, |y, row| {
                for (x, c) in row.iter_mut().enumerate() {
                    let mut all = [0.0; 3];
                    for k in -(r as i32)..=r as i32 {
                        let (a, b) = if flat { ((x as i32 + k).clamp(0, w as i32 - 1), y as i32) } else { (x as i32, (y as i32 + k).clamp(0, h as i32 - 1)) };
                        let o = old[b as usize * w + a as usize];
                        for j in 0..3 {
                            all[j] += o[j];
                        }
                    }
                    *c = all.map(|v| v / (2 * r + 1) as f32);
                }
            });
        }
    }
    now
}
