//! Saved Marker2 geometry, traced from Samsung Notes 4.4.45.37.
//!
//! V1 and V2 share this saved redraw. Marker2's integer RT texture width is
//! produced by `PenDrawableRT::SetPenData` with FCVTZU. The pinned native
//! caller shows omitted and explicit-zero ObjectStroke sizes become 0.4 at
//! `Pen::GetSize`, then integer width 0; the RT quad collapses. Keep the native
//! XY stream with zero-radius stamps so it does not become a visible generic
//! width fallback. V2's `<3` alpha adjustment does not expand that quad.
//! Arithmetic stays float32 where the native implementation uses float32.
use super::path::{P, Quad};
use crate::{Point, Stroke};

const SPACING: f32 = 1.;
const REJECT_BELOW: f32 = 2.;
const ALTERNATE_BELOW: f32 = 20.;
const PEN: &str = "com.samsung.android.sdk.pen.pen.preload.Marker2";

pub(super) struct MarkerInk {
    pub(super) points: Vec<Point>,
    pub(super) radii: Vec<f64>,
    pub(super) sample_ends: Vec<usize>,
    pub(super) opacity: f64,
}

struct Pass {
    previous: P,
    midpoint: P,
    residual: f32,
    alternate: bool,
    skip_short: bool,
    radius: f64,
    points: Vec<Point>,
    radii: Vec<f64>,
}

impl Pass {
    fn stamp(&mut self, p: P) {
        self.points.push(Point {
            x: p.x as f64,
            y: p.y as f64,
        });
        self.radii.push(self.radius);
    }

    fn line(&mut self, p: P) {
        let distance = p.sub(self.previous).len();
        if distance < REJECT_BELOW {
            return;
        }
        if self.skip_short && distance < ALTERNATE_BELOW {
            // The first accepted short move is dropped. The next one is kept.
            self.alternate = !self.alternate;
            if self.alternate {
                return;
            }
        }
        let mid = self.previous.mid(p);
        let q = Quad::new(self.midpoint, self.previous, mid);
        let mut d = self.residual;
        if q.length > 0. {
            while d <= q.length {
                self.stamp(q.at(d));
                d += SPACING;
            }
        }
        self.residual = d - q.length;
        self.previous = p;
        self.midpoint = mid;
    }
}

pub(super) fn prepare(s: &Stroke) -> Option<MarkerInk> {
    let r = s.rendering.as_ref()?;
    if r.pen_name.as_deref() != Some(PEN)
        || !accepted_settings(r.advanced_settings.as_deref())
        || r.properties.eraser
        || r.properties.straighten
        || r.properties.rainbow_effect
        || s.points.is_empty()
        || s.points
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite() || p.x.abs() > 1e7 || p.y.abs() > 1e7)
    {
        return None;
    }
    let distance: f64 = s
        .points
        .windows(2)
        .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y))
        .sum();
    if distance > 400_000. || s.points.len() > 100_000 {
        return None;
    }
    // `Stroke.pen_width` is a presentation fallback (0.8 when serialized
    // size is absent). Marker2 reads ObjectStroke::GetPenSize instead, whose
    // absent default is 0.0; Drawing's SetSize clamps to 0.4 and RTV1/RTV2
    // SetPenData truncates that to integer width 0. Keep the generated XY
    // callbacks, but their zero-radius stamps must not fall through to that
    // visible generic fallback.
    let requested_size = r.style.pen_size.unwrap_or(0.0);
    if !requested_size.is_finite() {
        return None;
    }
    let native_width = requested_size.clamp(0.4, 800.).trunc();
    let radius = f64::from(native_width) / 2.0;
    let first = P::from(s.points[0]);
    let mut pass = Pass {
        previous: first,
        midpoint: first,
        residual: SPACING,
        alternate: false,
        // Tool type 1 enables the short-move skip. Tool type 2 also requires
        // MotionEvent source 0x1002, which the saved tool/input word does not
        // contain, so a stored stylus stroke does not alternate.
        skip_short: r.tool_type_raw == 1,
        radius,
        points: Vec::new(),
        radii: Vec::new(),
    };
    pass.stamp(first);
    let mut sample_ends = vec![0; s.points.len()];
    sample_ends[0] = pass.points.len();
    for (index, point) in s.points.iter().enumerate().skip(1) {
        pass.line((*point).into());
        sample_ends[index] = pass.points.len();
    }
    Some(MarkerInk {
        points: pass.points,
        radii: pass.radii,
        sample_ends,
        opacity: opacity(r.style.color_argb),
    })
}

fn accepted_settings(settings: Option<&str>) -> bool {
    let Some(settings) = settings else {
        return true;
    };
    settings.is_empty()
        || settings
            .split(';')
            .next()
            .unwrap_or("")
            .parse::<i32>()
            .is_ok_and(|value| value >= 0)
}

fn opacity(argb: Option<u32>) -> f64 {
    argb.map_or(1., |argb| f64::from(argb >> 24) / 255.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoundingBox, StrokeProperties, StrokeRendering, StrokeStyle};

    fn stroke(points: &[(f64, f64)], settings: Option<&str>, tool: u16) -> Stroke {
        Stroke {
            rendering: Some(StrokeRendering {
                metadata: None,
                pen_name: Some(PEN.into()),
                advanced_settings: settings.map(str::to_string),
                tool_type_raw: tool,
                properties: StrokeProperties {
                    compressed: false,
                    replay_only: false,
                    stylus_channels: false,
                    eraser: false,
                    fixed_width: false,
                    millisecond_timestamps: false,
                    top_layer_pen: true,
                    alpha_lock: false,
                    binary_added: true,
                    generated: false,
                    fixed_opacity: false,
                    rainbow_effect: false,
                    straighten: false,
                    reveal_mode: false,
                },
                style: StrokeStyle {
                    color_argb: Some(0x80ff_ee00),
                    pen_size: Some(4.9),
                    ..StrokeStyle::default()
                },
            }),
            bbox: BoundingBox::default(),
            points: points
                .iter()
                .copied()
                .map(|(x, y)| Point { x, y })
                .collect(),
            pressures: vec![0.2; points.len()],
            timestamps: vec![],
            tilts: vec![],
            orientations: vec![],
            color: Some(crate::Color {
                r: 255,
                g: 238,
                b: 0,
            }),
            pen_width: 4.9,
        }
    }

    #[test]
    fn empty_setting_uses_the_same_saved_geometry_as_v2() {
        let points = [(10., 20.), (18., 25.), (26., 20.), (34., 25.)];
        let empty = prepare(&stroke(&points, Some(""), 2)).unwrap();
        let explicit = prepare(&stroke(&points, Some("2;"), 2)).unwrap();
        assert_eq!(empty.points, explicit.points);
        assert_eq!(empty.radii, explicit.radii);
        assert_eq!(empty.sample_ends, explicit.sample_ends);
        assert_eq!(empty.opacity, explicit.opacity);
    }

    #[test]
    fn two_point_redraw_matches_the_traced_chord() {
        let ink = prepare(&stroke(&[(0., 0.), (4., 0.)], Some("2;"), 2)).unwrap();
        assert_eq!(ink.sample_ends, vec![1, 3]);
        assert!(ink.points.iter().all(|p| p.y.abs() < 1e-6));
        let xs: Vec<f64> = ink.points.iter().map(|p| p.x).collect();
        assert!((xs[0] - 0.).abs() < 1e-6, "{xs:?}");
        assert!((xs[1] - 0.499_999_642_4).abs() < 1e-7, "{xs:?}");
        assert!((xs[2] - 1.999_998_569_5).abs() < 1e-7, "{xs:?}");
        assert!(xs.iter().all(|x| (*x - 4.).abs() > 0.1));
        assert!(ink.radii.iter().all(|r| (*r - 2.).abs() < 1e-9));
        assert!((ink.opacity - 128. / 255.).abs() < 1e-12);
    }

    #[test]
    fn short_move_skip_drops_the_first_move() {
        let ink = prepare(&stroke(&[(0., 0.), (4., 0.)], None, 1)).unwrap();
        assert_eq!(ink.sample_ends, vec![1, 1]);
        assert_eq!(ink.points.len(), 1);
        assert!(ink.points[0].x.abs() < 1e-6);
    }

    #[test]
    fn pressure_and_v2_settings_do_not_change_the_stamps() {
        let mut light = stroke(&[(0., 0.), (4., 0.)], Some("2;"), 2);
        light.pressures = vec![0.05, 0.95];
        let heavy = stroke(&[(0., 0.), (4., 0.)], Some("18;"), 2);
        let light = prepare(&light).unwrap();
        let heavy = prepare(&heavy).unwrap();
        assert_eq!(light.points, heavy.points);
        assert_eq!(light.radii, heavy.radii);
    }

    #[test]
    fn native_style_size_controls_width_and_rejects_non_finite_size() {
        let mut source_sized = stroke(&[(0., 0.), (4., 0.)], Some("2;"), 2);
        source_sized.rendering.as_mut().unwrap().style.pen_size = Some(10.);
        source_sized.pen_width = 99.;
        let ink = prepare(&source_sized).unwrap();
        assert!(!ink.radii.is_empty());
        assert!(ink.radii.iter().all(|radius| *radius == 5.));

        let mut non_finite = source_sized;
        non_finite.rendering.as_mut().unwrap().style.pen_size = Some(f32::NAN);
        assert!(prepare(&non_finite).is_none());
    }

    #[test]
    fn other_pens_and_unresolved_settings_stay_approximate() {
        let mut other = stroke(&[(0., 0.), (4., 0.)], Some("2;"), 2);
        other.rendering.as_mut().unwrap().pen_name =
            Some("com.samsung.android.sdk.pen.pen.preload.Marker".into());
        assert!(prepare(&other).is_none());
        assert!(prepare(&stroke(&[(0., 0.), (4., 0.)], Some("-1;"), 2)).is_none());
        let mut eraser = stroke(&[(0., 0.), (4., 0.)], Some("2;"), 2);
        eraser.rendering.as_mut().unwrap().properties.eraser = true;
        assert!(prepare(&eraser).is_none());
        assert!(prepare(&stroke(&[(0., 0.), (400_001., 0.)], Some("2;"), 2)).is_none());
    }

    #[test]
    fn saved_caller_sizes_and_tools_reproduce_native_stamp_streams() {
        use sha2::{Digest, Sha256};

        let points = [(10., 20.), (18., 25.), (26., 20.), (34., 25.)];
        let full_stream = "8fe71701fe508874e021344985264abe7d54db634e4972319aa3e4060de6ed74";
        let alternating_stream = "11fae97131f35efcc6566a000178b71bb850455b7333527956d59b8501e24d7e";
        for (tool, curve, settings, size, radius, ends, digest) in [
            (
                0,
                true,
                Some("2;"),
                Some(10.),
                5.,
                [1, 5, 14, 22],
                full_stream,
            ),
            (
                2,
                true,
                Some("2;"),
                Some(10.),
                5.,
                [1, 5, 14, 22],
                full_stream,
            ),
            (
                1,
                false,
                Some("2;"),
                Some(0.),
                0.,
                [1, 1, 9, 9],
                alternating_stream,
            ),
            (
                1,
                true,
                Some("2;"),
                Some(0.),
                0.,
                [1, 1, 9, 9],
                alternating_stream,
            ),
            (0, true, None, None, 0., [1, 5, 14, 22], full_stream),
        ] {
            let mut source = stroke(&points, settings, tool);
            let rendering = source.rendering.as_mut().unwrap();
            rendering.style.pen_size = size;
            rendering.properties.compressed = curve;
            let ink = prepare(&source).unwrap();
            let mut xy = Sha256::new();
            for p in &ink.points {
                xy.update((p.x as f32).to_le_bytes());
                xy.update((p.y as f32).to_le_bytes());
            }
            assert_eq!(format!("{:x}", xy.finalize()), digest);
            assert_eq!(ink.sample_ends, ends);
            assert_eq!(ink.radii.len(), ink.points.len());
            assert!(ink.radii.iter().all(|r| *r == radius));
        }
    }
}
