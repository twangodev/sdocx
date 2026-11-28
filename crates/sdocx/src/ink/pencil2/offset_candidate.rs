/// Computes a Pencil2 V14 host grain uniform from explicit captured inputs.
/// Matrices are column-major. Only x, y and w lanes are computed. A native
/// matrix anomaly occurs in the unused z lane and does not affect the uniform;
/// a separate full-matrix test records it. No document-to-matrix
/// or point selection or coordinate frame is inferred. This is pure computation.
/// Evidence covers finite moderate synthetic inputs under ARM64 native
/// emulation with host Mesa, including Drawing lifecycle captures. This does
/// not establish saved-page or device fidelity.
/// Conservatively returns `None` for any non-finite input, non-finite computed
/// intermediate or output, zero homogeneous w, or zero dimensions. This
/// validation is a helper policy; exceptional inputs have no native parity claim.
/// The calculator can return offsets outside the canvas paint API's +/-16384
/// pixel guard; such offsets are rejected by `paint_pencil2_with_grain_offset`.
pub fn pencil2_v14_host_grain_offset(
    b: [f32; 16],
    d: [f32; 16],
    point: [f32; 2],
    dimensions: [u32; 2],
) -> Option<[f32; 2]> {
    if b.iter().chain(&d).chain(&point).any(|v| !v.is_finite()) || dimensions.contains(&0) {
        return None;
    }
    let mut m = [0.0; 16];
    for j in 0..4 {
        for i in [0, 1, 3] {
            let mut a = b[4 + i] * d[4 * j + 1];
            a = b[i].mul_add(d[4 * j], a);
            a = b[8 + i].mul_add(d[4 * j + 2], a);
            a = b[12 + i].mul_add(d[4 * j + 3], a);
            if !a.is_finite() {
                return None;
            }
            m[4 * j + i] = a;
        }
    }
    let mut v = [0.0; 4];
    for i in [0, 1, 3] {
        let mut a = m[4 + i] * point[1];
        a = m[i].mul_add(point[0], a);
        a = m[8 + i].mul_add(0.0, a);
        a = m[12 + i].mul_add(1.0, a);
        if !a.is_finite() {
            return None;
        }
        v[i] = a;
    }
    if v[3] == 0.0 {
        return None;
    }
    let mut out = [0.0; 2];
    for i in 0..2 {
        out[i] = ((v[i] / v[3] + 1.0) * 0.5) * dimensions[i] as f32;
        if !out[i].is_finite() {
            return None;
        }
    }
    Some(out)
}

/// Experimental model of the observed start-point dirty/cache lifecycle.
/// The caller owns the start-point updates, native draw matrices and framebuffer
/// dimensions; this does not derive them from a document or model native queue
/// scheduling. A draw with no pending start point returns the previous offset,
/// even if the supplied matrices or dimensions have changed. Before the first
/// successful computation it returns `None`.
#[derive(Default)]
pub struct Pencil2V14HostGrainState {
    pending: Option<[f32; 2]>,
    cached: Option<[f32; 2]>,
}

impl Pencil2V14HostGrainState {
    pub fn set_start_point(&mut self, point: [f32; 2]) {
        self.pending = Some(point);
    }

    /// Computes once after a start-point update and otherwise returns the cache.
    /// A rejected computation leaves the start point pending for a later draw.
    pub fn draw(&mut self, b: [f32; 16], d: [f32; 16], dimensions: [u32; 2]) -> Option<[f32; 2]> {
        if let Some(point) = self.pending {
            let offset = pencil2_v14_host_grain_offset(b, d, point, dimensions)?;
            self.cached = Some(offset);
            self.pending = None;
        }
        self.cached
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_recomputation_preserves_cache_and_pending_point() {
        let mut identity = [0.; 16];
        for i in 0..4 {
            identity[5 * i] = 1.;
        }
        let mut state = Pencil2V14HostGrainState::default();
        state.set_start_point([1., 2.]);
        assert_eq!(
            state.draw(identity, identity, [192, 192]),
            Some([192., 288.])
        );
        state.set_start_point([2., 3.]);
        assert_eq!(state.draw(identity, identity, [0, 192]), None);
        assert_eq!(state.cached, Some([192., 288.]));
        assert_eq!(state.pending, Some([2., 3.]));
        assert_eq!(
            state.draw(identity, identity, [192, 192]),
            Some([288., 384.])
        );
    }
    #[test]
    fn grain_offsets_match_native_square_and_rectangular_viewports() {
        for (
            case,
            point,
            x_column,
            y_column,
            translation,
            square_bits,
            dimensions,
            rectangular_bits,
        ) in [
            (
                "translation",
                [5.0, 9.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [12.0, 12.0],
                [0x4187ffff, 0x41a80000],
                [256, 128],
                [0x41880000, 0x41a80000],
            ),
            (
                "scale",
                [-5.0, -7.0],
                [2.0, 0.0, 0.0],
                [0.0, 0.5, 0.0],
                [12.0, 12.0],
                [0x3ffffff0, 0x41080002],
                [256, 128],
                [0x40000000, 0x41080000],
            ),
            (
                "rotate",
                [5.0, 9.0],
                [0.0, 1.0, 0.0],
                [-1.0, 0.0, 0.0],
                [12.0, 12.0],
                [0x40400000, 0x4187ffff],
                [256, 128],
                [0x40400000, 0x41880000],
            ),
            (
                "shear",
                [3.25, -4.5],
                [1.0, 0.25, 0.0],
                [0.5, 1.0, 0.0],
                [12.0, 12.0],
                [0x41500002, 0x41050002],
                [256, 128],
                [0x41500000, 0x41050000],
            ),
            (
                "perspective",
                [5.0, 9.0],
                [1.0, 0.2, 0.001],
                [0.3, 1.0, -0.002],
                [12.0, 12.0],
                [0x419facfe, 0x41b25171],
                [127, 193],
                [0x419fad00, 0x41b25173],
            ),
            (
                "negative_origin",
                [-80.0, -60.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [-24.0, 8.0],
                [0xc2d00002, 0xc2500002],
                [127, 193],
                [0xc2d00001, 0xc24fffff],
            ),
            (
                "clipped_far_edge",
                [185.0, 183.0],
                [0.5, 0.0, 0.0],
                [0.0, 1.5, 0.0],
                [16.0, -32.0],
                [0x42d90000, 0x43727fff],
                [127, 193],
                [0x42d90000, 0x43727fff],
            ),
        ] {
            let [xx, xy, xw] = x_column;
            let [yx, yy, yw] = y_column;
            let [tx, ty] = translation;
            let drawing = [
                xx, xy, 0., xw, yx, yy, 0., yw, 0., 0., 1., 0., tx, ty, 0., 1.,
            ];
            let mut state = Pencil2V14HostGrainState::default();
            for (frame, expected) in [([192, 192], square_bits), (dimensions, rectangular_bits)] {
                let [width, height] = frame.map(|size| size as f32);
                let projection = [
                    2. / width,
                    0.,
                    0.,
                    0.,
                    0.,
                    2. / height,
                    0.,
                    0.,
                    0.,
                    0.,
                    f32::from_bits(0xb8000100),
                    0.,
                    -1.,
                    -1.,
                    -0.,
                    1.,
                ];
                state.set_start_point(point);
                assert_eq!(
                    state
                        .draw(projection, drawing, frame)
                        .unwrap()
                        .map(f32::to_bits),
                    expected,
                    "{case} {frame:?}"
                );
                let mut moved = drawing;
                moved[12] += 80.;
                assert_eq!(
                    state
                        .draw(projection, moved, frame)
                        .unwrap()
                        .map(f32::to_bits),
                    expected,
                    "{case}: cached offset"
                );
            }
        }
    }
    #[test]
    fn rejects_invalid_and_overflow() {
        let mut id = [0.; 16];
        for i in 0..4 {
            id[5 * i] = 1.;
        }
        assert!(pencil2_v14_host_grain_offset(id, id, [0., 0.], [1, 1]).is_some());
        assert!(pencil2_v14_host_grain_offset(id, id, [f32::NAN, 0.], [1, 1]).is_none());
        assert!(pencil2_v14_host_grain_offset(id, id, [0., 0.], [0, 1]).is_none());
        let mut zero_w = id;
        zero_w[15] = 0.;
        assert!(pencil2_v14_host_grain_offset(id, zero_w, [0., 0.], [1, 1]).is_none());
        let mut big = id;
        big[0] = f32::MAX;
        assert!(pencil2_v14_host_grain_offset(big, big, [0., 0.], [1, 1]).is_none());
    }
    #[test]
    fn unused_z_overflow_does_not_reject_xy() {
        let mut b = [0.; 16];
        let mut d = [0.; 16];
        for i in 0..4 {
            b[5 * i] = 1.;
            d[5 * i] = 1.;
        }
        b[2] = f32::MAX;
        d[0] = 2.;
        assert_eq!(
            pencil2_v14_host_grain_offset(b, d, [0., 0.], [1, 1]),
            Some([0.5, 0.5])
        );
    }
}
