mod debugger;
mod ink_raster;
mod js_numbers;
mod progress;
mod render_output;
mod source_summary;
use serde::Serialize;
use source_summary::{AssetDigests, DocumentMetadataSummary};
use std::cell::{RefCell, RefMut};
use wasm_bindgen::prelude::*;

const MAX_BROWSER_INPUT_SIZE: usize = 250 * 1024 * 1024;
const MAX_BROWSER_ENTRY_SIZE: u64 = 256 * 1024 * 1024;
const MAX_BROWSER_TOTAL_UNCOMPRESSED_SIZE: u64 = 1024 * 1024 * 1024;

/// Rasterize the restricted TapePen pattern SVG to straight RGBA8 pixels.
/// Only the documented 120×120 pattern structure and sizes 64, 128 and 256 are accepted.
#[wasm_bindgen]
pub fn rasterize_tapepen_pattern(source: &str, size: usize) -> Result<Vec<u8>, JsError> {
    sdocx::tapepen_pattern::rasterize(source, size).map_err(js_error)
}

/// Parse a `.sdocx` file from bytes.
///
/// Accepts a `Uint8Array` and returns a complete `Document`, including retained
/// source bytes. Use `DocumentSession::inspection` for byte-free asset summaries.
/// This copies source arrays into JavaScript; raw timestamps outside JavaScript's
/// safe integer range cannot be represented by this serializer.
#[wasm_bindgen]
pub fn parse(bytes: &[u8]) -> Result<JsValue, JsError> {
    let doc = sdocx::parse_bytes(bytes).map_err(js_error)?;
    serialize_for_js(&doc)
}

/// A parse-once document session for browser inspection and rendering.
#[wasm_bindgen]
pub struct DocumentSession {
    active: Option<ActiveDocument>,
}

struct ActiveDocument {
    parsed: sdocx::ParsedDocument,
    layout: sdocx::LayoutDocument,
    fonts: sdocx::fonts::FontBook,
    text_cache: RefCell<sdocx::DocumentTextCache>,
    preview: RefCell<Option<CachedPreview>>,
    debugger: debugger::Source,
}

enum PdfProfile {
    Standard,
    Marker2At2x,
    SamsungPageSize,
}

struct CachedPreview {
    page_index: usize,
    color_mode: sdocx::RenderColorMode,
    inverted: bool,
    page: sdocx::PdfPagePreview,
}

#[wasm_bindgen]
impl DocumentSession {
    /// Parse a `.sdocx` document using browser-specific resource limits.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8]) -> Result<DocumentSession, JsError> {
        Self::create(bytes, &mut |_| {})
    }

    /// Parse with live stage counters without retaining the JavaScript listener.
    pub fn create_with_progress(
        bytes: &[u8],
        callback: &js_sys::Function,
    ) -> Result<DocumentSession, JsError> {
        Self::create(bytes, &mut progress::observer(Some(callback)))
    }

    /// Number of visible pages available for preview or export.
    #[wasm_bindgen(getter)]
    pub fn page_count(&self) -> usize {
        self.active.as_ref().map_or(0, ActiveDocument::page_count)
    }

    /// Return the parsed document, visible layout, media summaries, and diagnostics.
    pub fn inspection(&self) -> Result<JsValue, JsError> {
        let active = self.active()?;
        serialize_for_js(&js_numbers::JsSafe(inspection_data(
            &active.parsed,
            &active.layout,
        )))
    }

    /// Render one visible page as a standalone SVG document.
    pub fn render_svg(&self, page_index: usize, color_mode: &str) -> Result<String, JsError> {
        self.render_svg_output(page_index, color_mode, None, false, None)
            .map(|output| output.svg)
    }

    /// Render for an axis-aligned output grid at exactly 2 pixels per page unit.
    /// The caller is responsible for the final rasterization scale and transforms;
    /// later zooming or scaling changes the experimental Marker2 fringe coverage.
    pub fn render_svg_marker2_at_2x(
        &self,
        page_index: usize,
        color_mode: &str,
    ) -> Result<String, JsError> {
        self.render_svg_with_options(page_index, &render_options(color_mode, Some(2))?, None)
            .map(|output| output.svg)
    }

    /// Render one visible page with the diagnostics from that rendering.
    pub fn render_svg_detailed(
        &self,
        page_index: usize,
        color_mode: &str,
    ) -> Result<JsValue, JsError> {
        self.render_svg_details(page_index, color_mode, None)
    }

    /// Rasterize PDF paper for a target page width without scaling the SVG ink.
    #[cfg(target_arch = "wasm32")]
    pub fn render_svg_with_pdf_width(
        &self,
        page_index: usize,
        color_mode: &str,
        width: u32,
        callback: Option<js_sys::Function>,
        invert_pdf_paper: Option<bool>,
    ) -> Result<JsValue, JsError> {
        let page = self.render_svg_output(
            page_index,
            color_mode,
            Some(width),
            invert_pdf_paper.unwrap_or_default(),
            callback.as_ref(),
        )?;
        serialize_for_js(&render_output::SvgOutput::new(page_index, page))
    }

    /// Refine a visible PDF rectangle given its left, top, right and bottom
    /// edges in pixels at the requested width of the entire note page.
    pub fn render_svg_viewport(
        &self,
        page_index: usize,
        color_mode: &str,
        page_width: u32,
        edges: &[u32],
        callback: Option<js_sys::Function>,
        invert_pdf_paper: Option<bool>,
    ) -> Result<JsValue, JsError> {
        let viewport = edges
            .try_into()
            .ok()
            .and_then(|edges| sdocx::PdfViewport::new(page_width, edges))
            .ok_or_else(|| JsError::new("invalid PDF viewport"))?;
        let page = self.active()?.render_viewport(
            page_index,
            color_mode,
            viewport,
            invert_pdf_paper.unwrap_or_default(),
            &mut progress::observer(callback.as_ref()),
        )?;
        serialize_for_js(&render_output::SvgOutput::new(page_index, page))
    }

    /// Add a TTF/OTF font for preview, replay, and PDF export.
    pub fn add_pdf_font(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        self.active
            .as_mut()
            .ok_or_else(disposed_document_error)?
            .add_font(bytes)
            .map_err(js_error)
    }

    /// Export all visible pages, or one zero-based page, using the CLI's PDF engine.
    /// Returns PDF bytes with bundled fonts and any supplied additional faces.
    pub fn render_pdf(
        &self,
        page_index: Option<usize>,
        color_mode: &str,
    ) -> Result<Vec<u8>, JsError> {
        let indices = match page_index {
            Some(index) => vec![u32::try_from(index).map_err(|_| page_out_of_bounds_error())?],
            None => (0..self.page_count() as u32).collect(),
        };
        self.render_pdf_pages(&indices, color_mode)
    }

    /// Resolve a one-based range expression into sorted, unique zero-based indices.
    pub fn resolve_pages(&self, selection: &str) -> Result<Vec<u32>, JsError> {
        let active = self.active()?;
        sdocx::parse_page_selection(selection, active.page_count())
            .map(|indices| indices.into_iter().map(|index| index as u32).collect())
            .map_err(js_error)
    }

    /// Export explicit zero-based visible pages in the supplied order.
    pub fn render_pdf_pages(
        &self,
        page_indices: &[u32],
        color_mode: &str,
    ) -> Result<Vec<u8>, JsError> {
        self.render_pdf_output(page_indices, color_mode, PdfProfile::Standard, None)
            .map(|output| output.bytes)
    }

    pub fn render_pdf_pages_samsung_size(
        &self,
        page_indices: &[u32],
        color_mode: &str,
    ) -> Result<Vec<u8>, JsError> {
        self.render_pdf_output(page_indices, color_mode, PdfProfile::SamsungPageSize, None)
            .map(|output| output.bytes)
    }

    /// Export pages for an axis-aligned output grid at exactly 2 pixels per page
    /// unit. The caller must ensure the final PDF rasterization uses that grid;
    /// zooming or other transforms change experimental Marker2 fringe coverage.
    pub fn render_pdf_pages_marker2_at_2x(
        &self,
        page_indices: &[u32],
        color_mode: &str,
    ) -> Result<Vec<u8>, JsError> {
        self.render_pdf_output(page_indices, color_mode, PdfProfile::Marker2At2x, None)
            .map(|output| output.bytes)
    }

    /// Export visible pages in order with one report per physical PDF page.
    /// Continuous paper reports include a zero-based `paper_page.index` and total `paper_page.count`.
    pub fn render_pdf_pages_detailed(
        &self,
        page_indices: &[u32],
        color_mode: &str,
    ) -> Result<JsValue, JsError> {
        self.render_pdf_details(page_indices, color_mode, None)
    }

    /// Render vector SVG with live preparation and object counters.
    pub fn render_svg_detailed_with_progress(
        &self,
        page_index: usize,
        color_mode: &str,
        callback: &js_sys::Function,
    ) -> Result<JsValue, JsError> {
        self.render_svg_details(page_index, color_mode, Some(callback))
    }

    /// Export the same detailed PDF reports with live scene and page-writing counters.
    pub fn render_pdf_pages_detailed_with_progress(
        &self,
        page_indices: &[u32],
        color_mode: &str,
        callback: &js_sys::Function,
    ) -> Result<JsValue, JsError> {
        self.render_pdf_details(page_indices, color_mode, Some(callback))
    }

    /// Lazy debugger request. Large integers are returned as decimal strings.
    pub fn debug(&mut self, request: &str) -> Result<String, JsError> {
        let active = self
            .active
            .as_mut()
            .ok_or_else(|| JsError::new("session disposed"))?;
        active
            .debugger
            .request_with_text_cache(
                &active.parsed,
                &active.layout,
                request,
                &active.fonts,
                active.text_cache.get_mut(),
            )
            .map_err(js_error)
    }

    /// Release the parsed document before the JavaScript wrapper is collected.
    pub fn dispose(&mut self) {
        self.active = None;
    }
}

impl DocumentSession {
    fn create(
        bytes: &[u8],
        observer: &mut dyn FnMut(sdocx::Progress),
    ) -> Result<DocumentSession, JsError> {
        if bytes.len() > MAX_BROWSER_INPUT_SIZE {
            return Err(JsError::new("input exceeds the browser limit of 250 MiB"));
        }

        let options = browser_parse_options();
        let parsed = sdocx::parse_bytes_detailed_with_progress(bytes, &options, observer)
            .map_err(js_error)?;
        let layout = sdocx::layout_document_with_progress(&parsed.document, observer);
        observer(sdocx::Progress::pending(sdocx::ProgressStage::Preparing));
        Ok(Self {
            active: Some(ActiveDocument {
                debugger: debugger::Source::new(bytes)?,
                parsed,
                layout,
                fonts: sdocx::fonts::FontBook::default(),
                text_cache: RefCell::new(sdocx::DocumentTextCache::default()),
                preview: RefCell::default(),
            }),
        })
    }

    fn active(&self) -> Result<&ActiveDocument, JsError> {
        self.active.as_ref().ok_or_else(disposed_document_error)
    }

    fn render_svg_details(
        &self,
        page_index: usize,
        color_mode: &str,
        callback: Option<&js_sys::Function>,
    ) -> Result<JsValue, JsError> {
        let page = self.render_svg_output(page_index, color_mode, None, false, callback)?;
        serialize_for_js(&render_output::SvgOutput::new(page_index, page))
    }

    fn render_svg_output(
        &self,
        page_index: usize,
        color_mode: &str,
        pdf_background_width: Option<u32>,
        invert_pdf_paper: bool,
        callback: Option<&js_sys::Function>,
    ) -> Result<sdocx::RenderedPage, JsError> {
        let mut options = render_options(color_mode, None)?;
        options.pdf_background_width = pdf_background_width;
        options.invert_pdf_paper = invert_pdf_paper;
        self.render_svg_with_options(page_index, &options, callback)
    }

    fn render_svg_with_options(
        &self,
        page_index: usize,
        options: &sdocx::RenderOptions,
        callback: Option<&js_sys::Function>,
    ) -> Result<sdocx::RenderedPage, JsError> {
        let active = self.active()?;
        active
            .borrow_render_cache()?
            .render_layout_page_svg_with_progress(
                &active.parsed.document,
                &active.layout,
                page_index,
                options,
                &active.fonts,
                &mut progress::observer(callback),
            )
            .ok_or_else(page_out_of_bounds_error)
    }

    fn render_pdf_details(
        &self,
        page_indices: &[u32],
        color_mode: &str,
        callback: Option<&js_sys::Function>,
    ) -> Result<JsValue, JsError> {
        let output =
            self.render_pdf_output(page_indices, color_mode, PdfProfile::Standard, callback)?;
        serialize_for_js(&render_output::PdfOutput::from(output))
    }

    fn render_pdf_output(
        &self,
        page_indices: &[u32],
        color_mode: &str,
        profile: PdfProfile,
        callback: Option<&js_sys::Function>,
    ) -> Result<sdocx::PdfOutput, JsError> {
        let active = self.active()?;
        let mut options = render_options(color_mode, None)?;
        let page_indices = page_indices
            .iter()
            .map(|&index| index as usize)
            .collect::<Vec<_>>();
        if page_indices
            .iter()
            .any(|&index| index >= active.page_count())
        {
            return Err(page_out_of_bounds_error());
        }
        let mut pdf_options = sdocx::PdfOptions::new(active.fonts.database());
        match profile {
            PdfProfile::Standard => {}
            PdfProfile::Marker2At2x => options.marker2_output_scale = Some(2),
            PdfProfile::SamsungPageSize => pdf_options.samsung_page_size = true,
        }
        let mut cache = active.borrow_render_cache()?;
        sdocx::render_layout_pages_pdf_detailed_with_cache_and_progress(
            &active.parsed.document,
            &active.layout,
            &page_indices,
            &options,
            &pdf_options,
            &active.fonts,
            &mut cache,
            &mut progress::observer(callback),
        )
        .map_err(js_error)
    }
}

impl ActiveDocument {
    fn render_viewport(
        &self,
        page_index: usize,
        color_mode: &str,
        viewport: sdocx::PdfViewport,
        inverted: bool,
        observer: &mut dyn FnMut(sdocx::Progress),
    ) -> Result<sdocx::RenderedPage, JsError> {
        let mut cache = self.borrow_render_cache()?;
        let mut preview = self.preview.borrow_mut();
        let mut options = render_options(color_mode, None)?;
        options.invert_pdf_paper = inverted;
        let document = &self.parsed.document;
        let current = match preview.as_mut() {
            Some(current)
                if current.page_index == page_index
                    && current.color_mode == options.color_mode
                    && current.inverted == inverted =>
            {
                current
            }
            _ => {
                let page = self
                    .layout
                    .pages
                    .get(page_index)
                    .ok_or_else(page_out_of_bounds_error)?;
                options.pdf_background_width = Some(page.page.width.min(1080));
                let page = cache
                    .prepare_pdf_preview(
                        document,
                        &self.layout,
                        page_index,
                        &options,
                        &self.fonts,
                        observer,
                    )
                    .ok_or_else(page_out_of_bounds_error)?;
                preview.insert(CachedPreview {
                    page_index,
                    color_mode: options.color_mode,
                    inverted,
                    page,
                })
            }
        };
        Ok(current.page.render(document, &mut cache, viewport))
    }

    fn page_count(&self) -> usize {
        self.layout.pages.len()
    }

    fn borrow_render_cache(&self) -> Result<RefMut<'_, sdocx::DocumentTextCache>, JsError> {
        self.text_cache
            .try_borrow_mut()
            .map_err(|_| JsError::new("document rendering is already in progress"))
    }

    fn add_font(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut database = self.fonts.database();
        let before = database.faces().count();
        std::sync::Arc::make_mut(&mut database).load_font_data(bytes.to_vec());
        if database.faces().count() == before {
            return Err("no usable PDF font faces in the supplied data".into());
        }
        self.fonts = sdocx::fonts::FontBook::new(database);
        self.text_cache.get_mut().clear();
        self.preview.get_mut().take();
        Ok(())
    }
}

fn render_options(
    color_mode: &str,
    marker2_output_scale: Option<u32>,
) -> Result<sdocx::RenderOptions, JsError> {
    let mut options = sdocx::RenderOptions::default();
    options.color_mode = parse_render_color_mode(color_mode)?;
    options.marker2_output_scale = marker2_output_scale;
    Ok(options)
}

fn js_error(error: impl std::fmt::Display) -> JsError {
    JsError::new(&error.to_string())
}

fn serialize_for_js(value: &impl Serialize) -> Result<JsValue, JsError> {
    serde_wasm_bindgen::to_value(value).map_err(js_error)
}

fn disposed_document_error() -> JsError {
    JsError::new("document session has been disposed")
}

fn page_out_of_bounds_error() -> JsError {
    JsError::new("page index is out of bounds")
}

fn browser_parse_options() -> sdocx::ParseOptions {
    let limits = sdocx::ParseLimits {
        max_entry_size: MAX_BROWSER_ENTRY_SIZE,
        max_total_uncompressed_size: MAX_BROWSER_TOTAL_UNCOMPRESSED_SIZE,
        ..sdocx::ParseLimits::default()
    };
    sdocx::ParseOptions {
        limits,
        ..Default::default()
    }
}

fn parse_render_color_mode(value: &str) -> Result<sdocx::RenderColorMode, JsError> {
    match value {
        "auto" => Ok(sdocx::RenderColorMode::Auto),
        "light" => Ok(sdocx::RenderColorMode::Light),
        "dark" => Ok(sdocx::RenderColorMode::Dark),
        _ => Err(JsError::new("color mode must be one of: auto, light, dark")),
    }
}

#[derive(Serialize)]
struct Inspection<'a> {
    document: InspectionDocument<'a>,
    layout: &'a sdocx::LayoutDocument,
    stored_page_count: usize,
    page_manifest: Option<source_summary::PageManifestSummary<'a>>,
    report: &'a sdocx::ParseReport,
}

#[derive(Serialize)]
struct InspectionDocument<'a> {
    pages: &'a [sdocx::Page],
    metadata: DocumentMetadataSummary<'a>,
}

fn inspection_data<'a>(
    parsed: &'a sdocx::ParsedDocument,
    layout: &'a sdocx::LayoutDocument,
) -> Inspection<'a> {
    let document = &parsed.document;
    Inspection {
        document: InspectionDocument {
            pages: &document.pages,
            metadata: DocumentMetadataSummary::new(&document.metadata, AssetDigests::Include),
        },
        layout,
        stored_page_count: parsed.stored_pages.len(),
        page_manifest: parsed.page_manifest.as_ref().map(Into::into),
        report: &parsed.report,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DocumentSession, MAX_BROWSER_ENTRY_SIZE, MAX_BROWSER_TOTAL_UNCOMPRESSED_SIZE, PdfProfile,
        browser_parse_options, parse_render_color_mode,
    };
    use base64::Engine as _;
    use sdocx::fonts::{FontBook, fontdb};
    use std::sync::Arc;

    fn assert_embedded_face(svg: &str, face: &sdocx::fonts::ResolvedFace) {
        let prefix = format!("@font-face{{font-family:\"{}\"", face.svg_family());
        let rule = svg
            .split_once(&prefix)
            .unwrap()
            .1
            .split('}')
            .next()
            .unwrap();
        assert!(rule.contains(&format!(
            "data:font/ttf;base64,{}\"",
            base64::engine::general_purpose::STANDARD.encode(face.bytes())
        )));
    }

    #[test]
    fn browser_options_bound_archive_expansion() {
        let options = browser_parse_options();
        assert_eq!(options.limits.max_entry_size, MAX_BROWSER_ENTRY_SIZE);
        assert_eq!(
            options.limits.max_total_uncompressed_size,
            MAX_BROWSER_TOTAL_UNCOMPRESSED_SIZE
        );
        assert_eq!(
            options.limits.max_pages,
            sdocx::ParseLimits::default().max_pages
        );
    }

    #[test]
    fn render_color_modes_use_stable_string_names() {
        assert_eq!(
            parse_render_color_mode("auto").unwrap(),
            sdocx::RenderColorMode::Auto
        );
        assert_eq!(
            parse_render_color_mode("light").unwrap(),
            sdocx::RenderColorMode::Light
        );
        assert_eq!(
            parse_render_color_mode("dark").unwrap(),
            sdocx::RenderColorMode::Dark
        );
    }

    #[test]
    fn added_fonts_replace_cached_fallbacks_for_preview_replay_and_pdf() {
        let page = crate::debugger::support::page(&[Vec::new()], 0, &[]);
        let archive = crate::debugger::support::archive(&page);
        let mut session = DocumentSession::new(&archive).unwrap();
        let active = session.active.as_mut().unwrap();
        let mut database = fontdb::Database::new();
        database
            .load_font_data(include_bytes!("../../sdocx/assets/fonts/Roboto-Regular.ttf").to_vec());
        database.set_sans_serif_family("Roboto");
        active.fonts = FontBook::new(Arc::new(database));
        let original_database = active.fonts.database();

        let text = "iiiiiiii iiiiiiii";
        let mut payload = vec![0; 8];
        payload.extend(12_u16.to_le_bytes());
        payload.extend(b"Roboto Mono\0");
        let text_box = sdocx::RichTextBox {
            text_area_type: None,
            bbox: Default::default(),
            rotation_degrees: None,
            text: text.into(),
            color: None,
            highlight_color: None,
            underline: false,
            font_size: Some(20.0),
            runs: Vec::new(),
            spans: vec![sdocx::RichTextSpan {
                kind: sdocx::RichTextSpanType::FontName,
                start_utf16: 0,
                end_utf16: text.encode_utf16().count() as u32,
                interval_type: sdocx::SpanIntervalType::from(0),
                payload,
            }],
            paragraphs: Vec::new(),
            object_spans: Vec::new(),
            text_sections: Vec::new(),
            margins: None,
            gravity: None,
        };
        let parsed = &mut active.parsed;
        parsed.document.pages[0].width = 160;
        parsed.document.metadata.flow_page_padding = Some((10, 0));
        parsed.document.pages[0]
            .objects
            .push(sdocx::PageElement::TextBox(text_box).into());
        active.layout = sdocx::layout_document(&parsed.document);

        let before = session.render_svg(0, "light").unwrap();
        assert_embedded_face(
            &before,
            &session
                .active()
                .unwrap()
                .fonts
                .resolve("Roboto", false, false)
                .unwrap(),
        );
        assert!(!before.contains("Roboto Mono"));
        session
            .add_pdf_font(include_bytes!(
                "../../sdocx/assets/fonts/RobotoMono-Regular.ttf"
            ))
            .unwrap();
        assert_eq!(original_database.faces().count(), 1);
        let fonts = &session.active().unwrap().fonts;
        assert_eq!(fonts.database().faces().count(), 2);
        assert!(!Arc::ptr_eq(&original_database, &fonts.database()));
        assert_eq!(
            fonts.resolve("Roboto Mono", false, false).unwrap().family,
            "Roboto Mono"
        );

        let preview = session.render_svg(0, "light").unwrap();
        assert_embedded_face(
            &preview,
            &fonts.resolve("Roboto Mono", false, false).unwrap(),
        );
        assert_ne!(preview, before);
        for kind in ["replay-svg", "background"] {
            let response = session
                .debug(&format!(
                    r#"{{"kind":"{kind}","page":0,"colorMode":"light"}}"#
                ))
                .unwrap();
            let response: serde_json::Value = serde_json::from_str(&response).unwrap();
            assert_eq!(response["svg"].as_str().unwrap(), preview, "{kind}");
        }
        let pdf = session.render_pdf(Some(0), "light").unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        assert!(
            pdf.windows(b"RobotoMono-Regular".len())
                .any(|window| window == b"RobotoMono-Regular")
        );
        let repeated_pdf = session.render_pdf_pages(&[0], "light").unwrap();
        assert_eq!(repeated_pdf, pdf);
        session.dispose();
        assert_eq!(session.page_count(), 0);
    }

    fn body_session(text: &str, family: &str) -> DocumentSession {
        let page = crate::debugger::support::page(&[Vec::new()], 0, &[]);
        let archive = crate::debugger::support::archive(&page);
        let mut session = DocumentSession::new(&archive).unwrap();
        let active = session.active.as_mut().unwrap();
        let mut database = fontdb::Database::new();
        database
            .load_font_data(include_bytes!("../../sdocx/assets/fonts/Roboto-Regular.ttf").to_vec());
        database.set_sans_serif_family("Roboto");
        active.fonts = FontBook::new(Arc::new(database));
        let mut payload = vec![0; 8];
        payload.extend(((family.len() + 1) as u16).to_le_bytes());
        payload.extend(family.as_bytes());
        payload.push(0);
        let parsed = &mut active.parsed;
        parsed.document.pages[0].width = 260;
        parsed.document.pages[0].height = 120;
        parsed.document.pages = vec![parsed.document.pages[0].clone(); 3];
        parsed.document.metadata.flow_page_padding = Some((10, 0));
        parsed.document.metadata.note_text = Some(sdocx::RichTextBox {
            text_area_type: None,
            bbox: Default::default(),
            rotation_degrees: None,
            text: text.into(),
            color: None,
            highlight_color: None,
            underline: false,
            font_size: Some(20.0),
            runs: Vec::new(),
            spans: vec![sdocx::RichTextSpan {
                kind: sdocx::RichTextSpanType::FontName,
                start_utf16: 0,
                end_utf16: text.encode_utf16().count() as u32,
                interval_type: sdocx::SpanIntervalType::from(0),
                payload,
            }],
            paragraphs: Vec::new(),
            object_spans: Vec::new(),
            text_sections: Vec::new(),
            margins: None,
            gravity: None,
        });
        active.layout = sdocx::layout_document(&parsed.document);
        session
    }

    #[test]
    fn marker2_2x_svg_api_passes_explicit_scale_to_core() {
        let mut session = body_session("", "Roboto");
        let active = session.active.as_mut().unwrap();
        let parsed = &mut active.parsed;
        let mut style = serde_json::to_value(sdocx::StrokeStyle::default()).unwrap();
        style["color_argb"] = serde_json::json!(0x80994422u32);
        style["pen_size"] = serde_json::json!(2.0);
        style["stroke_type_raw"] = serde_json::json!(0);
        let stroke = sdocx::Stroke {
            rendering: Some(serde_json::from_value(serde_json::json!({
                "metadata": null,
                "pen_name": "com.samsung.android.sdk.pen.pen.preload.Marker2",
                "advanced_settings": "",
                "tool_type_raw": 2,
                "properties": { "compressed": true, "replay_only": false, "stylus_channels": false, "eraser": false, "fixed_width": false, "millisecond_timestamps": false, "top_layer_pen": false, "alpha_lock": false, "binary_added": true, "generated": false, "fixed_opacity": false, "rainbow_effect": false, "straighten": false, "reveal_mode": false },
                "style": style
            })).unwrap()),
            bbox: Default::default(),
            points: vec![
                sdocx::Point { x: 20., y: 20. },
                sdocx::Point { x: 30., y: 20. },
                sdocx::Point { x: 40., y: 30. },
                sdocx::Point { x: 50., y: 30. },
            ],
            pressures: vec![1.; 4],
            timestamps: vec![],
            tilts: vec![],
            orientations: vec![],
            color: Some(sdocx::Color {
                r: 0x99,
                g: 0x44,
                b: 0x22,
            }),
            pen_width: 2.,
        };
        parsed.document.pages[0].objects.push(stroke.into());
        active.layout = sdocx::layout_document(&parsed.document);
        let active = session.active().unwrap();
        let mut options = sdocx::RenderOptions::default();
        options.color_mode = sdocx::RenderColorMode::Light;
        options.marker2_output_scale = Some(2);
        let expected = sdocx::render_layout_page_svg_with_fonts(
            &active.parsed.document,
            &active.layout,
            0,
            &options,
            &active.fonts,
        )
        .unwrap();
        assert_eq!(
            session.render_svg_marker2_at_2x(0, "light").unwrap(),
            expected.svg
        );
        assert_ne!(session.render_svg(0, "light").unwrap(), expected.svg);
        let expected_pdf = sdocx::render_layout_pages_pdf_detailed_with_cache(
            &active.parsed.document,
            &active.layout,
            &[0],
            &options,
            &sdocx::PdfOptions::new(active.fonts.database()),
            &active.fonts,
            &mut sdocx::DocumentTextCache::default(),
        )
        .unwrap();
        let pdf = session
            .render_pdf_pages_marker2_at_2x(&[0], "light")
            .unwrap();
        assert_eq!(pdf, expected_pdf.bytes);
        assert_ne!(pdf, session.render_pdf_pages(&[0], "light").unwrap());
    }

    #[test]
    fn body_preparation_preserves_cold_and_warm_pages_across_themes() {
        let mut session = body_session(&"alpha beta gamma delta epsilon ".repeat(80), "Roboto");
        assert_eq!(session.page_count(), 3);
        for color_mode in ["light", "dark", "auto", "light"] {
            let mut options = sdocx::RenderOptions::default();
            options.color_mode = parse_render_color_mode(color_mode).unwrap();
            for page_index in [2, 0, 1, 2] {
                let active = session.active().unwrap();
                let expected = sdocx::render_layout_page_svg_with_fonts(
                    &active.parsed.document,
                    &active.layout,
                    page_index,
                    &options,
                    &active.fonts,
                )
                .unwrap();
                assert_eq!(
                    session.render_svg(page_index, color_mode).unwrap(),
                    expected.svg
                );
                assert_eq!(
                    session.render_svg(page_index, color_mode).unwrap(),
                    expected.svg
                );
            }
            let preview = session.render_svg(0, color_mode).unwrap();
            for kind in ["replay-svg", "background"] {
                let response = session
                    .debug(&format!(
                        r#"{{"kind":"{kind}","page":0,"colorMode":"{color_mode}"}}"#,
                    ))
                    .unwrap();
                let response: serde_json::Value = serde_json::from_str(&response).unwrap();
                assert_eq!(response["svg"].as_str().unwrap(), preview);
            }
        }
        let warm_pdf = session.render_pdf_pages(&[2, 0, 2], "light").unwrap();
        let cold_session = body_session(&"alpha beta gamma delta epsilon ".repeat(80), "Roboto");
        assert_eq!(
            cold_session.render_pdf_pages(&[2, 0, 2], "light").unwrap(),
            warm_pdf
        );
    }

    #[test]
    fn panning_reuses_prepared_ink_until_the_page_or_theme_changes() {
        let session = DocumentSession::new(include_bytes!(
            "../../sdocx-cli/tests/fixtures/retained-paper.sdocx"
        ))
        .unwrap();
        let active = session.active().unwrap();
        let original = session.render_svg(0, "light").unwrap();
        let render = |x, mode| {
            let mut calls = 0;
            let viewport = sdocx::PdfViewport::new(8000, [x, 0, x + 512, 512]).unwrap();
            let output = active
                .render_viewport(0, mode, viewport, false, &mut |_| calls += 1)
                .unwrap();
            assert!(output.svg.contains("data-pdf-detail"));
            (output.svg, calls)
        };
        let (left, calls) = render(0, "light");
        assert!(calls > 0);
        let (right, calls) = render(4096, "light");
        assert_ne!(left, right);
        assert_eq!(calls, 0);
        assert_eq!(render(0, "light"), (left, 0));
        assert!(render(0, "dark").1 > 0);
        assert_eq!(original, session.render_svg(0, "light").unwrap());
    }

    #[test]
    fn inverting_a_prepared_viewport_and_replay_keeps_exports_unchanged() {
        let mut session = DocumentSession::new(include_bytes!(
            "../../sdocx-cli/tests/fixtures/retained-paper.sdocx"
        ))
        .unwrap();
        let original = session
            .render_svg_output(0, "auto", Some(256), false, None)
            .unwrap();
        let inverted = session
            .render_svg_output(0, "auto", Some(256), true, None)
            .unwrap();
        assert_ne!(original.svg, inverted.svg);
        let viewport = sdocx::PdfViewport::new(6000, [0, 0, 512, 512]).unwrap();
        let draw = |inverted| {
            session
                .active()
                .unwrap()
                .render_viewport(0, "auto", viewport, inverted, &mut |_| {})
                .unwrap()
                .svg
        };
        let normal = draw(false);
        assert_ne!(normal, draw(true));
        assert_eq!(normal, draw(false));
        let replay: serde_json::Value = serde_json::from_str(
            &session
                .debug(r#"{"kind":"replay-svg","page":0,"colorMode":"auto","invertPdfPaper":true}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(replay["defaultInk"], "#ffffff");
        assert_eq!(
            original,
            session
                .render_svg_output(0, "auto", Some(256), false, None)
                .unwrap()
        );
    }

    #[test]
    fn switching_pdf_preview_sizes_keeps_the_session_page_and_export_geometry() {
        let session = DocumentSession::new(include_bytes!(
            "../../sdocx-cli/tests/fixtures/retained-paper.sdocx"
        ))
        .unwrap();
        let active = session.active().unwrap();
        let page = &active.layout.pages[0].page;
        let original = session.render_pdf(Some(0), "light").unwrap();
        for width in [192, 384, 192] {
            let rendered = session
                .render_svg_output(0, "light", Some(width), false, None)
                .unwrap();
            assert_eq!((rendered.width, rendered.height), (page.width, page.height));
            assert!(rendered.background_diagnostics.is_empty());
            let backgrounds = rendered
                .svg
                .split("data:image/png;base64,")
                .skip(1)
                .map(|image| {
                    let header = base64::engine::general_purpose::STANDARD
                        .decode(&image[..32])
                        .unwrap();
                    u32::from_be_bytes(header[16..20].try_into().unwrap())
                })
                .collect::<Vec<_>>();
            assert_eq!(
                backgrounds,
                vec![width; page.background.pdf_paper.as_ref().unwrap().len()]
            );
        }
        assert_eq!(session.render_pdf(Some(0), "light").unwrap(), original);
    }

    #[test]
    fn svg_reports_preserve_core_diagnostics_and_visible_page_identity() {
        let session = diagnostic_session();
        let active = session.active().unwrap();
        let mut options = sdocx::RenderOptions::default();
        options.color_mode = sdocx::RenderColorMode::Light;
        let expected = sdocx::render_layout_page_svg_with_fonts(
            &active.parsed.document,
            &active.layout,
            0,
            &options,
            &active.fonts,
        )
        .unwrap();
        assert!(!expected.text_diagnostics.is_empty());
        assert!(!expected.object_diagnostics.is_empty());
        assert_eq!(
            expected.geometry_diagnostics,
            [sdocx::GeometryDiagnostic {
                source_offset: None,
                object_uuid: "report geometry".into(),
                kind: sdocx::GeometryDiagnosticKind::UnsupportedShapeTemplate,
            }]
        );
        assert_eq!(expected.source_page_index, 2);
        let page = session
            .render_svg_output(0, "light", None, false, None)
            .unwrap();
        assert_eq!(page, expected);
        assert_eq!(session.render_svg(0, "light").unwrap(), expected.svg);
        let output = crate::render_output::SvgOutput::new(0, page);
        assert_eq!(output.page_index, 0);
        assert_eq!(output.text_diagnostics, expected.text_diagnostics);
        assert_eq!(output.object_diagnostics, expected.object_diagnostics);
        assert_eq!(output.geometry_diagnostics, expected.geometry_diagnostics);
        let value = serde_json::to_value(output).unwrap();
        assert_eq!(value["svg"], expected.svg);
        assert_eq!(value["page_index"], 0);
        assert_eq!(value["source_page_index"], 2);
        assert_eq!(
            value["geometry_diagnostics"],
            serde_json::to_value(expected.geometry_diagnostics).unwrap()
        );
        assert_eq!(
            value["text_diagnostics"],
            serde_json::to_value(expected.text_diagnostics).unwrap()
        );
    }

    #[test]
    fn samsung_page_size_matches_the_sdk_for_one_export_only() {
        let session = DocumentSession::new(include_bytes!(
            "../../sdocx/tests/fixtures/native_body_table.sdocx"
        ))
        .unwrap();
        let active = session.active().unwrap();
        let standard = session.render_pdf_pages(&[0, 0], "auto").unwrap();
        let mut options = sdocx::PdfOptions::new(active.fonts.database());
        options.samsung_page_size = true;
        let expected = sdocx::render_layout_pages_pdf_detailed_with_fonts(
            &active.parsed.document,
            &active.layout,
            &[0, 0],
            &sdocx::RenderOptions::default(),
            &options,
            &active.fonts,
        )
        .unwrap();
        let resized = session
            .render_pdf_pages_samsung_size(&[0, 0], "auto")
            .unwrap();
        assert_eq!(resized, expected.bytes);
        assert_ne!(resized, standard);
        assert_eq!(session.render_pdf_pages(&[0, 0], "auto").unwrap(), standard);
    }

    #[test]
    fn pdf_reports_preserve_core_output_and_repeated_selection_order() {
        let session = diagnostic_session();
        let active = session.active().unwrap();
        let mut options = sdocx::RenderOptions::default();
        options.color_mode = sdocx::RenderColorMode::Light;
        let expected = sdocx::render_layout_pages_pdf_detailed_with_cache(
            &active.parsed.document,
            &active.layout,
            &[2, 0, 2],
            &options,
            &sdocx::PdfOptions::new(active.fonts.database()),
            &active.fonts,
            &mut sdocx::DocumentTextCache::default(),
        )
        .unwrap();
        let output = session
            .render_pdf_output(&[2, 0, 2], "light", PdfProfile::Standard, None)
            .unwrap();
        assert_eq!(output, expected);
        assert_eq!(
            session.render_pdf_pages(&[2, 0, 2], "light").unwrap(),
            expected.bytes
        );
        assert!(
            expected
                .pages
                .iter()
                .all(|page| !page.text_diagnostics.is_empty())
        );
        assert!(
            expected
                .pages
                .iter()
                .all(|page| !page.object_diagnostics.is_empty())
        );
        let output = crate::render_output::PdfOutput::from(output);
        assert_eq!(
            output
                .pages
                .iter()
                .map(|page| page.page_index)
                .collect::<Vec<_>>(),
            [2, 0, 2]
        );
        assert_eq!(
            output
                .pages
                .iter()
                .map(|page| page.source_page_index)
                .collect::<Vec<_>>(),
            [0, 2, 0]
        );
        assert!(
            output
                .pages
                .iter()
                .all(|page| !page.geometry_diagnostics.is_empty())
        );
        assert_eq!(output.pages, expected.pages);
        let value = serde_json::to_value(&output).unwrap();
        assert_eq!(
            value["pages"],
            serde_json::to_value(expected.pages).unwrap()
        );
        assert_eq!(output.bytes, expected.bytes);
    }

    fn diagnostic_session() -> DocumentSession {
        let mut session = body_session("alpha beta gamma", "Unavailable report font");
        let active = session.active.as_mut().unwrap();
        let parsed = &mut active.parsed;
        let mut text = parsed.document.metadata.note_text.take().unwrap();
        text.object_spans.push(sdocx::RichTextObjectSpan {
            object_type: sdocx::ObjectType::Video,
            object_data: Vec::new(),
            content: None,
            text_index_utf16: 0,
            layout_option: sdocx::ObjectSpanLayoutOption::Inline,
            layout_constraint: sdocx::ObjectSpanLayoutConstraint::Normal,
        });
        let fixture = sdocx::parse_bytes(include_bytes!(
            "../../sdocx/tests/fixtures/inspection_integers.sdocx"
        ))
        .unwrap();
        let mut geometry = fixture
            .pages
            .into_iter()
            .flat_map(|page| page.objects)
            .find(|object| {
                matches!(
                    &object.content,
                    sdocx::PageObjectContent::Element(sdocx::PageElement::Shape(_))
                )
            })
            .unwrap();
        geometry.source_offset = None;
        let sdocx::PageObjectContent::Element(sdocx::PageElement::Shape(shape)) =
            &mut geometry.content
        else {
            unreachable!()
        };
        shape.shape_type = 900;
        shape.path_data.clear();
        shape.metadata.uuid = "report geometry".into();
        shape.metadata.visible = true;
        shape.geometry_bbox = sdocx::BoundingBox {
            x_min: 10.0,
            y_min: 10.0,
            x_max: 30.0,
            y_max: 30.0,
        };
        shape.rotation_degrees = 0.0;
        for page in &mut parsed.document.pages {
            page.objects = vec![
                sdocx::PageElement::TextBox(text.clone()).into(),
                geometry.clone(),
            ];
        }
        let mut layout = sdocx::layout_document(&parsed.document);
        layout.pages.swap(0, 2);
        active.layout = layout;
        session
    }

    #[test]
    fn body_preparation_is_isolated_and_invalidated_only_after_successful_font_import() {
        let text = "iiiiiiii iiiiiiii ".repeat(60);
        let mut first = body_session(&text, "Roboto Mono");
        let second = body_session(&text, "Roboto Mono");
        let before = first.render_svg(1, "light").unwrap();
        assert_eq!(second.render_svg(1, "light").unwrap(), before);
        let original_database = first.active().unwrap().fonts.database();
        let warm_references = Arc::strong_count(&original_database);
        assert!(
            first
                .active
                .as_mut()
                .unwrap()
                .add_font(b"invalid font bytes")
                .is_err()
        );
        assert!(Arc::ptr_eq(
            &original_database,
            &first.active().unwrap().fonts.database()
        ));
        assert_eq!(Arc::strong_count(&original_database), warm_references);
        assert_eq!(first.render_svg(1, "light").unwrap(), before);
        first
            .add_pdf_font(include_bytes!(
                "../../sdocx/assets/fonts/RobotoMono-Regular.ttf"
            ))
            .unwrap();
        assert_eq!(Arc::strong_count(&original_database), 1);
        let after = first.render_svg(1, "light").unwrap();
        assert_ne!(after, before);
        assert_embedded_face(
            &after,
            &first
                .active()
                .unwrap()
                .fonts
                .resolve("Roboto Mono", false, false)
                .unwrap(),
        );
        assert_eq!(second.render_svg(1, "light").unwrap(), before);
        let imported_database = first.active().unwrap().fonts.database();
        first.dispose();
        assert_eq!(first.page_count(), 0);
        assert!(first.active.is_none());
        assert_eq!(Arc::strong_count(&imported_database), 1);
        assert_eq!(second.render_svg(1, "light").unwrap(), before);
    }
}
