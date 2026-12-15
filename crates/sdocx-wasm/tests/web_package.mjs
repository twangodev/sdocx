import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';

const [packagePath] = process.argv.slice(2);
assert.ok(packagePath, 'Pass the path to the web package entry point');
const packageUrl = pathToFileURL(packagePath);
const { default: init, parse, DocumentSession } = await import(packageUrl.href);
await init({ module_or_path: await readFile(new URL(packageUrl.href.replace(/\.js$/, '_bg.wasm'))) });

const fixture = new URL('../../sdocx-cli/tests/fixtures/retained-paper.sdocx', import.meta.url);
const bytes = new Uint8Array(await readFile(fixture));
const { metadata } = parse(bytes);
const paper = metadata.archive_resources.find(({ name }) => name === 'media/paper.pdf');
assert.ok(paper?.content.Opaque, 'Expected an opaque PDF source');
assert.equal(
  createHash('sha256').update(Buffer.from(paper.content.Opaque.data)).digest('hex'),
  'aca5c6d6af5e7c0e7f2cdf8fc4f7a592d4850e4a160439ce213df9031af620ac',
  'Retained bytes match media/paper.pdf in the fixture',
);

const selection = Uint32Array.of(0);
const session = new DocumentSession(bytes);
let withoutProgress;
let withProgress;
let progressEvents = 0;
try {
  withoutProgress = session.render_pdf_pages_detailed(selection, 'auto');
  withProgress = session.render_pdf_pages_detailed_with_progress(selection, 'auto', () => {
    progressEvents += 1;
  });
} finally {
  session.dispose();
  session.free();
}

assert.ok(progressEvents > 0, 'Expected PDF rendering progress');
for (const { pages } of [withoutProgress, withProgress]) {
  assert.equal(pages.length, 11);
  for (const [index, page] of pages.entries()) {
    assert.equal(page.page_index, 0);
    assert.equal(page.source_page_index, 0);
    assert.deepEqual(page.paper_page, { index, count: 11 });
  }
}
