# Rust vector text support

One Rust measurement and layout engine serves document
Flow, standalone text boxes, supported shape text, table cells and code blocks.
Preview, replay and document PDF export consume that engine with shared font
resources. Chromium preview and vector SVG/PDF exports are the supported target
for this implementation. Full Samsung Notes visual parity is not claimed.

## Layout and transport

| Area | Implemented scope | Evidence and limits |
| --- | --- | --- |
| Fonts and spans | Pinned fonts, caller-provided fonts, local coverage fallback, typed paint/measurement projections and explicit Widget/Drawing span producers, authoritative parsed heading spans, modern composition, selected-face CBDT metadata and native hyperlink gating | Rust font/Unicode regressions, browser embedded-font checks and native NAME/default selection under supplied XML/four pinned faces. Legacy/incomplete composition and suggestion/correction remain unsupported. Device fallback selection and variable fonts remain outside scope. |
| Text layout | Measured glyph advances, Unicode wrapping, paragraph spacing, density-scaled margins, alignment, placed-text gravity and empty-line metrics | Independent font metrics, captured body/code/table origins and native ordinary wrap arithmetic, consumed through retained UTF-16 advances for wholly native-measured ordinary paragraphs. A separate native paragraph-loop capture executes host ICU and wrapping over supplied measured entries. SDK UAX breaks/graphemes/heights, complete Rust/native wrap parity and all standalone native modes remain separate limits. |
| Page text ranges | Saved sections, boundary overlap and a typed measured-line indexing kernel | Twelve native-produced page profiles match 231 boundary queries and 36 scans; another 47 supplied cases pin integer page arithmetic and retained rescans. Page records are supplied; [bounded parsed-body routing](../crates/sdocx/src/render/native_body_pages/tests.rs) preserves native line/source sections. General page-bound/obstacle producers and document repagination remain separate limits. |
| Bidirectional text | Paragraph context retained across wrapping, native paragraph maps for covered cases, inline objects in visual order | Rust and Chromium regressions cover RTL, isolates and object positions; arbitrary device ICU/locale behavior remains unverified. |
| Shapes | Shared measured text within supported native template/path frames and original rotation pivots | Typed-frame, preview/replay and PDF regressions; unsupported shape frames retain saved bounds and report diagnostics. |
| Embedded content | Images, code title/body, bounded dense unmerged/merged table preparation, measured reservations, staged width/height feedback and page exclusions | Five external native-reference checks cover the locked corpus; table captures establish raw-slot cold sizing, frame-owner warm sizing and endpoint-owner bounds. Saved height limits do not cap the traced export layout. Code chrome/minimum geometry matches 18 cold/cleared native cases with supplied child metrics. Live native table/cell geometry and per-line vertical bounds match 18 cold/warm cases and 10 padding cases; Six native Image profiles match cold/warm geometry and a fresh resize plan. Native cache lifetime, parent placement beyond the certified ordinary one-page table, sparse preparation and arbitrary nested composition remain unverified. |
| Table painting | Native perimeter styles, heading/default/owned fills, alpha, axis radii, prepared artwork crops and composited text surfaces | Hash-pinned Model/Drawing style selection, 60 complete cell artwork cases and 78 Composer export-crop cases; SVG/replay/PDF transport tests. Native captures cover 132 per-run clip decisions/transforms, 162 entry/run-bound cases, 22 grouping probes and 230 complete cached-glyph emission cases. Rust line/run vertical bounds match within 0.0001 units. Rust retains a table-wide text clip outside the certified ordinary one-page producer, whose public Rust SVG checks match six native run origins/glyph X positions and two clip rectangles; direct PDF preserves selectable source. Native shaping and admitted pinned Regular metrics are verified separately; 14 actual cell-text producer cases separately connect Model text through native shaping/layout to cached runs and bounds. A certified whole-source paint plan matches 12 cell producer cases, 20 runs and 50 glyphs and feeds SVG/PDF. Eight source-input LTR profiles add 14 runs/33 glyphs; nonrepresentable SVG shaping or world translations retain explicit fallback. Complete cell-loop profiles and per-run clip selection outside those certificates, metrics beyond admitted profiles and device appearance remain unverified. |
| Decorations | Underline, strikethrough, uniform cluster backgrounds, supported object line bands and vector list markers | Native entry/retained-run geometry and caller policies, [SVG/PDF regressions](../crates/sdocx/tests/text_styles.rs); document PDF paints ordinary object backgrounds in standalone/table/code contexts and omits them in Body. Backgrounds changing inside a glyph cluster or lacking safe object positions remain conservative. |
| SVG preview/replay | Typed SVG elements, embedded fonts with private physical-face identities, retained text positions where reproducible, source-preserving text fallback elsewhere | Rust physical-face/usvg/PDF transport and standalone Chromium font identity, with separate preview-image pixel tests; a complex-script fallback can preserve text without reproducing native glyph geometry. |
| Document PDF | Retained selected faces, glyph IDs, full XY origins/advances, scoped clipping/transforms, selectable text and logical tagged reading order | Independent PDF/font-outline tests and real WASM downloads; captured stacked-mark common-baseline transport is verified at sizes 17/50. Broader combining-mark Y parity remains unverified. |
| Synthesized styles | Requested styles retained through fallback; native PDF bold pen of 0.25 points and fixed shear for synthesized italic | Regular-only font tests, independent outlines and DPI checks; canvas emboldening and native measurement/face-selection anomalies remain separate. |

Use `render_document_pdf` for a whole document, or
`render_layout_pages_pdf_with_fonts` for selected layout pages with an explicit
`FontBook`. The latter font book controls both measurement and carrier parsing.
CLI and WASM document PDF exports use this retained path.
`PdfOptions::from_font_book` preserves both the database and native NAME
configuration; default options use the default book. `PdfOptions::new` with a
custom database leaves native configuration absent. Supplied-book exports
override both fields, keeping measurement admission consistent with that book.
CLI exports without explicit font files retain the default book/configuration;
explicit font files build a caller database and use compatibility measurement.

`render_svg_pages_pdf` converts arbitrary or serialized SVG. It has no private
Rust glyph registry and can reshape text. Its output remains a compatibility
route; it does not carry the document exporter’s retained-glyph guarantee.
SVG remains responsible for surrounding vector graphics in both routes.
Generated SVG families identify source font bytes plus collection index.
`svg_font_resolver` pairs those families with existing IDs in the same supplied
usvg database; the CLI and PDF converter use that resolver. Raw SVG PDF
conversion rejects a missing private physical alias. Retained PDF plans keep
their original font bytes even when carrier parsing uses another database.

PDF logical source is recorded through `ActualText` and structure-tree order,
separately from paint order. Readers that ignore those structures may extract
ligatures, bidi runs or embedded objects differently. Selectable text does not
imply universal PDF accessibility conformance.

## Diagnostics and explicit failures

Rendered pages expose text and object diagnostics. Check them when assessing
fidelity; successful parsing or a generated file is not a parity certificate.

| Signal | Meaning |
| --- | --- |
| `MissingGlyphs` / `MeasurementFailure` | Available fonts cannot cover or measure the requested source. |
| `UnsupportedGlyphPositioning` | SVG text cannot reproduce the retained geometry; source is preserved through its fallback. |
| `UnsupportedBackgroundPositioning` | A background cannot be placed safely at retained cluster boundaries or measured object positions. Object failures retain the object's source and owner. |
| `UnsupportedCompositionStyle` / `UnsupportedSuggestionStyle` / `UnsupportedCorrectionStyle` | An appearance-affecting source range contains legacy/incomplete composition or unsupported suggestion/correction style. Diagnostics retain the source range or enclosing object owner. |
| `UnsupportedTextFrame` | A shape lacks a supported native text frame. |
| `UnsupportedContent` / `UnsupportedWidthLimitContext` | Embedded composition or a required runtime width context is unsupported. |
| `InvalidGeometry` / `InvalidBounds` | Geometry is unusable; the relevant adapter rejects it or uses its documented recovery. |

Retained PDF export explicitly fails on variable-font instances, unsupported
bold glyph outlines, invalid embedding/geometry, or effects that bypass its
text hook. It does not silently replace those glyphs with raster text. Arbitrary
object-bounding-box effects can still depend on carrier geometry; their native
equivalence is not established. SVG/browser synthesis and its existing Flow
bold stroke are distinct from the native PDF pen contract.

SVG fallback runs respect synthesis boundaries, including adjacent italic and
plain Arabic spans.

Font names accept native UTF-8 and CESU-8 without changing retained raw span
payloads. Hyperlink action types 1–9 enable native hypertext styling; unknown
types outside that gate do not add link color, underline or an anchor.
Valid modern composition spans resolve typed backgrounds and underline/bold/
italic flags. Preview and replay select nonzero composing ARGB after theme
mapping before ordinary background; retained document PDF selects ordinary
background, matching the traced native consumer distinction. Generic SVG-to-PDF conversion preserves
the supplied SVG's preview background. Supported inline/block objects paint
SVG/replay line bands. Document PDF paints their ordinary backgrounds in Frame
contexts (standalone/table/code), while Body omits them according to its native
caller policy. Valid composing tags on supported objects have no unsupported-style
diagnostic. Legacy/incomplete composition and
suggestion/correction appearance remain unsupported. Typed suggestion metadata
decoding does not implement its special decoration. Saving a changed in-memory span requires support for its binary encoding.

Body/capture/table text uses Widget span rules; placed/code text uses Drawing
rules, independently of flow versus placed geometry. Only Widget excludes
ordinary/composing backgrounds from validated object slots; composing tags
remain unguarded in both producers. Parsed heading size/bold spans remain
authoritative, Heading 3 fallback is 15, and rendering does not synthesize the
native Model's editing spans from paragraph metadata alone.

Ordinary measurement identity retains resolved f32 size, native-theme-mapped
foreground ARGB, nullable font name and supported bold/italic bits, separately
from display color and decorations. Rust regressions match 89 supported native
predicate cases and independently verify kerned versus separate `AV` advances.
The 291-case native kernel capture
does not include full shaping, font selection or heading-style producers.
Six identity cases across five text contexts separately verify glyph advances,
retained PDF origins/colors, midpoint-width wrapping and stored selectable source.
Retained PDF paint groups preserve different link/plain colors within one
measured run and logical text block.

Available typed `NativeDrawSpan` identity also participates in retained PDF
grouping. It preserves full foreground ARGB before link paint, separate mapped
backgrounds, nullable font names, source style/underline fields and producer
flags. Measurement derives from the same projection. Active unsupported
correction, malformed recognized payloads and incompatible font-metric recovery
leave identity unavailable; their adjacent shaped clusters do not coalesce.
The [projection tests](../crates/sdocx/src/render/text/native_identity.rs)
classify all 70 native fixture pairs, including 59 complete field/equality
comparisons and explicit unavailable/control cases. Retained-run tests preserve
shared shaping, glyph positions and exact logical source across supported
identity boundaries; they do not subdivide a single shaped source cluster.
The [cached-entry kernel](../crates/sdocx/src/render/text/native_runs.rs) matches
324 supplied snapshot cases and 624 native output records with exact f32
geometry. Those snapshot tests use opaque payload references rather than font
glyph IDs. Compatibility painting uses the boundary predicate with known span
fields, retaining measured-run and paint checks when full identity is
unavailable. The whole-source certificate
separately supplies dense entry, registered-font and cache fields to the complete
emitter, and compares actual run ranges/maps, glyph IDs, geometry and paint.
The comparisons cover kinds 0/3 and 56 published kind-5 object records,
including nonempty false-drawable/null-font cases. Twenty-six glyphless
precondition controls remain separate from valid emitted records.
Typed source ranges carry consistent character/UTF-8/UTF-16 boundaries from
Rust shaping through retained glyphs. The registry validates all three against
the block text before PDF transport. Within the certificate, comparisons prove
native run UTF-16 source ranges and paragraph maps and actual glyph-ID mapping;
they do not compare every per-glyph source-owner value. Outside it, checked
Rust source transport alone does not establish native ownership or glyph mapping.
Local vertical line bands use native f32 operation order and match all 162
entry/run-bound and 230 cached-run cases exactly. Frame origins are added
separately in f64. The certified cell plan covers its bounded native horizontal
grouping and exact representable world translation; broader world composition
and compatibility ownership/adjacency remain unverified.

## Known limits

- Dense merged tables use frame-owner sizing and native visibility. Sparse or
  invalid grids retain saved-frame painting with `UnsupportedContent`. Rotated
  or nested preparation and general split-page layout remain unverified.
- The measured-table text clip remains conservative outside the certified
  ordinary one-page case. Native per-run clipping requires specific source
  bounds, body style, font metrics, geometry and transforms. Border paths alone
  do not establish screen coverage or clipping on a device.
- Paragraph shaping and font selection have bounded admission. Text outside
  the supported source, font and context uses compatibility shaping with
  diagnostics. Device fallback order, variable fonts and drawable emoji remain
  outside the measured native profile.
- SVG and retained PDF use different carriers. A supported literal source
  range or selectable glyph in one reader does not establish pixel parity or
  accessible reading order in all readers.

## Preparation and diagnostic contracts

Full-source reflow recognizes unchanged recovered geometry, including retained
NaN values; source edits invalidate that identity. Captures preserve native
zero-length font-span intervals. Empty list markers use caret formatting for
their font size and reserved width. Native CopyText interval revision is a
separate operation.

SVG embeds the selected TTC/OTC face used for measurement under its physical
alias; logical source and diagnostic names remain unchanged. CLI exports report
text and object diagnostics for the selected pages. Ordered diagnostics use
indexed deduplication and retain source attribution; font validation includes
metrics contributing to inline-object leading.
Native-support warnings follow painted source visibility. Compatibility runs
retain style/font/shaping/budget/tab reasons; unmeasured fallback lines retain
local source intersections, and wrapping-policy reasons belong to affected
lines. Export excludes all six aggregate native-support warning kinds from
preparation replay while complete producer diagnostics remain available.
Prepared table/code warnings therefore follow visible child source rather
than only the outer object scope.

Document exports and browser sessions reuse compatible body plans across
pages. Cache identity includes the immutable native NAME configuration and
native font registry instance as well as database/source/layout identity;
changing that configuration or registry invalidates plans even when the
database is shared. Style boundary resolution avoids repeated full-span scans,
and fallback lines reuse paragraph bidi contexts.

## Regression evidence

- [Source identity](../crates/sdocx/tests/source_identity_review.rs) and
  [capture intervals](../crates/sdocx/tests/layout_review_regressions.rs) cover
  recovered geometry, source edits and caret formatting.
- [Body preparation](../crates/sdocx/tests/body_preparation_review.rs) and
  [geometry diagnostics](../crates/sdocx/tests/text_geometry_review_regressions.rs)
  cover compatible plan reuse and source attribution.
- [Collection-font SVG](../crates/sdocx/tests/font_collection_svg.rs) and
  [Chromium selected-face checks](../web/tests/e2e/font-collection.spec.ts)
  compare the embedded face with the face used for Rust measurement.
- [Physical-face SVG/PDF](../crates/sdocx/tests/svg_face_identity.rs) compares
  selected Regular/Bold outlines under synthetic styling; [missing-alias controls](../crates/sdocx/src/pdf/font_identity_tests.rs)
  distinguish raw SVG failure from retained face preservation.
  [Standalone Chromium identity](../web/tests/e2e/svg-face-identity.spec.ts)
  observes the actual Regular/Bold PostScript faces under CSS weight 700;
  this does not establish inline SVG in the application DOM.
- [Retained PDF glyphs](../crates/sdocx/tests/pdf_retained_glyphs.rs),
  [text styles](../crates/sdocx/tests/text_styles.rs) and
  [shape text frames](../crates/sdocx/tests/shape_text_frame.rs) cover shared
  layout, synthesis, selectable source and vector transport.
- [Embedded layout regressions](../crates/sdocx/tests/embedded_text_layout.rs)
  check dense merged preparation, saved fallbacks, code panels, themes,
  selectable text and vector transport. [Paged table regressions](../crates/sdocx/tests/prepared_tables.rs)
  compare merged owner placement with an unmerged projection at identical saved
  bounds. These transport checks do not establish device appearance parity.
