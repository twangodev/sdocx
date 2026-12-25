use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[allow(dead_code)]
#[path = "../../sdocx/tests/support/mod.rs"]
mod support;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        Self::with_ids(&["one1", "two2"])
    }

    fn with_ids(ids: &[&str]) -> Self {
        Self::with_objects(ids, &[])
    }

    fn with_objects(ids: &[&str], objects: &[Vec<u8>]) -> Self {
        let pages = ids
            .iter()
            .map(|&id| (id, 1080, objects))
            .collect::<Vec<_>>();
        Self::with_page_objects(&pages)
    }

    fn with_page_objects(pages: &[(&str, u32, &[Vec<u8>])]) -> Self {
        let pages = pages
            .iter()
            .map(|(id, width, objects)| {
                let mut page = support::page_with_header(&[objects.to_vec()], 0, *width, 0, &[]);
                let original: Vec<_> = "page".encode_utf16().flat_map(u16::to_le_bytes).collect();
                let offset = page
                    .windows(original.len())
                    .position(|window| window == original)
                    .unwrap();
                let replacement: Vec<_> = id.encode_utf16().flat_map(u16::to_le_bytes).collect();
                page[offset..offset + replacement.len()].copy_from_slice(&replacement);
                ((*id).to_owned(), page)
            })
            .collect();
        Self::with_page_bytes(pages)
    }

    fn with_pdf_paper() -> Self {
        let mut fields = 1_u16.to_le_bytes().to_vec();
        for value in [-1000_i32, 0, 0, 0, 1080, 1527] {
            fields.extend_from_slice(&value.to_le_bytes());
        }
        let page = support::page(&[vec![]], 1 << 8, &fields);
        // Match support::page's built-in UUID and archive filename directly.
        Self::with_page_bytes(vec![("page".into(), page)])
    }

    fn with_page_bytes(pages: Vec<(String, Vec<u8>)>) -> Self {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (id, bytes) in pages {
            zip.start_file(
                format!("{id}.page"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            zip.write_all(&bytes).unwrap();
        }
        Self::from_archive(zip.finish().unwrap().get_ref())
    }

    fn from_archive(bytes: &[u8]) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let directory = std::env::temp_dir().join(format!(
            "sdocx-pdf-cli-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(directory.join("note.sdocx"), bytes).unwrap();
        Self(directory)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_sdocx-cli"))
            .current_dir(&self.0)
            .arg("note.sdocx")
            .args(args)
            .output()
            .unwrap()
    }
}

#[test]
fn marker2_opt_in_accepts_svg_and_rejects_png() {
    let fixture = Fixture::with_ids(&["one1"]);
    let svg = fixture.run(&["--marker2-at-2x", "-o", "output.svg"]);
    assert!(
        svg.status.success(),
        "{}",
        String::from_utf8_lossy(&svg.stderr)
    );
    assert!(
        std::fs::read_to_string(fixture.0.join("output.svg"))
            .unwrap()
            .starts_with("<svg")
    );
    let png = fixture.run(&["--marker2-at-2x", "-o", "output.png"]);
    assert!(!png.status.success());
    assert!(String::from_utf8_lossy(&png.stderr).contains("PNG renders at 1 pixel per page unit"));
}

#[test]
fn marker2_pdf_cli_propagates_scale_to_core() {
    let fixture = Fixture::from_archive(include_bytes!("fixtures/marker2-scale.sdocx"));
    let doc = sdocx::parse(fixture.0.join("note.sdocx")).unwrap();
    assert!(
        doc.pages
            .iter()
            .flat_map(|page| page.strokes())
            .any(|stroke| stroke
                .rendering
                .as_ref()
                .and_then(|r| r.pen_name.as_deref())
                .is_some_and(|name| name.ends_with("Marker2")))
    );
    let layout = sdocx::layout_document(&doc);
    let fonts = sdocx::fonts::FontBook::default();
    let indices: Vec<_> = (0..layout.pages.len()).collect();
    let mut options = sdocx::RenderOptions::default();
    let render = |options: &sdocx::RenderOptions| {
        sdocx::render_layout_pages_pdf_detailed_with_fonts(
            &doc,
            &layout,
            &indices,
            options,
            &sdocx::PdfOptions::from_font_book(&fonts),
            &fonts,
        )
        .unwrap()
        .bytes
    };
    let default = render(&options);
    options.marker2_output_scale = Some(2);
    let scaled = render(&options);
    assert!(
        default != scaled,
        "fixture must exercise the Marker2 2x route"
    );
    for (args, name, expected) in [
        (vec!["-o", "default.pdf"], "default.pdf", default),
        (
            vec!["--marker2-at-2x", "-o", "scaled.pdf"],
            "scaled.pdf",
            scaled,
        ),
    ] {
        let result = fixture.run(&args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(std::fs::read(fixture.0.join(name)).unwrap(), expected);
    }
}

fn text_object(value: &str) -> Vec<u8> {
    use support::binary_records::{frame_with_masks, sized};
    let mut base = 5500_u32.to_le_bytes().to_vec();
    base.extend_from_slice(&2_u16.to_le_bytes());
    base.extend_from_slice(b"tx");
    base.extend_from_slice(&1234_i64.to_le_bytes());
    for coordinate in [20.0_f64, 20.0, 800.0, 200.0] {
        base.extend_from_slice(&coordinate.to_le_bytes());
    }
    base.extend_from_slice(&[0; 5]);
    let mut common = (value.encode_utf16().count() as u32).to_le_bytes().to_vec();
    common.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
    common.extend_from_slice(&[0; 35]);
    let payload = [
        frame_with_masks(0, &[1 << 3], &[1, 0, 0, 0, 0], &base, &0_f32.to_le_bytes()),
        frame_with_masks(6, &[0], &[], &[], &[]),
        frame_with_masks(7, &[0], &[1], &[], &sized(&common)),
        frame_with_masks(2, &[0], &[], &[], &[]),
    ]
    .concat();
    support::object(2, &payload, &[])
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn assert_pdf(path: &Path, sizes: &[[f32; 2]]) {
    let pdf = lopdf::Document::load(path).unwrap();
    assert_eq!(pdf.get_pages().len(), sizes.len());
    for (id, size) in pdf.get_pages().values().zip(sizes) {
        let bounds = pdf
            .get_dictionary(*id)
            .unwrap()
            .get(b"MediaBox")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(bounds[2].as_float().unwrap(), size[0]);
        assert_eq!(bounds[3].as_float().unwrap(), size[1]);
    }
}

#[test]
fn samsung_size_uses_the_note_aspect_ratio_at_a_fixed_page_width() {
    let fixture = Fixture::from_archive(include_bytes!(
        "../../sdocx/tests/fixtures/native_body_table.sdocx"
    ));
    for (args, size) in [
        (vec!["-o", "note.pdf"], [180., 450.]),
        (vec!["--pdf-samsung-size", "-o", "note.pdf"], [600., 1500.]),
    ] {
        let result = fixture.run(&args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_pdf(&fixture.0.join("note.pdf"), &[size]);
    }
}

#[test]
fn pdf_load_width_preserves_the_imported_page_and_resizes_continuations() {
    let fixture = Fixture::from_archive(include_bytes!("fixtures/retained-paper.sdocx"));
    let imported_page = [726.204_3, 595.440_06];

    let original = fixture.run(&["-o", "saved.pdf"]);
    assert!(
        original.status.success(),
        "{}",
        String::from_utf8_lossy(&original.stderr)
    );
    let mut saved = [[600.0, 505.0]; 11];
    saved[0] = imported_page;
    assert_pdf(&fixture.0.join("saved.pdf"), &saved);

    let scaled = fixture.run(&["--pdf-load-width", "1080", "-o", "scaled.pdf"]);
    assert!(
        scaled.status.success(),
        "{}",
        String::from_utf8_lossy(&scaled.stderr)
    );
    let mut resized = [[600.0, 848.0]; 7];
    resized[0] = imported_page;
    assert_pdf(&fixture.0.join("scaled.pdf"), &resized);
}

#[test]
fn integrity_flag_reports_hash_failures_and_missing_coverage_during_conversion() {
    let fixture = Fixture::new();
    let ordinary = fixture.run(&["-o", "ordinary.pdf"]);
    assert!(ordinary.status.success());
    assert!(!String::from_utf8_lossy(&ordinary.stderr).contains("Integrity"));
    let checked = fixture.run(&["--verify-integrity", "-o", "checked.pdf"]);
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let diagnostics = String::from_utf8_lossy(&checked.stderr);
    assert!(diagnostics.contains("Warning [IntegrityMismatch]"));
    assert!(diagnostics.contains("Warning [IntegrityUnavailable]"));
    assert!(diagnostics.contains("Integrity layers: 0 matched, 0 mismatched, 2 unavailable"));
    assert!(diagnostics.contains("Integrity pages: 0 matched, 2 mismatched, 0 unavailable"));
    assert!(diagnostics.contains("Integrity manifest: 0 matched, 0 mismatched, 1 unavailable"));
    assert_pdf(&fixture.0.join("ordinary.pdf"), &[[810.0, 1145.25]; 2]);
    assert_pdf(&fixture.0.join("checked.pdf"), &[[810.0, 1145.25]; 2]);
}

#[test]
fn pdf_extension_flag_override_and_default_path_write_one_document() {
    let fixture = Fixture::new();
    for (args, output) in [
        (vec!["--output", "inferred.PDF"], "inferred.PDF"),
        (vec!["--format", "pdf"], "note.pdf"),
        (
            vec!["--format", "pdf", "--output", "forced.svg"],
            "forced.svg",
        ),
    ] {
        let result = fixture.run(&args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_pdf(&fixture.0.join(output), &[[810.0, 1145.25]; 2]);
    }
    assert_eq!(
        std::fs::read_dir(&fixture.0).unwrap().count(),
        4,
        "input and three PDFs, no per-page files"
    );
    let result = fixture.run(&["-o", "scaled.pdf", "--pdf-dpi", "144"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_pdf(&fixture.0.join("scaled.pdf"), &[[540.0, 763.5]; 2]);
}

#[test]
fn invalid_font_or_scale_does_not_overwrite_output() {
    let fixture = Fixture::new();
    std::fs::write(fixture.0.join("existing.pdf"), b"keep existing output").unwrap();
    std::fs::write(fixture.0.join("bad.ttf"), b"invalid font").unwrap();
    for args in [
        vec!["--font", "missing.ttf"],
        vec!["--font", "bad.ttf"],
        vec!["--pdf-dpi", "0"],
        vec!["--pdf-dpi", "NaN"],
        vec!["--pdf-dpi", "0.001"],
        vec!["--pdf-dpi", "96", "--pdf-samsung-size"],
    ] {
        let mut command = vec!["-o", "existing.pdf"];
        command.extend(args);
        let result = fixture.run(&command);
        assert!(!result.status.success());
        assert_eq!(
            std::fs::read(fixture.0.join("existing.pdf")).unwrap(),
            b"keep existing output"
        );
    }
    for format in ["svg", "png"] {
        for option in [
            &["--pdf-dpi", "144"][..],
            &["--pdf-load-width", "144"],
            &["--pdf-samsung-size"],
        ] {
            let args = [&["-f", format], option].concat();
            let result = fixture.run(&args);
            assert!(!result.status.success());
            assert!(
                String::from_utf8_lossy(&result.stderr)
                    .contains(&format!("{} applies to PDF", option[0]))
            );
            assert!(!fixture.0.join(format!("note.{format}")).exists());
        }
    }
}

#[test]
fn svg_embeds_the_explicitly_selected_font_and_validates_font_input() {
    use base64::Engine;
    let fixture = Fixture::with_objects(&["one1"], &[text_object("Caller font")]);
    let mut font = include_bytes!("../../sdocx/assets/fonts/Roboto-Regular.ttf").to_vec();
    font.extend_from_slice(b"sdocx CLI selected font");
    std::fs::write(fixture.0.join("caller.ttf"), &font).unwrap();
    std::fs::write(
        fixture.0.join("second.ttf"),
        include_bytes!("../../sdocx/assets/fonts/Roboto-Regular.ttf"),
    )
    .unwrap();
    let result = fixture.run(&[
        "--font",
        "caller.ttf",
        "--font",
        "second.ttf",
        "-o",
        "selected.svg",
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = std::fs::read_to_string(fixture.0.join("selected.svg")).unwrap();
    assert!(svg.contains("Caller font"));
    assert!(svg.contains(&base64::engine::general_purpose::STANDARD.encode(&font)));
    for output in ["selected.png", "selected.pdf"] {
        let result = fixture.run(&["--font", "caller.ttf", "-o", output]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    assert!(
        std::fs::read(fixture.0.join("selected.png"))
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
    let extracted = lopdf::Document::load(fixture.0.join("selected.pdf"))
        .unwrap()
        .extract_text(&[1])
        .unwrap();
    assert!(
        extracted.replace('\n', "").contains("Caller font"),
        "{extracted:?}"
    );

    std::fs::write(fixture.0.join("bad.ttf"), b"invalid font").unwrap();
    for (invalid, message) in [
        ("bad.ttf", "no usable font faces"),
        ("missing.ttf", "cannot load font"),
    ] {
        let result = fixture.run(&[
            "--font",
            "caller.ttf",
            "--font",
            invalid,
            "-o",
            "selected.svg",
        ]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(message));
        assert_eq!(
            std::fs::read_to_string(fixture.0.join("selected.svg")).unwrap(),
            svg
        );
    }
}

#[test]
fn selected_page_render_warnings_are_reported_without_failing_export() {
    let fixture = Fixture::with_page_objects(&[
        ("one1", 1080, &[text_object("A")]),
        ("two2", 1080, &[text_object("אא")]),
    ]);
    let expected = "Warning [MissingGlyphs] visible page 2: font \"Roboto\"; codepoints U+05D0";
    let native_fallback =
        "Warning [UnsupportedMeasurementFont] visible page 2: font \"Roboto\"; codepoints U+05D0";
    for format in ["svg", "png", "pdf"] {
        let noisy_output = format!("noisy.{format}");
        let result = fixture.run(&["--pages", "2,2", "-o", &noisy_output]);
        let diagnostics = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{diagnostics}");
        assert!(result.stdout.is_empty());
        assert_eq!(diagnostics.matches(expected).count(), 1, "{diagnostics}");
        assert_eq!(diagnostics.matches("Warning [MissingGlyphs]").count(), 1);
        assert_eq!(
            diagnostics.matches(native_fallback).count(),
            1,
            "{diagnostics}"
        );
        assert_eq!(
            diagnostics
                .matches("Warning [UnsupportedMeasurementFont]")
                .count(),
            1,
        );
        let bytes = std::fs::read(fixture.0.join(&noisy_output)).unwrap();
        match format {
            "svg" => assert!(String::from_utf8(bytes).unwrap().contains("אא")),
            "png" => assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n")),
            "pdf" => assert_eq!(
                lopdf::Document::load_mem(&bytes).unwrap().get_pages().len(),
                1
            ),
            _ => unreachable!(),
        }

        let clean_output = format!("clean.{format}");
        let result = fixture.run(&["--pages", "1", "-o", &clean_output]);
        let diagnostics = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{diagnostics}");
        assert!(result.stdout.is_empty());
        assert!(!diagnostics.contains("] visible page "), "{diagnostics}");
        assert!(fixture.0.join(clean_output).exists());
    }
}

#[test]
fn page_ranges_select_pdf_pages_and_keep_image_page_numbers() {
    let fixture =
        Fixture::with_page_objects(&[("aaa1", 1080, &[]), ("bbb2", 640, &[]), ("ccc3", 800, &[])]);
    let result = fixture.run(&["--pages", "3, 1-1, 3", "-o", "selected.pdf"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_pdf(
        &fixture.0.join("selected.pdf"),
        &[[810.0, 1145.25], [600.0, 1145.25]],
    );
    for format in ["svg", "png"] {
        let result = fixture.run(&["--pages", "3,1", "-f", format]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(fixture.0.join(format!("note_page0.{format}")).exists());
        assert!(fixture.0.join(format!("note_page2.{format}")).exists());
        assert!(!fixture.0.join(format!("note_page1.{format}")).exists());
    }
    let result = fixture.run(&["--pages", "2", "-o", "single.pdf"]);
    assert!(result.status.success());
    assert_pdf(&fixture.0.join("single.pdf"), &[[480.0, 1145.25]]);
    let result = fixture.run(&["--pages", "2", "-o", "single.svg"]);
    assert!(result.status.success());
    assert!(fixture.0.join("single.svg").exists());
}

#[test]
fn invalid_ranges_do_not_overwrite_output() {
    let fixture = Fixture::new();
    let output = fixture.0.join("existing.pdf");
    std::fs::write(&output, b"existing").unwrap();
    for selection in ["", "0", "3", "2-1", "1,", "1-999999999999999999999999"] {
        let result = fixture.run(&["--pages", selection, "-o", "existing.pdf"]);
        assert!(!result.status.success(), "{selection:?}");
        assert_eq!(std::fs::read(&output).unwrap(), b"existing");
    }
}

#[test]
fn svg_and_png_exports_warn_once_for_retained_pdf_background() {
    let fixture = Fixture::with_pdf_paper();
    for format in ["svg", "png"] {
        let output = format!("paper.{format}");
        let result = fixture.run(&["--pages", "1,1", "-f", format, "-o", &output]);
        let diagnostics = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{diagnostics}");
        let expected = "Warning [PdfPaperOmitted] visible page 1 (source page 1): imported PDF background is omitted from this output";
        assert_eq!(diagnostics.matches(expected).count(), 1, "{diagnostics}");
        let bytes = std::fs::read(fixture.0.join(output)).unwrap();
        match format {
            "svg" => assert!(String::from_utf8(bytes).unwrap().starts_with("<svg")),
            "png" => assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n")),
            _ => unreachable!(),
        }
    }
}
