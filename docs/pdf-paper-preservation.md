# PDF paper preservation constraints

Preserving PDF-backed paper includes its original vector paths, text operators,
font resources and placement. A source PDF can also contain images; keeping
those original resources does not introduce new rasterization.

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

## Current Rust boundaries

The [page decoder](../crates/sdocx/src/decode/page.rs) retains all ordered signed records
and version-dependent rectangles in `PageBackground.pdf_paper`, independently of
raw `template_type`. `PageTemplateSource::CustomPdf` remains a first-record
compatibility summary. Document metadata retains modern manifest bindings and
uncompressed `media/` source bytes, including opaque PDFs. Source resolution does
not open a PDF or certify its indices. Structural offsets require matching original
page bytes, retained by opt-in detailed parsing or supplied separately.

`PageBackground` participates in
[trailing compatibility-page equality](../crates/sdocx/src/layout.rs). Complete
saved paper identity therefore affects visible-page selection, not just paint.
Its existing equality is exact; older floating rectangle encodings also have
bit-level identity and invalid-value concerns. The native loader's filtering of
bad bindings is distinct from preserving original saved records for inspection.

Layout pages clone the page model, while document resources are separate.
Resource references carry placement identity without copying the PDF bytes into
every page. Replay's background request uses the same Rust page renderer after
removing strokes; there is no separate JavaScript placement implementation.
The body-text preparation cache is not a paper-rendering cache. A source asset
index alone does not identify immutable bytes when public document assets can
be replaced.

Ordinary PDF export consumes an SVG carrier plus retained Rust text operations.
The bounded continuous-paper route instead renders canvas-free note scenes and
grafts them over preserved source pages; see the supported class and remaining
gaps in [rendering support](rendering-support.md). Source resources stay separate
from the `FontBook` used to measure note text. SVG previews still report omitted
paper through `UnsupportedPageTemplate`; unsupported PDF cases fail explicitly.

## Source placement and export limits

The continuous-paper route admits contiguous, top-aligned, full-width integer
paper records. It preserves supported source CropBox origins and quarter-turn
rotations. The source UserUnit must be one. When several source PDFs contribute
pages, each catalog must contain only its page tree. Repeated indices and page
reordering are allowed. Unsupported document-level structure or unsupported
body and ink geometry can make the export fail.

Imported pages retain their physical boxes. Continuation pages use the native
600-point width and integer-truncated height. The
`PdfOptions::pdf_paper_fixed_axis_size` option normalizes saved page and stroke
geometry. Original PDF boxes and body coordinates remain in their respective
coordinate systems. The [admission checks](../crates/sdocx/src/pdf/paper/admission.rs)
determine eligibility. The [paper planner](../crates/sdocx/src/pdf/paper/plan.rs)
maps accepted records to output pages.

SVG lacks a general representation for imported PDF text, shading and page
resources. Source PDFs are preserved by the document PDF route. SVG previews
report omitted paper through the template diagnostic.
