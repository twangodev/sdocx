# Rendering support

This document maps the Rust SDK's saved-document rendering surface. It separates
structural inspection, semantic decoding, drawing, and evidence of Samsung
behavior. It is not a claim of complete Samsung Notes compatibility.

“Implemented” means a Rust route exists for the stated scope. “Approximate” means
the route preserves content with geometry or appearance that does not reproduce
the native feature. Native evidence may establish a serialized field, an isolated
arithmetic kernel, a bounded producer, or a real-document comparison; these are
different guarantees. Successful parsing and an empty diagnostic report do not
certify visual parity. The supported targets are Chromium preview, SVG and
PDF. Bounded Fountain V14/V16 witnesses also render in Firefox.

## Object types and locations

The [object identifiers](../crates/sdocx/src/model/page.rs) and
[physical page decoder](../crates/sdocx/src/decode/page.rs) define the first boundary.
Every stored object retains its declared type, payload location and child
structure through [storage](../crates/sdocx/src/decode/storage.rs). Borrowing its original
payload requires the original uncompressed page bytes. Retention does not imply
that the object has semantic content or a renderer.

| Native ID | Object | Semantic decoding or inspection | Rendering |
| --- | --- | --- | --- |
| 0 | None | Stored/common metadata | No dedicated renderer |
| 1 | Stroke | Sample channels, properties and pen resources | Page vectors and bounded texture images for supported strokes, with generic fallback |
| 2 | TextBox | Rich text, styles, paragraphs and object spans | Page text and supported embedded content |
| 3 | Image | Geometry, media references, supported crop fields and fill-effect transparency | Page and text-flow images with quantized fill alpha; bounded page-image nine-patch geometry; native PNG decode/draw and crop-edge clamp controls verified; partial-source alpha rounding and other effects remain partial |
| 4 | Container | Common metadata and ordered children | Nested page objects; supported parent visibility and root selection |
| 7 | Shape | Geometry, styles, saved paths, controls and embedded text | Supported page templates/paths, solid paint and bounded linear/radial fill/outline gradients; partial styling |
| 8 | Line | Geometry, styles, controls and saved paths | Straight lines and supported paths; bounded linear/radial outlines, including descending two-stop linear gradients with partial alpha and radial endpoint projection using the first ten distinct attached stops; partial styling/routing |
| 9 | DeprecatedDummyStroke | Stored/common metadata | No dedicated renderer |
| 10 | Voice | Stored/common metadata; own attachment/source contract is distinct from typed note VoiceData | No voice-object renderer |
| 11 | Formula | Bounded expressions, result/image rectangles, media ID, strokes and label graphs | PNG placement with resolved native bounds; source/answer ink fallback for absent or corrupt images; other image formats unsupported |
| 12 | DeprecatedTable | Stored/common metadata | No dedicated renderer |
| 13 | Web | Stored/common metadata | No dedicated renderer |
| 14 | Painting | Stored/common metadata | No dedicated renderer |
| 15 | StrokeDevelopmentVersion | Stored/common metadata | Not routed through the type-1 stroke renderer |
| 16 | Video | Stored/common metadata; source/thumbnail binding contract, without a typed Video projection | No dedicated renderer |
| 17 | Link | Stored/common metadata; separate rich-text hyperlink spans exist | No link-object renderer |
| 18 | StrokeBrush | Stored/common metadata | Not routed through the type-1 stroke renderer |
| 19 | Unknown | Explicit Samsung unknown marker | No dedicated renderer |
| 20 | Plot | Bounded plot/graph expressions, colors, styles and visibility | Inspection only; no graph evaluation or plotting |
| 21 | Math | Bounded formula envelopes, margins and connected plot UUIDs | Inspection only; no automatic child-formula drawing |
| 22 | Table | Typed table when embedded in rich text | Text-flow span only; no physical page-object renderer |
| 23 | CodeBlock | Typed title/body when embedded in rich text | Text-flow span only; no physical page-object renderer |
| 24 | AttachedFile | Stored/common metadata, including common attachment reference | No attachment-card renderer |
| 100 | StrokeGroup | Stored/common metadata and children | No group renderer; supported children can be traversed separately |
| Other IDs | Future/unrecognized objects | Stored structure and unknown-type diagnostics | No own renderer; supported children can be traversed separately |

Rich-text routing is separate: [initial table/code decoding](../crates/sdocx/src/decode/note.rs),
[image resolution](../crates/sdocx/src/decode/image.rs), and
[embedded rendering](../crates/sdocx/src/render/object_drawing.rs) support only image, table and
code content. A table inside a text box therefore differs from a physical
type-22 page record. Flattened supported children under an unsupported parent
do not establish that parent's transform or composition semantics.

Page and text-embedded images with an ordinary image fill can use nine-patch cuts when the source
and destination patches are positive and in bounds. The saved reference width
and page width determine native f32 cut positions in the source-sized processed
bitmap; an active crop takes precedence. The vector reconstruction approximates
that intermediate bitmap. Transformed fills, original/border metadata, and degenerate or out-of-bounds
patches retain the existing fallback. Active nine-patch records retain an unsupported
diagnostic. Interpolation and seam differences remain.

## Ink

Sample coordinates, pressure, timestamps and optional tilt/orientation are
decoded and retained. A retained channel is not necessarily used by a pen's
drawing route. The [pen registry](../crates/sdocx/src/ink.rs) identifies names and
libraries, not a renderer for every registered pen.

Of the 44 names in the pinned APK registry, 15 have a dedicated page renderer
enabled by default for at least one saved profile. Another 9 require explicit
profiles, 5 bundled names use only generic strokes, 11 refer to unbundled plugins,
and 4 are editing or transient tools whose persistent paint is unknown.

The [handwriting worksheet](https://huggingface.co/datasets/twangodev/sdocx-compatibility/tree/main/tool-calibration)
pairs two saved pages with Samsung Notes’ PDF export. The calibration compares
stamp positions and replay boundaries with ARM64 routines from Samsung Notes
4.4.48.15. It checks the Pencil and Calligraphy brush textures against the APK
and the finished ink against the PDF's separate opacity masks. The worksheet
covers one size and color for each of those two tools. Appearance on other
display profiles, GPUs and PDF readers can differ.

Full-page document PDF export groups supported strokes into transparent images
at one pixel per page unit. Each image uses the rounded outer bounds of its
batch, including any margin around the visible marks. Base ink, top-layer
highlights and masking tape stay separate. Artwork that needs its own renderer
ends the current batch so text, images and ink keep their saved order. A stale
bounding box, unknown profile, page slice or exhausted work budget uses the
existing per-stroke renderer. SVG preview and replay keep separate strokes.

The PDF profiles cover InkPen2 V9, FountainPen AS18/V16, ObliquePen V4,
Pencil2 V15, BrushPen V10, Marker3 V5, Marker4 V8 and TapePen V1 under the
conditions below. Base ink uses the whole layer's projection even when a
stroke fits inside a small buffer. Rounding a position in the smaller frame
can pick a neighboring texel. The 1/256-pixel vertex grid, edge gradients
over 2 × 2 pixels and color rounding are estimates from exported masks.
The explicit host canvas APIs keep their own sampling and blending rules.

### Outlines mixed with handwriting

The base layer also accepts saved straight lines and unfilled polygons and
ellipses. These need a simple opaque stroke wider than one page unit, an
unrotated path and no visible text. The renderer builds the outline in page
coordinates, then draws it into a local mask and samples it at the saved
fractional position. Ellipses use smooth quadratic segments, including the
short line that closes a nearly complete turn. Other shapes, hairlines,
arrows, custom pens and unsupported joins retain the vector path and its
diagnostics. SVG and replay keep the shapes as vectors.

The [mixed calibration note](https://huggingface.co/datasets/twangodev/sdocx-compatibility/blob/main/shapes-and-dot-calibration.sdocx)
contains six outlines among 77 Fountain pen strokes. The Samsung and SDK
PDFs both contain a 933 × 778 ink mask at the same position in note
coordinates. Each alpha value differs by at most 2 out of 255 before a PDF
reader scales the mask or blends it with the paper. Readers can round the
edges to different pixels at some zoom levels when the physical sheet sizes
differ. The default 96 DPI export measures 1386 × 1959.75 points. The
[Samsung page size option](pdf-paper-preservation.md) matches the original
600 × 848 points and uses the same ink image.

### Saved tool profiles

| Pen family | Saved-page drawing and fallback |
| --- | --- |
| Ballpoint and ink | DefaultPen and InkPen V1 have bounded default routes. Saved InkPen2 V9 stylus strokes with millisecond timestamps use the saved diameter. Variable strokes can taper with writing speed using a 1080-unit display reference. Both width modes support dashes and dots. Fixed-width shapes keep short moves below the saved tolerance. Explicit InkPen2 V9 profiles run first and require the millisecond timestamp flag to be clear. InkPen V4 and StraightInkPen2 need a display profile. InkPen2 V1 also needs an output scale or grid. |
| Fountain and Montblanc | Fountain V14 and saved AS18/V16 have bounded default routes. V17 rainbow is experimental. Montblanc uses generic drawing by default; its explicit 1× and 2× profiles require a supported fresh drawable at the selected output scale. Replay and sliced output fall back. |
| Pencil and crayon | Saved Pencil2 V15 anchors the grain at the first point and applies saved alpha through the pressure curve. Fixed and variable opacity, dashes and dots use the saved movement tolerance and line settings. Pencil2 V14 retains its separate canvas API. Pencil, Crayon2 and Pencil3 V3 need explicit profiles. ColoredPencil uses generic page strokes. |
| Highlighters | Marker2, Marker3 V5 and Marker4 V7/V8 have bounded routes. The PDF batch uses a round tip for Marker3 and the rounded chisel mask for Marker4. Within a stroke, the strongest stamp determines coverage. Separate strokes can darken an overlap. StraightHighlighter selects Marker4. StraightMarker can select Marker3 V5. Legacy Marker geometry needs a display profile. |
| Textured brushes | AirBrushPen, Brush and ChineseBrush need explicit profiles. Saved BrushPen V10 uses a 1920 × 1080 motion profile, seven tip masks and grain anchored at the first point. Missing tilt or orientation channels default to zero. Fixed width centers the tip on the path and freezes the final step on the tail. The fixed opacity flag alone has no effect. Preview and replay use the captured host derivatives. The PDF profile shares a slope across each 2 × 2 pixel group. The actual device dimensions are unknown. |
| Calligraphic nibs | MontblancCalligraphyPen V1 and Oblique V1/V4 have bounded default routes. The Oblique V4 PDF batch interpolates coverage across nib triangles. The vector fallback above 16,384 triangles uses the 50% coverage contour, then generic drawing if the path exceeds 8 MiB. Oblique V2/V3 and unsupported settings use generic strokes. |
| Other paint and effects | MagicPen V1 has a bounded route. Supported TapePen V1 strokes use an upright elliptical tip in PDF batches and patterned SVG output. The PDF batch adds an offset shadow to solid tape and to untinted pattern 1 at scale 4. Solid tape in preview and replay requires horizontal strips with flat ends. Other solid strokes fall back to generic drawing. Other patterns, WaterColorBrush, OilBrush3, Smudge and Beautify use generic drawing. Separate WaterColor canvas and TapePen pattern APIs remain available. |
| Editing tools and plugins | The worksheet's area eraser example stores surviving FountainPen fragments. Rendering uses those fragments directly. Separate persistent paint for Eraser, SelectPen, SelectPen2 and LaserPen remains unverified. Several effect families require plugins absent from the registry sample. |

An explicit host raster profile describes particular inputs and drawing state.
Matching a sampled geometry or isolated RGBA frame does not establish overall
Samsung Notes or device appearance. For the accepted profiles and required
arguments, see the [SDK rendering options](../crates/sdocx/src/render/options.rs)
and the [ink canvas](../crates/sdocx/src/ink_raster.rs).

## Text and embedded layout

The detailed [text support table](text-vector-support.md) owns the admission
rules and native capture boundaries. These rows summarize it rather than
extending its guarantees.

| Feature | Rust rendering | Evidence and remaining limits |
| --- | --- | --- |
| Body, standalone and supported shape text | Shared measurement/layout; density, margins, gravity, wrapping and paragraph spacing | Selected native origins/wrap kernels verified; all standalone modes and complete native layout are not established. |
| Text fit and overflow | Saved text retained; no typed auto-fit/ellipsis projection | Present auto-fit/ellipsis fields produce extension diagnostics. Native dots/cached cutoff and separate triangle cues are derived output; full fitting and Free/Path semantics remain unverified. |
| Fonts and Unicode | Pinned/caller fonts, coverage fallback including indivisible CJK graphemes across supplied faces, bidi and embedded physical-face identities; supplied SVG-table color glyphs preserve vector paint and source text in PDF | Plain/gzip SVG, currentColor and square/non-square viewport transport have Rust regressions and paired MuPDF checks. Native production measurement has bounded pinned-Regular admission; bundled CJK/emoji coverage, device fallback order and variable-font instances remain incomplete or unverified. |
| Flow italics | Native-name-selected Regular face with synthetic shear; generic fallback when native name resolution is unavailable | Native style captures and one paired export verify the face policy; PDF and eligible SVG text use native −0.25 shear. Positioned mixed-style fragments preserve source order and neighboring positions. Eligible non-bold combining clusters use per-glyph SVG outlines with independent origins and retained source text; unsupported mixed positioning, fonts and styles retain fallback. Rust geometry/tagging and transformed-clip tests cover transport; complete font/device parity remains unverified. |
| Complex shaping and emoji | Source-preserving SVG fallback; retained PDF glyph geometry where available | SVG cannot reproduce every retained cluster; drawable kind-4 states and native emoji resource production remain unsupported. |
| Spans, headings, lists and links | Supported styles, underline/strike/background bands, vector list markers including empty bullet paragraphs, and gated SVG hyperlinks | Native conversion confirms empty-bullet visibility; Mobile controls distinguish body/cell sizing and large-font growth. Complete marker appearance remains unverified. Intra-cluster background changes and unsafe object positions are conservative; PDF hyperlink annotations are absent. |
| Composition/suggestion/correction styles | Supported modern composition appearance; ordinary text preserved elsewhere | Legacy/incomplete composition and special suggestion/correction appearance produce diagnostics. |
| Tables | Dense unmerged/merged preparation, vector fills/borders/artwork and measured content | Sparse/invalid grids use diagnosed fallback; rotated/nested preparation and general split-page composition remain incomplete or unverified. |
| Table text clipping | Conservative table-wide scope; native per-run clipping in certified ordinary one-page contexts | Certification is bounded by source, font metrics, geometry and transforms; arbitrary cell-loop/per-run parity is not established. |
| Code blocks | Shared title/body layout, panels, chrome/minimum geometry and continuation handling | Captured supplied-metric geometry is verified separately from complete native split-page composition. |
| Pagination | Saved inspection sections, full-source fallback reflow, single-page continuous bodies and bounded native page-range routing | SVG, replay and PDF use the full body when its inspection node is source-owned; quiz’s image at UTF-16 112 is retained. Inspection data still selects 0..36. General native repagination, obstacle production and page-bound construction remain outside the verified route. |

## Graphics, paper and composition

| Feature | Rust rendering | Evidence and remaining limits |
| --- | --- | --- |
| Shapes and lines | Solid-filled Arcs with a simple solid-color outline of positive finite width and a supported named dash use a center-closed fill and separate open stroke when reconstructed geometry exactly matches the saved outline; native Drawing recordings cover default controls and moved controls cover bounded oblique, seam and off-ellipse cases, dashed outlines cover all seven named dash types, and cap and join controls cover the supported cap and join values and two dashed combinations. Positive finite widths and solid outline colors beyond the captured cases are extrapolated; nonmatching cases fall back. Native pixels, device and native PDF parity remain unverified. Basic templates, saved move/line/quadratic/cubic/close and bounded Arc/Oval paths (Model normalization for shapes, Drawing semantics for lines), rotation, solid fills/outlines and embedded text; bounded type-7 linear/radial fill/outline gradients and simple type-8 linear/radial outlines with bounded linear and radial line-paint metadata rotation; named positive-width dashes and bounded straight-line arrowheads | Native helper/load captures verify admitted path geometry separately from paired appearance. Gradients require admitted common frames and consumed stops. Rotatable linear/radial line paint follows metadata rotation without transforming saved body geometry; radial V4 pins the off-center center/radius and cache, with its native 0°/30° pair changing RGB while alpha stays fixed; descending two-stop cache steps preserve partial-alpha stop colors, with four synthetic `.75`/`.5` controls confirming the same 128/128 split across alpha/RGB variants, plus native bucket-zero and off-grid controls. Paired synthetic 0°/30° captures verify geometry and visible paint change; SVG/PDF sampling residuals remain. Two-stop type-8 radial-line cache steps preserve captured stop alpha and RGB, including cache bucket 0, zero-alpha and nonprimary controls. Synthetic source-grid SVG matches V35–V37 and opaque V41 exactly, and V38/V42 within 1 LSB; vector PDFs retain measured MuPDF color residuals. The corpus still has no saved-gradient witness. Rectangular/other gradients, other type-8 styles and saved radial-gradient appearance, image fills, specialized templates, connectors, pen simulation and compound styles remain incomplete. Arrowheads require simple solid-color straight lines with admitted coordinates, widths, lengths and separate cleanup regions; curved/short/overlapping contexts remain diagnosed. Style inputs and SDK vector transport are checked separately from paired appearance coverage. See outline styles, arrow admission, paint admission and shape/line findings. |
| Images | Media resolution, placement, rotation, original-placement cropping and in-bounds source-pixel crop geometry; exact source-pixel crop for simple unrotated RGB8/RGBA8 PNGs, preserving sBIT/sRGB metadata and using displayed bounds even when original placement is stored; field 17 original bounds use native integer conversion | Empty and inverted crop rectangles use the native inactive-crop path. The native nonuniform-alpha upscale control confirms crop-edge-clamped sampling; exact source-row copying improves the paired crop-edge result. The PDF pair reduced MuPDF alpha error from 1,006 to 137 (maximum error 31 to 1); PDFium remained at 203. The real fixture 03 crop reduces page-3 changed pixels from 0.0822% to 0.0118% and crop-interior RGB error from 3.33 to 1.92 bytes; its other pages are unchanged. This does not establish full sampler or rounding parity. Other image inputs retain the geometry path; native filtering, out-of-bounds crops, border/original references, fill transforms, tiling and active nine-patch remain incomplete. Nonrectangular inherited image paths produce diagnostics; the traced native effect route uses a rectangle. See image findings and image-filled vector shapes. |
| GIF image sources | No typed GIF asset admission or animation renderer | Native animation opens the current main file; reader replacement has separate loader/restart gates. |
| Page paper | Solid color and supported built-in ruled/dotted templates | Image/URI-backed and rotated paper are rejected by [template admission](../crates/sdocx/src/model/page_background.rs); other templates are retained without drawing. |
| Imported PDF | Hayro raster backgrounds beneath vector and textured ink in SVG and replay. Document PDF export retains supported source pages and overlays ink. | [Page-list calibration](pdf-paper-preservation.md) covers portrait, landscape, a quarter turn, and an offset crop. Missing or unsupported placements produce preview diagnostics. |
| Page custom objects | No typed custom-list decoding or rendering | Separate from layer objects and their diagnostics. Sticky notes can bind nested `.sdocx` source; original page/archive bytes remain required. |
| Physical layers and visibility | Saved current layer; hidden recognized objects/subtrees omitted | Inactive layers remain structurally available; no captured multilayer appearance comparison. |
| Object order and containers | Stored order within Base/Top/Masking root passes; selected containers recurse in place | Child render IDs do not reselect root passes. Saved child rotation is not applied again through a parent transform. Full mixed-container pixel parity remains unverified. |
| Root intersection filtering | No native geometric selection filter | Native collector behavior is traced, but comparing stored bounding boxes alone does not implement it. |
| Light/dark treatment | Shared modes, native lightness reversal, local contrast and alpha-preserving paint | Native Context-to-Pen dispatch is verified for three explicit host-selected themes. Android theme discovery is unverified; paper/contrast selection remains export policy. See [themes](render-themes.md). |
| Highlighter blending | Document PDF in Auto mode uses Darken for the entire top layer on both light and dark paper. Preview, replay and explicit color modes use Darken on light paper and Lighten on dark paper. | SVG conversion preserves the blend mode in the SVG. Highlights on black paper can disappear in Auto PDF export. |
| Tape visibility/reveal | Saved note preference and per-stroke reveal flag retained | Native presentation controls and destination attenuation remain unsupported. |

## Output and verification

| Output | Implemented contract | Limits |
| --- | --- | --- |
| SVG preview/export | Typed Rust elements, validated numeric/path values, escaped content, vector ink, bounded texture images and embedded fonts | Supported geometry and text transport do not imply complete native appearance. |
| Replay | Reveals vector paths and textured marks at saved sample boundaries. Completed textures share the preview image. | [Texture replay](web-debugger.md) can group or skip intermediate frames to bound work. Prepared stroke metadata gives nominal widths and bounds. It omits paint effects and does not track remaining page budgets. Live prediction and complete layer state remain unsupported. |
| Document PDF | Retains selected fonts, positioned glyphs, selectable source text, bitmap ink layers, vector masks, shadings and clips. Failures resolving or constructing embedded images stop export. | Source images remain images. Deferred image decoding and universal PDF accessibility are unverified. |
| Arbitrary SVG to PDF | Compatibility conversion through the SVG importer | Can reshape text and rasterize imported filter effects; lacks the document exporter's private retained-glyph guarantee. |

Arbitrary SVG radial gradients with `repeat` or `reflect` are not preserved in PDF: the converter passes the spread method to Krilla 0.8.2, whose radial shading ignores it and uses `/Extend [true true]` (padding). Exploratory synthetic controls compared resvg output with the same SVG inputs converted through the public SVG-to-PDF route and rendered by MuPDF and PDFium; both PDF readers showed mismatches. These controls do not establish native parity. This is separate from the saved Fountain pad-gradient soft-mask loss.

For PDF-backed paper, see [preserved source pages](pdf-paper-preservation.md).
The browser reports parser diagnostics separately from text, object, geometry
and paint notices. Preview, replay and PDF can use different device or reader
capabilities. Synthetic tests and independent reference captures establish
specific cases; neither provides a general Samsung Notes fidelity guarantee.
