# Imported PDF paper

An imported note stores PDF pages as background placements. The CLI and
browser draw each PDF page with Hayro for preview, SVG and PNG. Document PDF
export keeps the original PDF drawing commands, text and images on compatible
sheets. When a page-list placement needs a raster background, the exporter
still draws the note objects separately. Both routes use the saved note coordinates.

## Recovered contracts and codebase consequences

| Recovered behavior | Consequence for the Rust codebase |
| --- | --- |
| A continuous note can contain twenty ordered source-PDF placements on one physical page. | A first-page index is an incomplete background model. Physical note pages, source PDF pages and output pages have separate identities. |
| `HasPDF(int)` searches media bindings; each record also stores a separate signed source-page index. | Resource IDs and source-page indices cannot share an interpretation. Raw values and resolved asset positions are different domains. |
| The media manifest supplies authoritative bindings; filenames, content hashes and runtime paths have separate roles. | PDF resources have the same binding boundary as images. Reconstructing identity from a filename prefix loses that contract. |
| Saved presence, an empty list, template type, file availability and successful PDF opening are separate states. | Retention, resource resolution and rendering admission need separate results. PDF presence does not establish a usable page. |
| Destination rectangles are note-space geometry; source size comes from inherited PDF boxes and rotation. | Stored placement must survive independently of PDF interpretation. Source box handling belongs to the PDF library. |
| Preview, list export and continuous export have different selection and scaling paths. | Preview bitmap behavior does not define vector-export geometry or output-page topology. |
| Native Standard export imports source PDF pages before painting note overlays. | Source content can remain in its PDF resource graph instead of being reshaped through the note's SVG text pipeline. |

## Saved pages and visible pages

The [decoder](../crates/sdocx/src/decode/page.rs) retains the ordered
[bit-8 records](file-format.md) in `PageBackground.pdf_paper`. The
`CustomPdf` template summarizes the first record. The separate template
type can be absent. The renderer resolves each signed media ID through the
manifest and uses the record's zero-based PDF page index. The document owns
the source bytes once, even if several sheets reference the same file.

The [layout](../crates/sdocx/src/layout.rs) keeps the stored records available
for inspection. The page-list calibration has five stored pages and four
visible sheets. Its last page is empty and resets to the document's default
size and paper after a full-page PDF. The layout checks the saved flow height,
padding, width, background and absence of visible body content before hiding
that sheet. A body consisting of line feeds can qualify when the saved
sections on the earlier sheets cover every character in order and the
formatting adds no visible content. The ordinary trailing-page rule still
compares saved backgrounds exactly, including the original bits of legacy
floating-point rectangles.

## Preview, replay and image export

The Rust feature `render` includes the [Hayro renderer](../crates/sdocx/src/render/pdf_background/raster.rs).
The CLI and WASM packages enable it through `pdf`. Each valid record
produces one embedded PNG at the saved rectangle, in record order. Hayro
applies the effective crop and page rotation. The SVG renderer draws ink,
text and objects above the paper. The debugger uses the same background for
replay. The PDF image retains its colors under the viewer's dark theme by
default. **Invert PDF paper** sets `RenderOptions::invert_pdf_paper` for
previews and replay. It inverts the PDF pixels and adjusts neutral ink for
contrast on sheets where PDF paper was painted. Colored ink, ordinary
sheets, library thumbnails and downloads keep their original appearance.

`RenderOptions::pdf_background_width` sets the target width across the whole
note page in pixels. The default is one pixel per note unit. A raster has a
4,096-pixel edge limit. Placements on a single note page share an 8,388,608-pixel
budget. These limits govern output resolution. PDF parsing and decoded source
assets can require additional memory.

`DocumentTextCache` keeps one parsed PDF and a 16 MiB cache of at most 40
PNG regions, including at most eight whole pages. The cache key includes
the source bytes, PDF page index, full resolution, pixel origin, region
size and inversion setting. `clear()` releases both paper and text data.

For high zoom, `DocumentTextCache::prepare_pdf_preview` prepares the vector
scene with a whole-sheet image under the ink. `PdfPagePreview::render` takes
a `PdfViewport` in output pixels. The [tile planner](../crates/sdocx/src/render/pdf_background/tiles.rs)
intersects that viewport with each placement. Hayro paints directly into
512-pixel tiles with one pixel of overlap at each interior edge. Tiles use
the same crop, rotation, placement and cache code as full SVG images. Each
placement's tiles follow its base image in the SVG, so later backgrounds
and all note objects still paint over it.

Each refresh has a separate 8,388,608-pixel limit and up to 32 tiles. The
planner reduces resolution to fit that budget. If more than 32 placements
intersect the viewport, the whole-sheet images remain visible. The browser
worker keeps one prepared scene and reuses its ink across pans. The viewer
releases offscreen preview URLs. Downloads do not include viewport tiles.

Missing or ambiguous bindings, an external source such as `-1000`, unreadable
PDFs, invalid page indices and unusable rectangles leave their placements
empty. `BackgroundDiagnostic::PdfPaperOmitted` counts those placements. Other
valid placements and the note objects still draw.

## Document PDF export

The `pdf` feature adds source-preserving export. Use
`render_document_pdf` or the layout PDF APIs for this route. Converting an
already rendered SVG to PDF retains its embedded raster. That conversion
rejects pages with omitted-paper diagnostics.

[Page-list export](../crates/sdocx/src/pdf/paper/page_list.rs) preserves one
modern integer placement covering each imported sheet. The width-scaled
source height must match the note height to within one note unit. Ordinary
pages can appear between imports. Selections can repeat or reorder pages,
and reports retain the original visible indices. The exporter draws each
imported sheet's objects on a transparent page, then places that overlay
in the source CropBox using the inverse of the page's display transform.
The original MediaBox, CropBox and quarter-turn rotation survive.
Preserved sheets keep their original physical size.

Ordinary page-list sheets use the selected DPI, which defaults to 96.
To match Samsung Notes, use `--pdf-samsung-size` in the CLI or set
`PdfOptions.samsung_page_size` to `true` in Rust. In JavaScript, call
`session.render_pdf_pages_samsung_size(Uint32Array.of(0), "auto")` on a
`DocumentSession` to export the first page at Samsung’s size.

Each ordinary sheet is then 600 points wide. The exporter truncates
`600 × height / width` to whole points and scales both axes of the content
by `600 / width`. This keeps the drawing proportional on portrait and
landscape pages, including repeated pages in a mixed selection.

The CLI accepts either `--pdf-dpi` or `--pdf-samsung-size`. In Rust,
`PdfOptions.dpi` still sets the size of rasterized imports. The Samsung
sizing option leaves continuous canvases and standalone SVG exports unchanged.

Insets, multiple placements, legacy rectangles, mismatched aspect ratios
and non-unit PDF coordinates use the same Hayro images as SVG export. The
output sheet uses the note dimensions at the requested DPI. Vector paths and
textured strokes stay separate from the paper. Text in the rasterized
background loses selection and search.
The detailed PDF APIs return `BackgroundDiagnostic::PdfPaperRasterized`
on each affected sheet, including repeated selections. The CLI and download
dialog identify those sheets.

Before copying a source PDF, the exporter checks its catalog and the links
on the preserved pages. An inline catalog `/Info` dictionary containing only
a `/Producer` string can be copied safely. A destination must have a
preserved output page. When a page appears more than once, its first
preserved copy is the target.
If a link has no target or the catalog cannot be copied safely, all selected
backgrounds from that PDF use raster images. The images retain the printed
appearance and lose interactive links.

PDFs with page-tree-only catalogs can share an output document. A PDF with
global catalog settings needs its own catalog. When these requirements
conflict, page-list export preserves the compatible group with the most
selected sheets and rasterizes the other backgrounds. The limit of 10,000
output sheets applies to selections containing PDF paper, including repeats.

The [continuous canvas route](../crates/sdocx/src/pdf/paper/plan.rs) handles
contiguous, top-aligned, full-width integer records on a single portrait
canvas. It can split a canvas across multiple physical pages. Continuations
use a 600-point width and integer-truncated height. The optional
`PdfOptions::pdf_paper_fixed_axis_size` normalizes continuous page and stroke
geometry. Page-list sheets require their stored width.

Both routes require [authoritative bindings and readable source pages](../crates/sdocx/src/pdf/paper/admission.rs).
Export fails if a placement is missing, unusable or conflicts with another
background setting. Continuous canvases still require a supported page
plan, unit scale and compatible catalogs. The output is a standard PDF
without Samsung's editable Notes-compatible payload.

## Calibration

The [browser tests](../web/tests/e2e/pdf-import.spec.ts) use the
[PDF import fixtures](https://huggingface.co/datasets/twangodev/sdocx-compatibility/tree/main/pdf-import).
The four sheets cover portrait, landscape, 90° rotation and an offset crop.
The tests compare printed color samples, 20 pen dots and four handwritten
numbers against Samsung's exports. They also check the preserved source
content streams and page boxes, ordered selection, zoom and 2× PNG downloads.
These measurements cover this sample. They do not establish identical
rendering across PDF readers or Samsung Notes versions.
