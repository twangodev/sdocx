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

async function verifyViewport(session) {
  const render = (edges, progress) => session.render_svg_viewport(
    0, 'light', 8192, Uint32Array.from(edges), progress,
  );
  for (const edges of [[0, 0, 512], [0, 0, 512, 512, 0], [0, 0, 8193, 512], [0, 10, 512, 10]]) {
    assert.throws(() => render(edges), /invalid PDF viewport/);
  }

  const left = [0, 0, 512, 512];
  const right = [4096, 0, 4608, 512];
  let nestedError;
  let events = 0;
  const first = render(left, () => {
    if (++events === 1) {
      try {
        render(right);
      } catch (error) {
        nestedError = error;
      }
    }
  });
  assert.ok(events > 0, 'Expected progress while preparing the sheet');
  assert.match(nestedError?.message, /rendering is already in progress/);
  assert.equal(first.page_index, 0);
  assert.deepEqual(first.background_diagnostics, []);
  assert.ok(/data-pdf-detail="0">\s*<image/.test(first.svg), 'Expected a tile on the first placement');
  const panned = render(right);
  assert.notEqual(panned.svg, first.svg);
  let preparations = 0;
  const drawLeft = () => render(left, () => preparations++);
  assert.deepEqual(drawLeft(), first);
  assert.throws(() => session.add_pdf_font(Uint8Array.of(0)), /no usable PDF font/);
  assert.deepEqual(drawLeft(), first);
  assert.equal(preparations, 0, 'Panning and rejected fonts should keep the prepared sheet');
  const font = new URL('../../sdocx/assets/fonts/RobotoMono-Regular.ttf', import.meta.url);
  session.add_pdf_font(new Uint8Array(await readFile(font)));
  drawLeft();
  assert.ok(preparations > 0, 'A font change should rebuild the prepared sheet');
  assert.doesNotMatch(session.render_svg(0, 'light'), /data-pdf-detail/);
}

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
  assert.deepEqual(
    session.render_pdf_pages_samsung_size(selection, 'auto'),
    withoutProgress.bytes,
    'Samsung page-list sizing leaves continuous PDF paper unchanged',
  );
  await verifyViewport(session);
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
