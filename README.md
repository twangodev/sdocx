# sdocx

[![CI](https://img.shields.io/github/actions/workflow/status/twangodev/sdocx/ci.yml?label=CI)](https://github.com/twangodev/sdocx/actions/workflows/ci.yml)
[![crates.io (sdocx)](https://img.shields.io/crates/v/sdocx)](https://crates.io/crates/sdocx)
[![npm](https://img.shields.io/npm/v/@twango/sdocx)](https://www.npmjs.com/package/@twango/sdocx)
[![docs.rs](https://img.shields.io/docsrs/sdocx)](https://docs.rs/sdocx)
[![License](https://img.shields.io/crates/l/sdocx)](https://github.com/twangodev/sdocx/blob/main/LICENSE)

A toolkit for viewing, converting, and building with Samsung Notes (`.sdocx`) files.

- **SDK:** Rust and JavaScript/WebAssembly APIs for parsing and rendering.
- **Viewer:** [Browse, inspect, and export your notes](https://sdocx.twango.dev), with files processed locally in your browser.
- **CLI:** Export SVG, PNG, and PDF from the command line.
- **Fidelity:** Preserve supported vector content in SVG and PDF, with full Samsung Notes parity as the goal. [Current support](docs/rendering-support.md).

## Install

```sh
cargo install sdocx-cli      # CLI
cargo add sdocx              # Rust SDK
npm install @twango/sdocx    # JavaScript / WebAssembly
```

## CLI

```sh
sdocx-cli note.sdocx                      # SVG (default)
sdocx-cli note.sdocx -o note.png
sdocx-cli note.sdocx -o note.pdf --pages "1-3, 5"
sdocx-cli note.sdocx -o note.pdf --pdf-samsung-size
```

Ordinary page-list sheets use 96 DPI by default. Use `--pdf-samsung-size`
to match Samsung Notes’ 600-point page width and whole-point height.
Choose either this flag or `--pdf-dpi` for a custom scale.

For notes written over an imported PDF, the CLI and browser use Hayro to
draw the paper beneath the ink in SVG. Most strokes use vector paths.
Textured pencil and calligraphy brush strokes use small transparent images.
PDF export keeps the original pages and selectable text for
[supported layouts](docs/pdf-paper-preservation.md).
If a sheet needs a raster background, the exporter keeps the ink separate
and warns which sheet lost selectable background text.

## Rust

```rust
let doc = sdocx::parse("note.sdocx")?;
let layout = sdocx::layout_document(&doc);
println!("{} visible page(s)", layout.pages.len());
```

Enable `render` for SVG and replay, including imported PDF backgrounds.
The `pdf` feature includes `render` and adds document PDF export.

### Migrating archive errors to Rust SDK 2.0

`Error::Zip(_)` still matches archive failures. Its payload is now
`sdocx::ArchiveError`. Use `kind()` to inspect the failure without depending
on a specific version of the `zip` crate.

```rust
use sdocx::{ArchiveErrorKind, Error};

fn missing_entry(error: &Error) -> bool {
    matches!(error, Error::Zip(e) if e.kind() == ArchiveErrorKind::MissingEntry)
}
```

The original error remains available through `std::error::Error::source`.
If your code also reads ZIP files directly, handle those errors in your
own error type. They no longer convert into `sdocx::Error` via `?`.

## JavaScript

```js
import init, { parse } from "@twango/sdocx";

await init();
const doc = parse(new Uint8Array(await file.arrayBuffer()));
console.log(doc.pages);
```

## Develop locally

```sh
cargo build --workspace --locked
cargo test --workspace --all-features --locked
```

The SDK, CLI and WASM bindings form the Cargo workspace. The browser viewer
has its own [build and test commands](web/README.md).
For the archive structure and saved-record layout, see the
[SDOCX file format](docs/file-format.md).
