use super::drawing_controls::pressure_ramp_stroke;
use super::prepare_stroke;
use super::test_stroke::record_bytes;
use crate::{Color, Point, Stroke};

pub(super) fn independent_second_stroke() -> Stroke {
    let mut second = pressure_ramp_stroke();
    second.points = vec![
        Point { x: 0., y: 2. },
        Point { x: 10., y: 2. },
        Point { x: 20., y: 4. },
        Point { x: 30., y: 12. },
    ];
    second.pressures = vec![0.9, 0.7, 0.5, 0.3];
    second.pen_width = 10.;
    second.color = Some(Color {
        r: 0xcc,
        g: 0x33,
        b: 0x44,
    });
    let style = &mut second.rendering.as_mut().unwrap().style;
    style.pen_size = Some(10.);
    style.color_argb = Some(0xc0cc3344);
    second
}

#[test]
fn independent_second_stroke_matches_native_geometry() {
    assert_eq!(
        record_bytes(&prepare_stroke(&independent_second_stroke(), 1.).unwrap()),
        include_bytes!("test_assets/drawing/independent-drawing/second.vbo")
    );
}
