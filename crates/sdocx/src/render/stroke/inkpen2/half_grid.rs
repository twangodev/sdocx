use crate::BoundingBox;
use crate::render::{
    InkPen2HalfGridViewport, RenderOptions, rectangle,
    vector::{Paint, Scene, Styled},
};
use std::{cell::Cell, collections::BTreeMap};

type GridPixels = BTreeMap<(i32, i32), u8>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::render::stroke) struct Budget {
    generated_stamps: usize,
    tested_fragments: usize,
    retained_cells: usize,
}

impl Budget {
    pub(in crate::render::stroke) fn new(options: &RenderOptions) -> Self {
        let limits = [32_768, 1_000_000, 100_000];
        #[cfg(test)]
        let limits = options.inkpen2_half_grid_test_budget.unwrap_or(limits);
        #[cfg(not(test))]
        let _ = options;
        let [generated_stamps, tested_fragments, retained_cells] = limits;
        Self {
            generated_stamps,
            tested_fragments,
            retained_cells,
        }
    }
}

// Shared across the page. A failed stroke consumes no budget and emits no paint.
pub(super) fn render(
    scene: &mut Scene,
    ink: &crate::PreparedInkPen2V9,
    view: InkPen2HalfGridViewport,
    budget: &Cell<Budget>,
) -> bool {
    let Some((pixels, used)) = sample(ink, view, budget.get()) else {
        return false;
    };
    let old = budget.get();
    let remaining = Budget {
        generated_stamps: old.generated_stamps - used.generated_stamps,
        tested_fragments: old.tested_fragments - used.tested_fragments,
        retained_cells: old.retained_cells - used.retained_cells,
    };
    let color = format!("#{:02x}{:02x}{:02x}", ink.color.r, ink.color.g, ink.color.b);
    for ((x, y), alpha) in pixels {
        let bounds = BoundingBox {
            x_min: f64::from(x) * 2.,
            y_min: f64::from(y) * 2.,
            x_max: f64::from(x + 1) * 2.,
            y_max: f64::from(y + 1) * 2.,
        };
        scene.push(
            rectangle(bounds, 0., 5)
                .fill(Paint::from_hex(&color))
                .fill_opacity(f64::from(alpha) / 255.),
        );
    }
    budget.set(remaining);
    true
}

fn sample(
    ink: &crate::PreparedInkPen2V9,
    view: InkPen2HalfGridViewport,
    limits: Budget,
) -> Option<(GridPixels, Budget)> {
    if !(1..=8192).contains(&view.width)
        || !(1..=8192).contains(&view.height)
        || ink.records.len() > limits.generated_stamps
        || ink.per_stamp_rgb
        || ink.enhanced_antialias
    {
        return None;
    }
    let mut pixels = BTreeMap::new();
    let mut work = 0usize;
    for record in &ink.records {
        let (cx, cy, r) = (
            f64::from(record[0]) * 0.5,
            f64::from(record[1]) * 0.5,
            f64::from(record[2]) * 0.5,
        );
        if ![
            cx,
            cy,
            r,
            cx - r - 0.5,
            cx + r - 0.5,
            cy - r - 0.5,
            cy + r - 0.5,
            2. * r,
        ]
        .iter()
        .all(|v| v.is_finite())
            || r <= 0.
        {
            return None;
        }
        let bound = |v: f64, max: u32| v.ceil().clamp(0., f64::from(max)) as i32;
        let (x0, x1, y0, y1) = (
            bound(cx - r - 0.5, view.width),
            bound(cx + r - 0.5, view.width),
            bound(cy - r - 0.5, view.height),
            bound(cy + r - 0.5, view.height),
        );
        work = work.checked_add(((x1 - x0) as usize).checked_mul((y1 - y0) as usize)?)?;
        if work > limits.tested_fragments {
            return None;
        }
        let distance =
            |x: i32, y: i32| ((f64::from(x) + 0.5 - cx).hypot(f64::from(y) + 0.5 - cy)) / (2. * r);
        for y in y0..y1 {
            for x in x0..x1 {
                let (qx, qy) = (x & !1, y & !1);
                let d = distance(x, y);
                let w = (distance(qx + 1, y) - distance(qx, y)).abs()
                    + (distance(x, qy + 1) - distance(x, qy)).abs();
                if !d.is_finite() || !w.is_finite() {
                    return None;
                }
                let a = if w == 0. {
                    if d >= 0.5 {
                        return None;
                    }
                    1.
                } else {
                    ((0.5 - d) / w).clamp(0., 1.)
                };
                let previous = f64::from(*pixels.get(&(x, y)).unwrap_or(&0));
                let value = (255. * a + previous * (1. - a)).round_ties_even() as u8;
                if value != 0 {
                    if !pixels.contains_key(&(x, y)) && pixels.len() >= limits.retained_cells {
                        return None;
                    }
                    pixels.insert((x, y), value);
                }
            }
        }
    }
    let used = Budget {
        generated_stamps: ink.records.len(),
        tested_fragments: work,
        retained_cells: pixels.len(),
    };
    Some((pixels, used))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::vector::Svg;

    #[test]
    fn failed_layer_keeps_scene_and_budget_for_later_layer() {
        let ink = crate::PreparedInkPen2V9 {
            records: vec![[8., 8., 4., 4., 0., 1., 0., 0., 0.]],
            sample_ends: vec![],
            color: crate::Color { r: 1, g: 2, b: 3 },
            opacity: 1.,
            per_stamp_rgb: false,
            enhanced_antialias: false,
            bounds: BoundingBox {
                x_min: 0.,
                y_min: 0.,
                x_max: 16.,
                y_max: 16.,
            },
        };
        let view = InkPen2HalfGridViewport {
            width: 16,
            height: 16,
        };
        let budget = Cell::new(Budget {
            generated_stamps: 2,
            tested_fragments: 1000,
            retained_cells: 1000,
        });
        let mut scene = Scene::new(Svg::new());
        assert!(render(&mut scene, &ink, view, &budget));
        let after_first = budget.get();
        let mut larger = ink.clone();
        larger.records.push(larger.records[0]);
        assert!(!render(&mut scene, &larger, view, &budget));
        assert_eq!(budget.get(), after_first);
        assert!(render(&mut scene, &ink, view, &budget));
        let rendered = scene.finish();
        let mut expected = Scene::new(Svg::new());
        let fresh = Cell::new(Budget {
            generated_stamps: 2,
            tested_fragments: 1000,
            retained_cells: 1000,
        });
        assert!(render(&mut expected, &ink, view, &fresh));
        assert!(render(&mut expected, &ink, view, &fresh));
        assert_eq!(rendered, expected.finish());
        assert_eq!(budget.get(), fresh.get());
    }

    #[test]
    fn retained_host_frames_and_atomic_budget() {
        let radius = f32::from_bits(0x4005_5556);
        for (center, expected) in [
            (
                [32., 32.],
                &[(15, 15, 49), (16, 15, 49), (15, 16, 49), (16, 16, 49)][..],
            ),
            (
                [35., 37.],
                &[
                    (17, 17, 8),
                    (16, 18, 8),
                    (17, 18, 133),
                    (18, 18, 8),
                    (17, 19, 8),
                ][..],
            ),
        ] {
            let records = vec![[center[0], center[1], radius, radius, 0., 1., 0., 0., 0.]];
            let ink = crate::PreparedInkPen2V9 {
                records,
                sample_ends: vec![],
                color: crate::Color { r: 0, g: 0, b: 0 },
                opacity: 1.,
                per_stamp_rgb: false,
                enhanced_antialias: false,
                bounds: BoundingBox {
                    x_min: 0.,
                    y_min: 0.,
                    x_max: 128.,
                    y_max: 96.,
                },
            };
            let view = InkPen2HalfGridViewport {
                width: 64,
                height: 48,
            };
            let (pixels, used) = sample(
                &ink,
                view,
                Budget {
                    generated_stamps: 32768,
                    tested_fragments: 1000000,
                    retained_cells: 100000,
                },
            )
            .unwrap();
            let used = [
                used.generated_stamps,
                used.tested_fragments,
                used.retained_cells,
            ];
            for i in 0..3 {
                if used[i] > 0 {
                    let mut short = used;
                    short[i] -= 1;
                    let [generated_stamps, tested_fragments, retained_cells] = short;
                    let short = Budget {
                        generated_stamps,
                        tested_fragments,
                        retained_cells,
                    };
                    assert!(
                        sample(&ink, view, short).is_none(),
                        "stamp at {center:?}, budget {i}"
                    );
                }
            }
            let mut native_alpha = vec![0_u8; 64 * 48];
            for &(x, y, alpha) in expected {
                native_alpha[y * 64 + x] = alpha;
            }
            let mut rendered_alpha = vec![0_u8; 64 * 48];
            for ((x, y), alpha) in pixels {
                rendered_alpha[y as usize * 64 + x as usize] = alpha;
            }
            let difference: u64 = rendered_alpha
                .iter()
                .zip(native_alpha)
                .map(|(a, b)| u64::from(a.abs_diff(b)))
                .sum();
            assert!(
                difference <= 100,
                "stamp at {center:?}, alpha L1 {difference}"
            );
        }
    }
}
