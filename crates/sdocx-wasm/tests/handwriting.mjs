// SDOCX_CORPUS_DIR=hf node crates/sdocx-wasm/tests/handwriting.mjs web/static/wasm/sdocx_wasm.js
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const corpus = process.env.SDOCX_CORPUS_DIR;
if (!corpus) {
  console.log('Skipping handwriting calibration. Set SDOCX_CORPUS_DIR to the compatibility corpus.');
  process.exit(0);
}

const [packagePath] = process.argv.slice(2);
assert.ok(packagePath, 'Pass the path to the web package entry point');
const packageUrl = pathToFileURL(packagePath);
const { default: init, DocumentSession } = await import(packageUrl.href);
await init({ module_or_path: await readFile(new URL(packageUrl.href.replace(/\.js$/, '_bg.wasm'))) });

const session = new DocumentSession(await readFile(join(corpus, 'tool-calibration', 'handwriting.sdocx')));
try {
  assert.equal(session.page_count, 2, 'The empty third storage record should be hidden');
  const styles = new Set();
  for (const page of [0, 1]) {
    const debug = (kind) => JSON.parse(session.debug(JSON.stringify({ kind, page })));
    const { strokes } = debug('replay');
    // The top-layer pass can put markers after strokes later in the timeline.
    const groups = new Map(debug('replay-svg').svg.split('data-replay-stroke="').slice(1)
      .map((body) => [parseInt(body, 10), body]));
    assert.equal(groups.size, strokes.length);
    for (const [index, { stroke, geometry }] of strokes.entries()) {
      const group = groups.get(index);
      const line = stroke.rendering.style.line_type_raw ?? 0;
      const pen = stroke.rendering.pen_name.split('.').at(-1);
      assert.ok(group, `Missing replay group for ${pen} stroke ${index}`);
      if (['InkPen2', 'Pencil2', 'BrushPen', 'TapePen'].includes(pen)) {
        assert.equal(geometry.width, stroke.pen_width, pen);
        assert.equal(geometry.segment_widths, null, pen);
        styles.add(`${pen}:${line}`);
      }
      if (pen === 'Pencil2' || (pen === 'BrushPen' && page === 0)) {
        assert.ok(/<image\b[^>]*data:image\/png;base64,/.test(group), `Expected ${pen} texture`);
        assert.ok(group.includes('data-replay-part='), `Expected ${pen} replay samples`);
      } else if (pen === 'InkPen2') {
        assert.equal(group.includes('stroke-dasharray='), line !== 0);
      } else if (pen === 'TapePen' && stroke.rendering.style.color_type_raw === 2) {
        assert.ok(group.includes('<clipPath') && group.includes('#3f5480'), 'Expected patterned tape');
        styles.add('pattern');
      } else if (pen === 'Marker3') {
        assert.ok(geometry.dot_radii?.length, 'Expected round marker stamps');
        styles.add(pen);
      }
    }
  }
  for (const name of ['InkPen2:1', 'InkPen2:2', 'Pencil2:0', 'Pencil2:1', 'Pencil2:2', 'BrushPen:0', 'Marker3', 'TapePen:0', 'pattern']) {
    assert.ok(styles.has(name), `Missing calibration sample ${name}`);
  }

  const { bytes, pages } = session.render_pdf_pages_detailed(Uint32Array.of(0, 1), 'auto');
  assert.equal(Buffer.from(bytes.subarray(0, 5)).toString(), '%PDF-');
  assert.deepEqual(pages.map((page) => page.source_page_index), [0, 1]);
  for (const page of pages) assert.deepEqual(page.background_diagnostics, []);
} finally {
  session.dispose();
  session.free();
}
