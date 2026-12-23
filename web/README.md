# sdocx-web

Browser-only `.sdocx` viewer and converter for
[`sdocx.twango.dev`](https://sdocx.twango.dev). Documents never leave the
browser.

## Local library

Import one or more `.sdocx` files to save them in this browser. Browse thumbnails,
search titles and filenames, mark favorites, and organize notes into collections.
Identical files share one saved original; collections do not copy files. Removing
a collection preserves its notes. Select a note to download its original or delete
it from the library.

Originals and thumbnails live in OPFS; Dexie/IndexedDB stores the catalog. The
asset store and catalog sit behind the library service, while the import processor
uses a separate converter worker. Workspace state coordinates the UI. Imports run
sequentially, and a shared Web Lock protects mutations across tabs. Startup cleanup
recovers interrupted writes and pending deletions.

**Browser storage** shows usage and persistence status, requests persistent storage,
clears thumbnails, or deletes the library after confirmation. Thumbnails rebuild
when notes are opened. Clearing site data removes saved notes; persistence is not
backup or sync. Storage failures offer temporary viewing without claiming the
note was saved.

## Imported PDF paper

When a note contains PDF paper, the viewer renders nearby sheets as you
scroll. Hayro paints the PDF in the Rust worker. The viewer requests more
pixels at higher zoom and keeps the handwriting in a separate SVG layer.
Thumbnails use a small background. A 2× PNG download requests twice the
stored page width, subject to the [render limits](../docs/pdf-paper-preservation.md).

Choose **Invert PDF paper** in the toolbar to read light worksheets on a dark
background. The viewer adjusts neutral ink for contrast and keeps colored
ink unchanged. The setting applies to previews and stroke replay for the
open note. It resets on the next note and leaves thumbnails and downloads
unchanged.

`DocumentSession.render_svg_with_pdf_width(pageIndex, colorMode, width, callback?, invertPdfPaper?)`
returns the same SVG and diagnostics fields as `render_svg_detailed`. Width
is measured in pixels across the whole note page. Inversion defaults to
false in both preview methods.

At high zoom the viewer uses
`DocumentSession.render_svg_viewport(pageIndex, colorMode, pageWidth, edges, callback?, invertPdfPaper?)`.
Pass a `Uint32Array` with the visible left, top, right and bottom edges in
pixels relative to the sheet. The worker prepares the ink once and asks
Rust to refine the visible paper after scrolling or resizing. The standalone
SVG includes the lower-resolution paper outside the visible rectangle.

## PDF export

Open **Export document** to download a PDF of all pages by default. Choose
Current page or a custom range such as `1–3, 5` for a subset. Selections are
validated by the shared Rust parser and exported in document order. A continuous
note with an embedded PDF background can span several pages in the downloaded
PDF even when the viewer shows a single page. Compatible page-list sheets keep
the original PDF boxes, rotation and selectable text. The download dialog
identifies any sheet that uses a raster background beneath the ink.
Missing or unreadable paper stops PDF export.

Multiple SVG/PNG pages download as a ZIP with original page numbers; JSON and the
SVG + PNG + JSON bundle always include the whole document. PNG resolution
applies only to PNG and the bundle. Downloads keep the dialog open for another
export; closing it during export does not cancel the task. The worker calls the same Rust `sdocx` / Krilla PDF engine as the CLI:

```sh
sdocx-cli note.sdocx -o note.pdf
```

Most strokes and shapes stay vector. Textured pencil and calligraphy brush marks use
transparent images, and embedded photos remain raster.
Export uses the document color mode and runs entirely locally. The WASM build
bundles [Roboto and Roboto Mono](../crates/sdocx/assets/fonts/README.md), and PDF
export embeds subsets of the fonts it uses. Characters outside the bundled
fonts' coverage may be missing. The CLI can load additional fonts with `--font`.

The WASM API exposes `DocumentSession.add_pdf_font(bytes)` and
`DocumentSession.render_pdf(pageIndex, colorMode)`. Pass `undefined` for all
visible pages, or a zero-based index for one page; the result is a `Uint8Array`.
For subsets, call `resolve_pages(selection)` and pass the returned indices to
`render_pdf_pages(indices, colorMode)`. To add a font, pass its TTF or OTF bytes to
`add_pdf_font` before exporting.

## Development

Requires Bun, `wasm-pack`, and the `wasm32-unknown-unknown` Rust target.

```sh
bun install
bun run dev
```

```sh
bun run check
bun run test
bun run build
bunx playwright install chromium firefox webkit
bun run test:e2e
```

CI fetches the latest [Samsung Notes compatibility corpus](https://huggingface.co/datasets/twangodev/sdocx-compatibility).
To run the same corpus checks locally, point Playwright at a checkout with Git LFS files downloaded.

```sh
SDOCX_CORPUS_DIR="$PWD/../hf" bun run test:e2e
```

Each top-level `.sdocx` file needs a matching `.pdf` export from Samsung Notes.
The tests compare visible page counts and check SVG, replay, and PDF output across themes.

The [PDF import tests](tests/e2e/pdf-import.spec.ts) use the corpus's `pdf-import/`
directory separately. Run just those checks with

```sh
SDOCX_CORPUS_DIR="$PWD/../hf" bun run test:e2e pdf-import.spec.ts
```

The tests verify the embedded source PDF and page bindings. They use PDF.js in
the test browser to compare 20 pen dots and four handwritten numbers with both
Samsung exports. The calibration covers portrait, landscape, 90° rotation and
an offset crop. The four visible pages exclude a trailing blank record stored
at the default note size. PDF downloads retain the source drawing commands,
page boxes and rotations, including when selecting and repeating pages.

The V14 fountain test uses a checked-in notebook. Two additional notebook paths
enable fixture-specific checks. Set `SDOCX_DEBUG_FIXTURE` for dense replay and
scrubbing, and `SDOCX_MARKER4_FIXTURE` for the six-stroke highlighter capture.
