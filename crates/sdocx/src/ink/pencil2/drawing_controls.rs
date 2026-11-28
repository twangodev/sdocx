use super::test_stroke::stroke;
use crate::Stroke;

pub(super) fn pressure_ramp_stroke() -> Stroke {
    let mut ramp = stroke(2., 0x8033_6699);
    ramp.pressures = vec![0.25, 0.5, 0.75, 1.];
    ramp.tilts.fill(0.4);
    ramp
}
