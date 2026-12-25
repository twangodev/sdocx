use std::sync::Arc;

use krilla::{Document as PdfDocument, geom::Size, page::PageSettings};

use super::finalize::{
    deduplicate_exponential_functions, finalize_generated_pdf, flatten_nested_actual_text,
    flatten_nested_actual_text_content,
};
use super::svg::SvgError;
use super::{
    PdfOptions, PdfPage, PdfPageContent, SvgNodeIndex, draw_retained_page, ink_field,
    render_pages_pdf,
};
use crate::fonts::{FontBook, NativeFontNameConfig};
use crate::render::{NativeInkRegistry, NativePdfPainter, NativeTextRegistry};
use crate::{BoundingBox, CoverageMesh, RenderedPage};

#[test]
fn repeated_exponential_functions_share_only_identical_dictionaries() {
    use lopdf::{Document, Object, dictionary};
    let mut doc = Document::with_version("1.7");
    let f = dictionary! {
        "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()],
        "Range" => vec![0.into(), 1.into()], "C0" => vec![0.into()],
        "C1" => vec![1.into()], "N" => 1,
    };
    let a = doc.add_object(f.clone());
    let b = doc.add_object(f.clone());
    let mut different = f.clone();
    different.set("N", 2);
    let c = doc.add_object(different);
    let mut context = f;
    context.set("Extra", 1);
    let d = doc.add_object(context.clone());
    let e = doc.add_object(context);
    let stream = doc.add_object(lopdf::Stream::new(
        dictionary! { "Function" => Object::Reference(b) },
        b"unmodified stream content".to_vec(),
    ));
    let holder = doc.add_object(dictionary! { "Functions" => vec![Object::Reference(a), Object::Reference(b), Object::Reference(c), Object::Reference(d), Object::Reference(e)] });
    doc.trailer.set("Root", holder);
    doc.trailer.set("TestFunction", Object::Reference(b));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let out = finalize_generated_pdf(bytes, false, true, &[])
        .unwrap()
        .bytes;
    let result = Document::load_mem(&out).unwrap();
    let values = result
        .get_object(holder)
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Functions")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(values[0], values[1]);
    assert_ne!(values[0], values[2]);
    assert_ne!(values[3], values[4]);
    assert!(!result.objects.contains_key(&b));
    assert!(result.objects.contains_key(&c));
    assert_eq!(
        result.trailer.get(b"TestFunction").unwrap(),
        &Object::Reference(a)
    );
    let stream = result.get_object(stream).unwrap().as_stream().unwrap();
    assert_eq!(stream.dict.get(b"Function").unwrap(), &Object::Reference(a));
    assert_eq!(stream.content, b"unmodified stream content");
}

fn actual_text_properties(text: &str, mcid: i64) -> lopdf::Object {
    let mut properties = lopdf::Dictionary::new();
    properties.set(
        "ActualText",
        lopdf::Object::string_literal(text.as_bytes().to_vec()),
    );
    properties.set("MCID", lopdf::Object::Integer(mcid));
    lopdf::Object::Dictionary(properties)
}

fn bdc(properties: lopdf::Object) -> lopdf::content::Operation {
    lopdf::content::Operation::new(
        "BDC",
        vec![lopdf::Object::Name(b"Span".to_vec()), properties],
    )
}

fn marked_content(actual_texts: &[Option<&str>]) -> lopdf::content::Content {
    let mut operations = Vec::new();
    for (index, text) in actual_texts.iter().enumerate() {
        operations.push(bdc(match text {
            Some(text) => actual_text_properties(text, index as i64),
            None => lopdf::Object::Dictionary(lopdf::Dictionary::new()),
        }));
    }
    for _ in actual_texts {
        operations.push(lopdf::content::Operation::new("EMC", Vec::new()));
    }
    lopdf::content::Content { operations }
}

#[test]
fn generated_pdf_mixed_rewrites_preserve_serialized_graph_boundaries() {
    use lopdf::{Document, Object, content::Content, dictionary, xref::XrefType};

    fn save(document: &mut Document) -> Vec<u8> {
        let mut bytes = Vec::new();
        document.save_to(&mut bytes).unwrap();
        bytes
    }

    let bounds = crate::BoundingBox {
        x_min: 1.0,
        y_min: 1.0,
        x_max: 5.0,
        y_max: 5.0,
    };
    let marker_id = 17;
    let records = [[3.0, 3.0, 1.0, 1.0, 0.0, 1.0, 0.2, 0.4, 0.7]];
    let fields = [ink_field::PdfInkField::radial_circles(
        marker_id, &records, 0.5, bounds,
    )];
    let mut source = PdfDocument::new();
    let mut page = source.start_page_with(PageSettings::new(Size::from_wh(20.0, 20.0).unwrap()));
    let mut surface = page.surface();
    ink_field::emit_marker(&mut surface, marker_id, bounds).unwrap();
    surface.finish();
    page.finish();
    let source = source.finish().unwrap();

    for xref_type in [
        XrefType::CrossReferenceTable,
        XrefType::CrossReferenceStream,
    ] {
        let mut document = Document::load_mem(&source).unwrap();
        document.reference_table.cross_reference_type = xref_type;
        let page_id = document.get_pages()[&1];
        let mut content = document.get_page_content(page_id).unwrap();
        content.push(b'\n');
        content.extend(
            marked_content(&[Some("outer"), Some("inner")])
                .encode()
                .unwrap(),
        );
        document.change_page_content(page_id, content).unwrap();
        let function = dictionary! {
            "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()],
            "Range" => vec![0.into(), 1.into()], "C0" => vec![0.into()],
            "C1" => vec![1.into()], "N" => 1,
        };
        let canonical = document.add_object(function.clone());
        let duplicate = document.add_object(function);
        document.trailer.set("TestFunction", duplicate);
        let bytes = save(&mut document);

        // Model the previous per-pass serialization on the same generated input.
        let mut text = Document::load_mem(&bytes).unwrap();
        assert!(flatten_nested_actual_text(&mut text).unwrap());
        let mut airbrush = Document::load_mem(&save(&mut text)).unwrap();
        assert!(deduplicate_exponential_functions(&mut airbrush));
        let expected = ink_field::replace_markers(&save(&mut airbrush), &fields).unwrap();
        let actual = finalize_generated_pdf(bytes, true, true, &fields)
            .unwrap()
            .bytes;
        assert!(actual == expected, "different PDF bytes for {xref_type:?}");

        let result = Document::load_mem(&actual).unwrap();
        assert_eq!(
            result.trailer.get(b"TestFunction").unwrap(),
            &Object::Reference(canonical)
        );
        if matches!(xref_type, XrefType::CrossReferenceTable) {
            // The removed last ID becomes available again when the classic xref is read.
            assert!(result.get_dictionary(duplicate).unwrap().has(b"ca"));
        }
        let content = Content::decode(&result.get_page_content(page_id).unwrap()).unwrap();
        let actual_texts = content
            .operations
            .iter()
            .filter_map(|operation| {
                operation
                    .operands
                    .get(1)?
                    .as_dict()
                    .ok()?
                    .get(b"ActualText")
                    .ok()?
                    .as_str()
                    .ok()
            })
            .collect::<Vec<_>>();
        assert_eq!(actual_texts, [b"outer"]);
    }
}

#[test]
fn an_unclosed_actual_text_span_is_rejected() {
    let document = lopdf::Document::new();
    let mut malformed = marked_content(&[Some("unclosed")]);
    malformed.operations.pop();
    assert!(flatten_nested_actual_text_content(&document, (0, 0), &mut malformed).is_err());
}

#[test]
fn nested_named_property_is_inlined_without_mutating_shared_resources() {
    use lopdf::{Dictionary, Document, Object, content::Operation};

    let mut document = Document::new();
    let page_id = (7, 0);
    let parent_id = (8, 0);
    let resource_id = (9, 0);
    let mut named = Dictionary::new();
    named.set(
        "ActualText",
        Object::string_literal(b"shared replacement".to_vec()),
    );
    named.set("MCID", Object::Integer(9));
    let mut properties = Dictionary::new();
    properties.set("P", Object::Dictionary(named));
    let mut resources = Dictionary::new();
    resources.set("Properties", Object::Dictionary(properties));
    document
        .objects
        .insert(resource_id, Object::Dictionary(resources));
    let mut parent = Dictionary::new();
    parent.set("Resources", Object::Reference(resource_id));
    document
        .objects
        .insert(parent_id, Object::Dictionary(parent));
    let mut page = Dictionary::new();
    page.set("Parent", Object::Reference(parent_id));
    document.objects.insert(page_id, Object::Dictionary(page));

    let mut content = lopdf::content::Content {
        operations: vec![
            bdc(actual_text_properties("whole source", 0)),
            Operation::new(
                "BDC",
                vec![Object::Name(b"Span".to_vec()), Object::Name(b"P".to_vec())],
            ),
            Operation::new("EMC", Vec::new()),
            Operation::new("EMC", Vec::new()),
        ],
    };
    assert_eq!(
        flatten_nested_actual_text_content(&document, page_id, &mut content).unwrap(),
        1
    );

    let nested = content.operations[1].operands[1].as_dict().unwrap();
    assert!(!nested.has(b"ActualText"));
    assert_eq!(nested.get(b"MCID").unwrap().as_i64().unwrap(), 9);
    let shared = document
        .get_dictionary(resource_id)
        .unwrap()
        .get(b"Properties")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"P")
        .unwrap()
        .as_dict()
        .unwrap();
    assert_eq!(
        shared.get(b"ActualText").unwrap().as_str().unwrap(),
        b"shared replacement"
    );

    // A page's own Resources dictionary shadows the inherited one as a
    // whole. Do not fall back to a parent Properties entry when absent.
    let mut shadowed = document.clone();
    shadowed
        .get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Resources", Object::Dictionary(Dictionary::new()));
    let mut unresolved = lopdf::content::Content {
        operations: vec![
            bdc(actual_text_properties("whole source", 0)),
            Operation::new(
                "BDC",
                vec![Object::Name(b"Span".to_vec()), Object::Name(b"P".to_vec())],
            ),
            Operation::new("EMC", Vec::new()),
            Operation::new("EMC", Vec::new()),
        ],
    };
    assert_eq!(
        flatten_nested_actual_text_content(&shadowed, page_id, &mut unresolved).unwrap(),
        0
    );
    assert_eq!(
        unresolved.operations[1].operands[1].as_name().unwrap(),
        b"P"
    );
}

#[test]
fn split_streams_keep_outer_and_sibling_text_and_the_nested_mcid() {
    use lopdf::{Document, Object, Stream, content::Content};

    let mut source = PdfDocument::new();
    let mut page = source.start_page_with(PageSettings::new(Size::from_wh(20.0, 20.0).unwrap()));
    page.surface().finish();
    page.finish();
    let bytes = source.finish().unwrap();
    let allocated = bytes.clone();
    let address = allocated.as_ptr();
    let unchanged = finalize_generated_pdf(allocated, true, true, &[])
        .unwrap()
        .bytes;
    assert_eq!(unchanged, bytes);
    assert_eq!(unchanged.as_ptr(), address);

    let mut document = Document::load_mem(&bytes).unwrap();
    let page_id = document.get_pages()[&1];
    let first = Content {
        operations: vec![
            bdc(actual_text_properties("whole source", 0)),
            lopdf::content::Operation::new("BMC", vec![Object::Name(b"Artifact".to_vec())]),
        ],
    }
    .encode()
    .unwrap();
    let second = Content {
        operations: vec![
            bdc(actual_text_properties("glyph replacement", 1)),
            lopdf::content::Operation::new("EMC", Vec::new()),
            lopdf::content::Operation::new("EMC", Vec::new()),
            lopdf::content::Operation::new("EMC", Vec::new()),
            bdc(actual_text_properties("sibling", 2)),
            lopdf::content::Operation::new("EMC", Vec::new()),
        ],
    }
    .encode()
    .unwrap();
    let first_id = document.add_object(Stream::new(Default::default(), first));
    let second_id = document.add_object(Stream::new(Default::default(), second));
    document
        .get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set(
            "Contents",
            Object::Array(vec![
                Object::Reference(first_id),
                Object::Reference(second_id),
            ]),
        );
    let mut split_streams = Vec::new();
    document.save_to(&mut split_streams).unwrap();

    let flattened = finalize_generated_pdf(split_streams, true, false, &[])
        .unwrap()
        .bytes;
    let flattened = Document::load_mem(&flattened).unwrap();
    let page_id = flattened.get_pages()[&1];
    let content = Content::decode(&flattened.get_page_content(page_id).unwrap()).unwrap();
    assert_eq!(flattened.get_page_contents(page_id).len(), 1);
    let properties = |index: usize| content.operations[index].operands[1].as_dict().unwrap();
    let actual_text = |index| {
        properties(index)
            .get(b"ActualText")
            .unwrap()
            .as_str()
            .unwrap()
    };
    assert_eq!(actual_text(0), b"whole source");
    assert!(!properties(2).has(b"ActualText"));
    assert_eq!(properties(2).get(b"MCID").unwrap().as_i64().unwrap(), 1);
    assert_eq!(actual_text(6), b"sibling");
}

fn native_ink_registry() -> NativeInkRegistry {
    let mesh = CoverageMesh {
        triangles: vec![crate::CoverageTriangle {
            vertices: [
                crate::CoverageVertex {
                    x: 10.0,
                    y: 10.0,
                    coverage: 0.0,
                },
                crate::CoverageVertex {
                    x: 30.0,
                    y: 10.0,
                    coverage: 0.5,
                },
                crate::CoverageVertex {
                    x: 10.0,
                    y: 30.0,
                    coverage: 1.0,
                },
            ],
        }],
        sample_ends: vec![1],
        terminal_start: 1,
        terminal_end: 1,
        bounds: Some(BoundingBox {
            x_min: 10.0,
            y_min: 10.0,
            x_max: 30.0,
            y_max: 30.0,
        }),
    };
    let mut registry = NativeInkRegistry::default();
    registry.register(&mesh, [0x33, 0x66, 0x99], 0.5).unwrap();
    registry
}

fn paint_ink_groups(groups: &str, ink: &NativeInkRegistry) -> Result<Vec<u8>, SvgError> {
    let tree = usvg::Tree::from_str(
        &format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">{groups}</svg>"#
        ),
        &usvg::Options::default(),
    )
    .unwrap();
    let size = Size::from_wh(100.0, 100.0).unwrap();
    let mut document = PdfDocument::new();
    let mut page = document.start_page_with(PageSettings::new(size));
    let mut surface = page.surface();
    let result = draw_retained_page(
        &mut surface,
        &tree,
        super::PageGeometry {
            surface_size: size,
            drawing_scale: 1.,
            units_per_point: 1.,
        },
        &NativeTextRegistry::default(),
        ink,
        0,
        &mut NativePdfPainter::new(72.0),
    );
    surface.finish();
    page.finish();
    let bytes = document.finish().unwrap();
    result.map(|_| bytes)
}

#[test]
fn embedded_svg_and_page_ink_can_use_the_same_group_id() {
    use base64::{Engine, engine::general_purpose::STANDARD};

    let mut registry = NativeInkRegistry::default();
    let id = registry.register_bitmap();
    let png = crate::ink_raster::encode_rgba8_png(1, 1, &[0, 0, 0, 255]).unwrap();
    let bitmap = format!(
        r#"<image id="{id}" width="1" height="1" href="data:image/png;base64,{}"/>"#,
        STANDARD.encode(png)
    );
    let drawing = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="10"><g id="{id}"><path d="M1 1L10 1L1 8Z"/></g></svg>"#
    );
    let embedded = format!(
        r#"<image x="6" width="12" height="10" href="data:image/svg+xml;base64,{}"/>"#,
        STANDARD.encode(drawing)
    );
    for groups in [format!("{bitmap}{embedded}"), format!("{embedded}{bitmap}")] {
        let bytes = paint_ink_groups(&groups, &registry).unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let page = pdf.get_pages()[&1];
        let content =
            lopdf::content::Content::decode(&pdf.get_page_content(page).unwrap()).unwrap();
        assert_eq!(pdf.get_page_images(page).unwrap().len(), 1);
        assert!(
            content
                .operations
                .iter()
                .any(|op| matches!(op.operator.as_str(), "f" | "f*"))
        );
    }
}

#[test]
fn retained_pdf_requires_exactly_one_svg_node_per_registered_ink_id() {
    let mut bitmap = NativeInkRegistry::default();
    let bitmap_id = bitmap.register_bitmap();
    for (id, ink) in [
        ("sdocx-native-ink-0", native_ink_registry()),
        (bitmap_id.as_str(), bitmap),
    ] {
        let duplicate = format!(r#"<g id="{id}"/><g id="{id}"/>"#);
        for (groups, reason) in [
            (r#"<g id="other"/>"#, "pruned from SVG"),
            (duplicate.as_str(), "duplicate SVG IDs"),
        ] {
            let result = paint_ink_groups(groups, &ink);
            assert!(
                matches!(result, Err(SvgError::Ink(message)) if message.contains(reason)),
                "{id} {reason}"
            );
        }
    }
}

#[test]
fn only_registered_bitmap_groups_require_a_single_image() {
    let mut registry = NativeInkRegistry::default();
    let id = registry.register_bitmap();
    let path = format!(r#"<g id="{id}"><path d="M10 10L30 10L10 30Z"/></g>"#);
    assert!(paint_ink_groups(&path, &NativeInkRegistry::default()).is_ok());
    let result = paint_ink_groups(&path, &registry);
    assert!(matches!(result, Err(SvgError::Ink(message)) if message.contains("lost its image")));
}

#[test]
fn node_index_counts_root_collisions_without_returning_the_root() {
    let tree = usvg::Tree::from_str(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><g id="same"><g id="same"/></g></svg>"#,
        &usvg::Options::default(),
    ).unwrap();
    let usvg::Node::Group(root) = tree.node_by_id("same").unwrap() else {
        panic!("expected named group");
    };
    let index = SvgNodeIndex::new(root);
    assert_eq!(index.count("same"), 2);
    assert!(std::ptr::eq(
        index.first("same").unwrap(),
        &root.children()[0]
    ));
    let usvg::Node::Group(child) = &root.children()[0] else {
        panic!("expected nested group");
    };
    let child_index = SvgNodeIndex::new(child);
    assert_eq!(child_index.count("same"), 1);
    assert!(child_index.first("same").is_none());
}

#[test]
fn node_index_keeps_first_depth_first_duplicate_and_ignores_empty_lookup() {
    let tree = usvg::Tree::from_str(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><g id="parent"><g id="same"/></g><g id="same"/></svg>"#,
        &usvg::Options::default(),
    ).unwrap();
    let index = SvgNodeIndex::new(tree.root());
    assert_eq!(index.count("same"), 2);
    assert!(std::ptr::eq(
        index.first("same").unwrap(),
        tree.node_by_id("same").unwrap()
    ));
    assert!(index.first("").is_none());
    assert_eq!(index.count(""), 0);
    assert!(index.first("missing").is_none());
    assert_eq!(index.count("missing"), 0);
}

#[test]
fn unrepresentable_page_scale_is_rejected_before_drawing_retained_ink() {
    let scene = crate::render::RenderedScene {
        page: RenderedPage::new(
            0,
            100,
            100,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"/>"#,
        ),
        text: NativeTextRegistry::default(),
        ink: NativeInkRegistry::default(),
        text_error: None,
    };
    let sheet = PdfPage::retained(&scene, Some([f64::from(f32::from_bits(1)); 2]));
    let options = PdfOptions::default();
    assert!(matches!(
        super::PdfPageParser::new(&options).prepare(sheet, 3),
        Err(super::PdfError::InvalidPageSize { page_index: 3 })
    ));
}

#[test]
fn retained_pdf_replaces_only_typed_ink_marker_and_keeps_real_images() {
    // The typed field is wholly outside the 100x100 SVG viewport. usvg
    // retains it, and the root clip must continue to hide the replacement
    // Form at the same invocation site.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><defs><filter id="fx"><feGaussianBlur stdDeviation="1"/></filter></defs><image x="1" y="1" width="4" height="3" href="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAADCAYAAAC09K7GAAAAGElEQVR4nGP4z8DwH4SRIJoAlA8EDGAMAGPrGef+nm3iAAAAAElFTkSuQmCC"/><g id="sdocx-native-ink-0" transform="translate(200 0)" opacity="0.5" filter="url(#fx)"><path d="M10 10L30 10L10 30Z" fill="#808080"/></g></svg>"##;
    let page = RenderedPage {
        source_page_index: 0,
        width: 100,
        height: 100,
        svg: svg.into(),
        text_diagnostics: Vec::new(),
        object_diagnostics: Vec::new(),
        geometry_diagnostics: Vec::new(),
        paint_diagnostics: Vec::new(),
        background_diagnostics: Vec::new(),
    };
    let ink = native_ink_registry();
    let bytes = render_pages_pdf(
        [PdfPage {
            page: &page,
            content: PdfPageContent::Retained {
                text: &NativeTextRegistry::default(),
                ink: &ink,
            },
            text_error: None,
            display_size: None,
        }],
        &PdfOptions::default(),
    )
    .unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let (images, forms) = pdf
        .objects
        .values()
        .fold((0, 0), |(images, forms), object| {
            let Ok(stream) = object.as_stream() else {
                return (images, forms);
            };
            match stream.dict.get(b"Subtype").and_then(lopdf::Object::as_name) {
                Ok(b"Image") => (images + 1, forms),
                Ok(b"Form") => (images, forms + 1),
                _ => (images, forms),
            }
        });
    assert_eq!(images, 1, "only the original source image remains");
    let page_images = pdf.get_page_images(pdf.get_pages()[&1]).unwrap();
    let [image] = &page_images[..] else {
        panic!("expected the original page image")
    };
    assert_eq!((image.width, image.height), (4, 3));
    let pixels = pdf
        .get_object(image.id)
        .unwrap()
        .as_stream()
        .unwrap()
        .decompressed_content()
        .unwrap();
    let red = [255, 0, 0];
    let green = [0, 255, 0];
    let blue = [0, 0, 255];
    let yellow = [255, 255, 0];
    assert_eq!(
        pixels,
        [
            red, red, green, green, red, red, green, green, blue, blue, yellow, yellow
        ]
        .concat()
    );
    assert!(
        forms >= 1,
        "the typed ink marker was replaced by a PDF Form"
    );
}

#[test]
fn retained_pdf_qualifies_local_ink_ids_across_pages() {
    let svg = |color: &str| {
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><defs><filter id="fx"><feGaussianBlur stdDeviation="1"/></filter></defs><g id="sdocx-native-ink-0" opacity="0.5" filter="url(#fx)"><path d="M10 10L30 10L10 30Z" fill="{color}"/></g></svg>"##
        )
    };
    let page = |svg: String| RenderedPage {
        source_page_index: 0,
        width: 100,
        height: 100,
        svg,
        text_diagnostics: Vec::new(),
        object_diagnostics: Vec::new(),
        geometry_diagnostics: Vec::new(),
        paint_diagnostics: Vec::new(),
        background_diagnostics: Vec::new(),
    };
    let red_page = page(svg("#ff0000"));
    let blue_page = page(svg("#0000ff"));
    // Both pages deliberately register local ID 0 with the same geometry,
    // but their distinct colors must survive marker replacement separately.
    let source_ink = native_ink_registry();
    let crate::render::NativeInkPayload::Mesh { mesh, .. } =
        &source_ink.fields().next().unwrap().1.payload
    else {
        panic!("expected source mesh");
    };
    let mut red_ink = NativeInkRegistry::default();
    red_ink.register(mesh, [255, 0, 0], 0.5).unwrap();
    let mut blue_ink = NativeInkRegistry::default();
    blue_ink.register(mesh, [0, 0, 255], 0.5).unwrap();
    assert_eq!(
        red_ink.fields().next().unwrap().0.svg_id(),
        "sdocx-native-ink-0"
    );
    assert_eq!(
        blue_ink.fields().next().unwrap().0.svg_id(),
        "sdocx-native-ink-0"
    );
    assert_ne!(
        red_ink.fields().next().unwrap().0.marker_id(0),
        blue_ink.fields().next().unwrap().0.marker_id(1)
    );

    let text = NativeTextRegistry::default();
    let bytes = render_pages_pdf(
        [
            PdfPage {
                page: &red_page,
                content: PdfPageContent::Retained {
                    text: &text,
                    ink: &red_ink,
                },
                text_error: None,
                display_size: None,
            },
            PdfPage {
                page: &blue_page,
                content: PdfPageContent::Retained {
                    text: &text,
                    ink: &blue_ink,
                },
                text_error: None,
                display_size: None,
            },
        ],
        &PdfOptions::default(),
    )
    .unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let pages = pdf.get_pages();
    assert_eq!(pages.len(), 2);

    fn collect_form_colors(
        pdf: &lopdf::Document,
        xobjects: &lopdf::Dictionary,
        visited: &mut std::collections::HashSet<lopdf::ObjectId>,
        colors: &mut Vec<String>,
    ) {
        for object in xobjects.iter().map(|(_, object)| object) {
            let (id, object) = pdf.dereference(object).unwrap();
            if let Some(id) = id
                && !visited.insert(id)
            {
                continue;
            }
            let Ok(stream) = object.as_stream() else {
                continue;
            };
            if stream.dict.get(b"Subtype").unwrap().as_name().unwrap() != b"Form" {
                continue;
            }
            let content = String::from_utf8(stream.decompressed_content().unwrap()).unwrap();
            if content.contains(" rg ") {
                colors.push(content);
            }
            if let Ok(resources) = stream.dict.get(b"Resources") {
                let (_, resources) = pdf.dereference(resources).unwrap();
                if let Ok(xobjects) = resources.as_dict().and_then(|r| r.get(b"XObject")) {
                    let (_, xobjects) = pdf.dereference(xobjects).unwrap();
                    collect_form_colors(pdf, xobjects.as_dict().unwrap(), visited, colors);
                }
            }
        }
    }
    let page_form_color = |page_number: u32| {
        let page_dict = pdf.get_dictionary(pages[&page_number]).unwrap();
        let (_, resources) = pdf
            .dereference(page_dict.get(b"Resources").unwrap())
            .unwrap();
        let resources = resources.as_dict().unwrap();
        let (_, xobjects) = pdf.dereference(resources.get(b"XObject").unwrap()).unwrap();
        let mut colors = Vec::new();
        collect_form_colors(
            &pdf,
            xobjects.as_dict().unwrap(),
            &mut std::collections::HashSet::new(),
            &mut colors,
        );
        assert_eq!(colors.len(), 1, "each page must reference one field Form");
        colors.pop().unwrap()
    };
    let red = page_form_color(1);
    let blue = page_form_color(2);
    assert!(
        red.contains("1 0 0 rg"),
        "first page has its red field form: {red}"
    );
    assert!(
        blue.contains("0 0 1 rg"),
        "second page has its blue field form: {blue}"
    );
    assert_ne!(
        red, blue,
        "page resource targets must not alias by local ID"
    );
    assert!(
        pdf.objects.values().all(|object| object
            .as_stream()
            .ok()
            .and_then(|stream| stream.dict.get(b"Subtype").ok())
            .and_then(|subtype| subtype.as_name().ok())
            != Some(b"Image")),
        "all per-page markers must be removed after replacement"
    );
}

#[test]
fn default_and_cloned_pdf_options_retain_bundled_font_sources() {
    let fonts = FontBook::default();
    let face = fonts.resolve("Roboto", false, false).unwrap();
    let source = fonts.registered_source(&face).unwrap();
    let from_book = PdfOptions::from_font_book(&fonts);
    for options in [PdfOptions::default(), from_book.clone(), from_book] {
        assert!(options.native_font_names.is_some());
        assert_eq!(
            options.native_font_names.as_ref(),
            fonts.native_name_config()
        );
        let restored = options.font_book();
        assert_eq!(restored.native_name_config(), fonts.native_name_config());
        assert_eq!(restored.registered_source(&face).as_ref(), Some(&source));
    }
}

#[test]
fn database_constructor_keeps_native_font_configuration_explicit() {
    let database = FontBook::default().database();
    let options = PdfOptions::new(database.clone());
    assert!(Arc::ptr_eq(&options.font_database, &database));
    assert!(options.native_font_names.is_none());
    assert!(options.font_book().native_name_config().is_none());
    let fonts = options.font_book();
    let face = fonts.resolve("Roboto", false, false).unwrap();
    assert!(fonts.registered_source(&face).is_none());
}

#[test]
fn font_book_constructor_preserves_caller_configuration() {
    let configuration = NativeFontNameConfig::new("custom-family")
        .unwrap()
        .with_family_alias("custom-family", "Roboto")
        .unwrap()
        .with_font_file("Custom-Regular.ttf", "custom-family")
        .unwrap();
    let database = FontBook::default().database();
    let fonts = FontBook::new(database.clone()).with_native_name_config(configuration.clone());
    let options = PdfOptions::from_font_book(&fonts);
    assert!(Arc::ptr_eq(&options.font_database, &database));
    assert_eq!(options.native_font_names.as_ref(), Some(&configuration));
    let restored = options.font_book();
    assert!(Arc::ptr_eq(&restored.database(), &database));
    assert_eq!(restored.native_name_config(), Some(&configuration));
}

#[test]
fn changing_the_database_or_native_configuration_invalidates_registered_sources() {
    let mut replaced_database = PdfOptions::default();
    replaced_database.font_database = Arc::new(replaced_database.font_database.as_ref().clone());
    let replaced_names = PdfOptions {
        native_font_names: Some(
            NativeFontNameConfig::new("custom-family")
                .unwrap()
                .with_family_alias("custom-family", "Roboto")
                .unwrap(),
        ),
        ..Default::default()
    };
    for options in [replaced_database, replaced_names] {
        let fonts = options.font_book();
        assert!(Arc::ptr_eq(&fonts.database(), &options.font_database));
        assert_eq!(
            fonts.native_name_config(),
            options.native_font_names.as_ref()
        );
        let face = fonts.resolve("Roboto", false, false).unwrap();
        assert!(fonts.registered_source(&face).is_none());
    }
}
