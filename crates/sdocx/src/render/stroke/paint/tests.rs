use crate::render::tests::{document, page_with_uncolored_stroke};
use crate::render::{self, RenderOptions, render_document_svg};
use crate::{Color, Stroke};

#[test]
fn saved_textured_brush_rgb_is_bounded_to_observed_profiles() {
    const PENCIL2: &str = "com.samsung.android.sdk.pen.pen.preload.Pencil2";
    const COLORED_PENCIL: &str = "com.samsung.android.sdk.pen.pen.preload.ColoredPencil";
    const WATERCOLOR: &str = "com.samsung.android.sdk.pen.pen.preload.WaterColorBrush";
    const SIMPLE_BRUSH: &str = "com.samsung.android.sdk.pen.pen.preload.Brush";
    let source = crate::parse_bytes(include_bytes!(
        "../../../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let make_document = |pen_name: &str, advanced_setting: Option<&str>| {
        let mut document = source.clone();
        let stroke = document.pages[0].strokes_mut().next().unwrap();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.pen_name = Some(pen_name.to_owned());
        rendering.advanced_settings = advanced_setting.map(str::to_owned);
        rendering.tool_type_raw = 2;
        rendering.style.color_argb = Some(0x8044_aaee);
        rendering.style.color_type_raw = Some(0);
        rendering.style.stroke_type_raw = Some(0);
        rendering.properties.replay_only = false;
        rendering.properties.eraser = false;
        rendering.properties.fixed_width = false;
        rendering.properties.top_layer_pen = false;
        rendering.properties.alpha_lock = false;
        rendering.properties.fixed_opacity = false;
        rendering.properties.rainbow_effect = false;
        rendering.properties.straighten = false;
        rendering.properties.reveal_mode = false;
        stroke.color = None;
        document
    };

    // Native Drawing controls preserve saved RGB for the selected factory
    // routes; the SimpleBrush color control is synthetic and uses an identity
    // host conversion. These SVG
    // checks cover RGB selection only; they do not assert mask/texture
    // paint or whole-stroke alpha parity.
    for (pen_name, setting) in [
        (PENCIL2, Some("")),
        (PENCIL2, Some("14;")),
        (COLORED_PENCIL, Some("4;")),
        (WATERCOLOR, None),
        (WATERCOLOR, Some("")),
        (SIMPLE_BRUSH, None),
    ] {
        let document = make_document(pen_name, setting);
        let stroke = document.pages[0].strokes().next().unwrap();
        assert_eq!(
            crate::ink::stroke_source_color(stroke),
            Some(Color {
                r: 0x44,
                g: 0xaa,
                b: 0xee,
            })
        );
        assert_eq!(crate::stroke_paint(stroke, false).color, "#44aaee");
        assert_eq!(render::prepare_stroke_for_page(stroke, false).opacity, 1.0);
        let svg = render_document_svg(&document, &RenderOptions::default())[0]
            .svg
            .clone();
        assert!(
            svg.contains(r##"stroke="#44aaee""##),
            "{pen_name} {setting:?}"
        );
    }

    let mut public_override = make_document(SIMPLE_BRUSH, None);
    public_override.pages[0].strokes_mut().next().unwrap().color = Some(Color {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    });
    let public_stroke = public_override.pages[0].strokes().next().unwrap();
    assert_eq!(crate::stroke_paint(public_stroke, false).color, "#123456");
    assert!(
        render_document_svg(&public_override, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#123456""##)
    );

    let mut pencil = make_document(PENCIL2, Some("14;"));
    pencil.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .style
        .color_argb = Some(0x8033_6699);
    assert_eq!(
        crate::stroke_paint(pencil.pages[0].strokes().next().unwrap(), false).color,
        "#336699"
    );
    let mut explicit = pencil.clone();
    explicit.pages[0].strokes_mut().next().unwrap().color = Some(Color {
        r: 0x33,
        g: 0x66,
        b: 0x99,
    });
    assert_eq!(
        render_document_svg(&pencil, &RenderOptions::default())[0].svg,
        render_document_svg(&explicit, &RenderOptions::default())[0].svg
    );
    #[cfg(feature = "pdf")]
    {
        let pdf = |doc| {
            crate::render_document_pdf(
                doc,
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap()
        };
        assert_eq!(pdf(&pencil), pdf(&explicit));
    }
    let mut override_color = pencil.clone();
    override_color.pages[0].strokes_mut().next().unwrap().color = Some(Color {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    });
    assert_eq!(
        crate::stroke_paint(override_color.pages[0].strokes().next().unwrap(), false).color,
        "#123456"
    );
    for setting in [None, Some("1;"), Some("13;")] {
        let unsupported = make_document(PENCIL2, setting);
        assert_eq!(
            crate::stroke_paint(unsupported.pages[0].strokes().next().unwrap(), false).color,
            "#1a1a1a"
        );
        let mut default_color = unsupported.clone();
        default_color.pages[0].strokes_mut().next().unwrap().color = Some(Color {
            r: 0x1a,
            g: 0x1a,
            b: 0x1a,
        });
        assert_eq!(
            render_document_svg(&unsupported, &RenderOptions::default())[0].svg,
            render_document_svg(&default_color, &RenderOptions::default())[0].svg
        );
        #[cfg(feature = "pdf")]
        assert_eq!(
            crate::render_document_pdf(
                &unsupported,
                &RenderOptions::default(),
                &crate::PdfOptions::default()
            )
            .unwrap(),
            crate::render_document_pdf(
                &default_color,
                &RenderOptions::default(),
                &crate::PdfOptions::default()
            )
            .unwrap()
        );
    }

    type RejectedCase = (&'static str, fn(&mut Stroke));
    let rejected: [RejectedCase; 16] = [
        ("unobserved ColoredPencil version", |s| {
            s.rendering.as_mut().unwrap().advanced_settings = Some("3;".into())
        }),
        ("unobserved WaterColor version", |s| {
            s.rendering.as_mut().unwrap().advanced_settings = Some("1;".into())
        }),
        ("tool type", |s| {
            s.rendering.as_mut().unwrap().tool_type_raw = 1
        }),
        ("color type", |s| {
            s.rendering.as_mut().unwrap().style.color_type_raw = Some(1)
        }),
        ("stroke type", |s| {
            s.rendering.as_mut().unwrap().style.stroke_type_raw = Some(1)
        }),
        ("rainbow effect", |s| {
            s.rendering.as_mut().unwrap().properties.rainbow_effect = true
        }),
        ("replay only", |s| {
            s.rendering.as_mut().unwrap().properties.replay_only = true
        }),
        ("eraser", |s| {
            s.rendering.as_mut().unwrap().properties.eraser = true
        }),
        ("fixed width", |s| {
            s.rendering.as_mut().unwrap().properties.fixed_width = true
        }),
        ("top layer", |s| {
            s.rendering.as_mut().unwrap().properties.top_layer_pen = true
        }),
        ("alpha lock", |s| {
            s.rendering.as_mut().unwrap().properties.alpha_lock = true
        }),
        ("fixed opacity", |s| {
            s.rendering.as_mut().unwrap().properties.fixed_opacity = true
        }),
        ("straighten", |s| {
            s.rendering.as_mut().unwrap().properties.straighten = true
        }),
        ("reveal mode", |s| {
            s.rendering.as_mut().unwrap().properties.reveal_mode = true
        }),
        ("metadata", |s| {
            s.rendering.as_mut().unwrap().metadata = None
        }),
        ("missing saved color", |s| {
            s.rendering.as_mut().unwrap().style.color_argb = None
        }),
    ];
    for (reason, mutate) in rejected {
        for (pen, setting) in [
            (WATERCOLOR, None),
            (SIMPLE_BRUSH, None),
            (PENCIL2, Some("14;")),
        ] {
            let mut unsupported = make_document(pen, setting);
            let stroke = unsupported.pages[0].strokes_mut().next().unwrap();
            mutate(stroke);
            assert_eq!(
                crate::stroke_paint(stroke, false).color,
                "#1a1a1a",
                "{pen}: {reason}"
            );
        }
    }

    let unsupported = make_document(SIMPLE_BRUSH, Some(""));
    assert_eq!(
        crate::stroke_paint(unsupported.pages[0].strokes().next().unwrap(), false).color,
        "#1a1a1a"
    );

    let unsupported = make_document(COLORED_PENCIL, Some("3;"));
    assert!(
        render_document_svg(&unsupported, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#1a1a1a""##)
    );
}

#[test]
fn clamps_pressure_while_rendering_strokes() {
    let mut page = page_with_uncolored_stroke();
    page.strokes_mut().next().unwrap().pressures = vec![f64::MAX, f64::MAX];
    let pages = render_document_svg(&document(page), &RenderOptions::default());

    assert!(pages[0].svg.contains(r#"stroke-width="0.80""#));
    assert!(!pages[0].svg.contains("inf"));
}
