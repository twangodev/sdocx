import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { unzipSync, zipSync } from 'fflate';
import { decodePDFRawStream, PDFArray, PDFDict, PDFDocument, PDFName, PDFNumber, PDFRawStream, type PDFPage } from 'pdf-lib';
import { expect, trackPreviewBlobs, type Page } from '../fixtures/browser';
import { readImportFile, test, type Measurements } from '../fixtures/pdf-import';

const portrait = { width: 612, height: 792 };
const landscape = { width: 792, height: 612 };
const sizes = [portrait, landscape, landscape, portrait];
const noteSizes = sizes.map(({ width, height }) => [1080, Math.floor(1080 * height / width)]);

function sha256(bytes: Uint8Array) {
	return createHash('sha256').update(bytes).digest('hex');
}

function contentHashes(page: PDFPage) {
	const streams = page.node.Contents();
	return (streams instanceof PDFArray ? streams.asArray() : [streams]).map(entry => {
		const stream = page.doc.context.lookup(entry);
		if (!(stream instanceof PDFRawStream)) throw new Error('Missing page content stream');
		return sha256(decodePDFRawStream(stream).decode());
	});
}

async function expectPreservedPaper(bytes: Uint8Array, indices = [0, 1, 2, 3]) {
	const source = await PDFDocument.load(readImportFile('source.pdf'));
	const output = await PDFDocument.load(bytes);
	expect(source.getPageCount()).toBe(4);
	expect(output.getPageCount()).toBe(indices.length);
	expect(source.getPages().map(p => p.getRotation().angle)).toEqual([0, 0, 90, 0]);
	expect(source.getPage(3).getMediaBox()).toEqual({ x: 0, y: 0, width: 684, height: 864 });
	expect(source.getPage(3).getCropBox()).toEqual({ x: 24, y: 48, ...portrait });
	for (const [i, page] of output.getPages().entries()) {
		const original = source.getPage(indices[i]);
		expect(page.getMediaBox()).toEqual(original.getMediaBox());
		expect(page.getCropBox()).toEqual(original.getCropBox());
		expect(page.getRotation()).toEqual(original.getRotation());
		expect(contentHashes(page), `Page ${i + 1} retains the original PDF drawing commands`)
			.toEqual(expect.arrayContaining(contentHashes(original)));
	}
	return output;
}

function expectPaper(pages: Measurements) {
	expect(pages.map(({ width, height }) => ({ width, height }))).toEqual(sizes);
	const accents = [[0, 124, 112], [187, 75, 36], [114, 73, 166], [160, 50, 96]];
	for (const [i, { paper }] of pages.entries()) {
		const expected = [accents[i], [19, 44, 56], [23, 49, 65], [242, 199, 82]];
		expect(paper).toHaveLength(expected.length);
		for (const [j, rgb] of paper.entries()) {
			const delta = Math.max(...rgb.map((c, k) => Math.abs(c - expected[j][k])));
			expect(delta, `Page ${i + 1}, printed color sample ${j + 1}`).toBeLessThanOrEqual(10);
		}
	}
}

function expectInk(pages: Measurements, reference: Measurements) {
	expect(pages).toHaveLength(4);
	expect(reference).toHaveLength(4);
	for (const [i, { marks }] of pages.entries()) {
		expect(marks).toHaveLength(6);
		for (const [j, actual] of marks.entries()) {
			const expected = reference[i].marks[j];
			const label = `Page ${i + 1}, ${j === 5 ? 'handwritten number' : 'target ' + (j + 1)}`;
			// Allow for different pen edges and Samsung's rasterized overlay.
			const distance = Math.hypot(actual.x - expected.x, actual.y - expected.y);
			expect(distance, `${label}, centroid distance in PDF points`).toBeLessThan(j === 5 ? 2 : 1);
		}
	}
}

test('page-list import retains the source PDF, page bindings and page-local ink', async ({ calibration }) => {
	const source = readImportFile('source.pdf');
	const result = await calibration.evaluate(({ session, embeddedPdf }) => {
		const { metadata, pages } = session.inspection().document;
		const binding = metadata.media_manifest.entries.find((entry: { bind_id: number }) => entry.bind_id === 0);
		const name = `media/${binding.file_name}`;
		const resource = metadata.archive_resources.find((entry: { name: string }) => entry.name === name);
		return {
			mode: metadata.page_mode, binding, resource, bytes: embeddedPdf(name),
			pages: pages.map((p: {
				width: number; height: number; background: { pdf_paper?: unknown };
				objects: { content: { Stroke?: unknown } }[];
			}) => ({
				size: [p.width, p.height], paper: p.background.pdf_paper,
				strokes: p.objects.filter(o => o.content.Stroke).length
			}))
		};
	});
	expect(result.mode).toBe(0);
	expect(result.binding).toMatchObject({ reference_count: 4, sha256: sha256(source) });
	expect(result.resource).toMatchObject({ data_available: true, byte_length: source.length });
	expect(sha256(result.bytes)).toBe(sha256(source));
	expect(result.pages).toHaveLength(5);
	for (const [i, size] of noteSizes.entries()) {
		expect(result.pages[i]).toEqual({
			size, strokes: [7, 6, 7, 7][i],
			paper: [{ media_id: 0, page_index: i, rectangle: { Integer: [0, 0, ...size] } }]
		});
	}
	expect(result.pages[4]).toMatchObject({ paper: undefined, strokes: 0 });
});

test('page-list layout exposes the four pages in both Samsung exports', async ({ calibration }) => {
	const standard = await expectPreservedPaper(readImportFile('page-list.pdf'));
	const compatible = await expectPreservedPaper(readImportFile('page-list.notes-compatible.pdf'));
	expect(standard.catalog.has(PDFName.of('PieceInfo'))).toBe(false);
	const pieceInfo = compatible.catalog.lookup(PDFName.of('PieceInfo'), PDFDict);
	expect(pieceInfo.has(PDFName.of('SPenSDK_PAGE_LIST'))).toBe(true);
	const visible = await calibration.evaluate(({ session }) => {
		const layout = session.inspection().layout;
		return { count: session.page_count, indices: layout.pages.map((p: { source_page_index: number }) => p.source_page_index) };
	});
	expect(visible.count).toBe(visible.indices.length);
	expect(visible.count).toBe(standard.getPageCount());
	expect(visible.indices).toEqual([0, 1, 2, 3]);
});

test('preview ink aligns with all 20 targets and four numbers in both Samsung exports', async ({ calibration }) => {
	const previews = await calibration.evaluate(({ previews }, sizes) => previews(sizes), sizes);
	expect(previews.map(p => p.size)).toEqual(noteSizes);
	for (const name of ['page-list.pdf', 'page-list.notes-compatible.pdf']) {
		const reference = await calibration.evaluate(({ pdf }, bytes) => pdf(bytes), readImportFile(name));
		expectPaper(reference);
		expectInk(previews, reference);
	}
});

test('preview paints the imported PDF corners and swatches after rotation and cropping', async ({ calibration }) => {
	const previews = await calibration.evaluate(({ previews }, sizes) => previews(sizes), sizes);
	const diagnostics = previews.map(p => p.background_diagnostics);
	expect(diagnostics).toEqual([[], [], [], []]);
	expectPaper(previews);
});

test('replay keeps PDF paper visible independently of the stroke timeline', async ({ calibration }) => {
	const layers = await calibration.evaluate(({ session }) => {
		const parser = new DOMParser();
		return Array.from({ length: session.page_count }, (_, page) => {
			function debugSvg(kind: string) {
				const request = JSON.stringify({ kind, page, colorMode: 'light' });
				return parser.parseFromString(JSON.parse(session.debug(request)).svg, 'image/svg+xml');
			}
			const background = debugSvg('background');
			const replay = debugSvg('replay-svg');
			const paper = background.querySelector('image')?.getAttribute('href');
			return {
				strokes: replay.querySelectorAll('[data-replay-stroke]').length,
				samePaper: !!paper && replay.querySelector('image')?.getAttribute('href') === paper,
				animatedImages: replay.querySelectorAll('[data-replay-stroke] image').length,
				backgroundStrokes: background.querySelectorAll('[data-replay-stroke]').length
			};
		});
	});
	expect(layers).toEqual([7, 6, 7, 7].map(strokes => ({
		strokes, samePaper: true, animatedImages: 0, backgroundStrokes: 0
	})));
});

test('thumbnail and 2× paper change only the embedded raster', async ({ calibration }) => {
	const result = await calibration.evaluate(async ({ session }) => {
		const sizes = [];
		const layers: string[] = [];
		let progressEvents = 0;
		for (const width of [384, 1080, 2160]) {
			const { svg } = session.render_svg_with_pdf_width(0, 'light', width, () => progressEvents++);
			const root = new DOMParser().parseFromString(svg, 'image/svg+xml').documentElement;
			const paper = root.querySelector('image')!;
			const image = new Image();
			image.src = paper.getAttribute('href')!;
			await image.decode();
			sizes.push([image.naturalWidth, image.naturalHeight]);
			paper.removeAttribute('href');
			layers.push(root.outerHTML);
		}
		const defaultPage = session.render_svg_detailed(0, 'light');
		const originalSize = session.render_svg_with_pdf_width(0, 'light', 1080);
		return {
			sizes, progressEvents,
			identical: layers.every(layer => layer === layers[0]),
			sameReport: JSON.stringify(defaultPage) === JSON.stringify(originalSize)
		};
	});
	expect(result.progressEvents).toBeGreaterThan(0);
	expect(result.sameReport).toBe(true);
	expect(result.sizes).toEqual([[384, 496], [1080, 1397], [2160, 2794]]);
	expect(result.identical).toBe(true);
});

test('page-list PDF export preserves the four source pages and aligned ink', async ({ calibration }) => {
	const bytes = await calibration.evaluate(({ session }) => session.render_pdf(undefined, 'light') as Uint8Array);
	const exported = await expectPreservedPaper(bytes);
	const images = exported.context.enumerateIndirectObjects()
		.map(([, obj]) => obj)
		.filter((obj): obj is PDFRawStream => obj instanceof PDFRawStream && obj.dict.get(PDFName.of('Subtype')) === PDFName.of('Image'));
	// The small color strip in the source is the only bitmap in this fixture.
	expect(images.length).toBeGreaterThan(0);
	for (const image of images) {
		expect(image.dict.get(PDFName.of('Width'))?.toString()).toBe('256');
		expect(image.dict.get(PDFName.of('Height'))?.toString()).toBe('32');
	}
	const output = await calibration.evaluate(({ pdf }, data) => pdf(data), bytes);
	const reference = await calibration.evaluate(({ pdf }, data) => pdf(data), readImportFile('page-list.pdf'));
	expectPaper(output);
	expectInk(output, reference);
});

test('export preserves selected PDF sheets in order, including repeated pages', async ({ calibration }) => {
	const indices = [3, 2, 3];
	const result = await calibration.evaluate(({ session }, indices) =>
		session.render_pdf_pages_detailed(new Uint32Array(indices), 'light'), indices);
	await expectPreservedPaper(result.bytes, indices);
	expect(result.pages).toMatchObject(indices.map(index => ({
		page_index: index, source_page_index: index, background_diagnostics: []
	})));
});

async function importNote(page: Page, bytes = readImportFile('page-list.sdocx')) {
	await page.locator('input[type=file]').setInputFiles({
		name: 'paper.sdocx', mimeType: 'application/zip', buffer: Buffer.from(bytes)
	});
	await expect(page.getByRole('button', { name: 'Export document', exact: true })).toBeEnabled();
}

test('PDF download identifies the rasterized sheet and keeps its ink aligned', async ({ page, calibration }) => {
	const files = unzipSync(readImportFile('page-list.sdocx'));
	const name = Object.keys(files).find(name => name.endsWith('.pdf'))!;
	const source = await PDFDocument.load(files[name]);
	source.getPage(2).node.set(PDFName.of('UserUnit'), PDFNumber.of(2));
	files[name] = new Uint8Array(await source.save());
	await importNote(page, zipSync(files));
	await page.getByRole('button', { name: 'Export document', exact: true }).click();
	const dialog = page.getByRole('dialog');
	const download = page.waitForEvent('download');
	await dialog.getByRole('button', { name: 'Download PDF', exact: true }).click();
	const bytes = new Uint8Array(await readFile(await (await download).path()));
	await dialog.getByText(/Download rendering .*1 notice/).click();
	const notice = dialog.locator('[data-render-notices][open]');
	await expect(notice).toContainText('Page 3');
	await expect(notice).toContainText('Its text cannot be selected.');
	const output = await PDFDocument.load(bytes);
	expect(output.getPage(2).getSize()).toEqual({ width: 810, height: 625.5 });
	for (const index of [0, 1, 3]) {
		expect(contentHashes(output.getPage(index))).toEqual(expect.arrayContaining(contentHashes(source.getPage(index))));
	}
	const rendered = await calibration.evaluate(({ pdf }, { bytes, sizes }) => pdf(bytes, sizes), { bytes, sizes });
	expectPaper(rendered);
	const reference = await calibration.evaluate(({ pdf }, data) => pdf(data), readImportFile('page-list.pdf'));
	expectInk(rendered, reference);
});

test('2× PNG download contains the four papers with aligned ink', async ({ page, calibration }) => {
	await importNote(page);
	await page.getByRole('button', { name: 'Export document', exact: true }).click();
	const dialog = page.getByRole('dialog');
	await dialog.getByLabel('Format', { exact: true }).selectOption('png');
	await dialog.getByLabel('PNG resolution').selectOption('2');
	const download = page.waitForEvent('download');
	await dialog.getByRole('button', { name: 'Download ZIP' }).click();
	const path = await (await download).path();
	const entries = unzipSync(await readFile(path));
	expect(Object.keys(entries)).toHaveLength(4);
	const images = [];
	for (const [index, size] of sizes.entries()) {
		const bytes = entries[`paper-page-00${index + 1}.png`];
		images.push(await calibration.evaluate(({ measureImage }, { bytes, size }) =>
			measureImage(new Blob([new Uint8Array(bytes)], { type: 'image/png' }), size), { bytes, size }));
	}
	expect(images.map(image => image.size)).toEqual(noteSizes.map(([w, h]) => [w * 2, h * 2]));
	expectPaper(images);
	const reference = await calibration.evaluate(({ pdf }, bytes) => pdf(bytes), readImportFile('page-list.pdf'));
	expectInk(images, reference);
});

test('viewer loads nearby PDF pages and refreshes the background after zoom', async ({ page }) => {
	test.skip(!process.env.SDOCX_CORPUS_DIR, 'Set SDOCX_CORPUS_DIR to run the PDF import calibration.');
	await page.addInitScript(trackPreviewBlobs);
	await page.route('https://rybbit.twango.dev/api/script.js', route => route.fulfill({ body: '' }));
	await page.goto('/');
	await importNote(page);
	const first = page.getByAltText('Rendered preview of page 1');
	const last = page.getByAltText('Rendered preview of page 4');
	const sheets = page.locator('[data-pdf-preview]');
	await expect(first).toBeVisible();
	await expect(sheets).toHaveCount(4);
	await expect(last).not.toBeAttached();
	await expect(page.getByText('No parser warnings', { exact: true })).toBeVisible();
	const heights = () => sheets.evaluateAll(nodes => nodes.map(node => node.clientHeight));
	const before = await heights();
	expect(before[3]).toBe(before[0]);
	await sheets.last().scrollIntoViewIfNeeded();
	await expect(last).toBeInViewport();
	await expect(first).not.toBeAttached();
	expect(await heights()).toEqual(before);
	await sheets.first().scrollIntoViewIfNeeded();
	await expect(first).toBeInViewport();

	const effectivePaperWidth = () => first.evaluate(async (preview: HTMLImageElement) => {
		const svg = await window.previewBlobs.get(preview.src)!.text();
		const xml = new DOMParser().parseFromString(svg, 'image/svg+xml');
		const paper = xml.querySelector('[data-pdf-detail] image') ?? xml.querySelector('image')!;
		const image = new Image();
		image.src = paper.getAttribute('href')!;
		await image.decode();
		return Math.round(image.naturalWidth * Number(xml.documentElement.getAttribute('width')) / Number(paper.getAttribute('width')));
	});
	expect(await effectivePaperWidth()).toBe(1080);
	await page.getByRole('button', { name: 'Zoom in' }).click();
	await expect.poll(effectivePaperWidth).toBeGreaterThan(1080);
});

test('viewport tiles follow the crop and rotation without moving ink or affecting export', async ({ calibration }) => {
	const result = await calibration.evaluate(async ({ session, measureImage }, sizes) => {
		const rendered = [];
		let progress = 0;
		for (const [index, size] of sizes.entries()) {
			const original = session.render_svg(index, 'light');
			const { svg, background_diagnostics } = session.render_svg_viewport(
				index, 'light', 8192, new Uint32Array([0, 0, 1280, 768]), () => progress++
			);
			const xml = new DOMParser().parseFromString(svg, 'image/svg+xml');
			const tiles = Array.from(xml.querySelectorAll('[data-pdf-detail] image'));
			const dimensions = tiles.map(tile => {
				const header = atob(tile.getAttribute('href')!.split(',')[1].slice(0, 32));
				const view = new DataView(Uint8Array.from(header, ch => ch.charCodeAt(0)).buffer);
				return [view.getUint32(16), view.getUint32(20)];
			});
			const image = await measureImage(new Blob([svg], { type: 'image/svg+xml' }), size);
			rendered.push({ ...image, dimensions, background_diagnostics, unchanged: original === session.render_svg(index, 'light') });
		}
		let invalid = '';
		try { session.render_svg_viewport(0, 'auto', 100, new Uint32Array([10, 0, 9, 5])); }
		catch (error) { invalid = String(error); }
		return { rendered, progress, invalid };
	}, sizes);
	expect(result.invalid).toContain('invalid PDF viewport');
	expect(result.progress).toBeGreaterThan(0);
	for (const sheet of result.rendered) {
		expect(sheet.dimensions).toHaveLength(6);
		expect(sheet.dimensions.flat().every(length => length >= 512 && length <= 514)).toBe(true);
		expect(sheet.unchanged).toBe(true);
		expect(sheet.background_diagnostics).toEqual([]);
	}
	expectPaper(result.rendered);
	const reference = await calibration.evaluate(({ pdf }, bytes) => pdf(bytes), readImportFile('page-list.pdf'));
	expectInk(result.rendered, reference);
});

test('400% zoom refines the visible area and replaces tiles after a horizontal pan', async ({ page }) => {
	test.skip(!process.env.SDOCX_CORPUS_DIR, 'Set SDOCX_CORPUS_DIR to run the PDF import calibration.');
	await page.addInitScript(trackPreviewBlobs);
	await page.route('https://rybbit.twango.dev/api/script.js', route => route.fulfill({ body: '' }));
	await page.goto('/');
	await importNote(page);
	await page.getByRole('button', { name: 'Zoom and page fit', exact: true }).click();
	await page.getByRole('menuitem', { name: '400%', exact: true }).click();
	const scroller = page.locator('.canvas-wrap');
	const first = page.getByAltText('Rendered preview of page 1');
	const detail = () => first.evaluate(async (preview: HTMLImageElement) => {
		const svg = await window.previewBlobs.get(preview.src)!.text();
		const xml = new DOMParser().parseFromString(svg, 'image/svg+xml');
		const tiles = Array.from(xml.querySelectorAll('[data-pdf-detail] image'));
		xml.querySelector('[data-pdf-detail]')?.remove();
		const rest = xml.documentElement.outerHTML;
		return {
			count: tiles.length,
			left: Number(tiles[0]?.getAttribute('x') ?? -1),
			hasBlueInk: rest.includes('#1447ff'),
			digest: Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(rest))))
		};
	});
	await scroller.evaluate(el => el.scrollTo(0, 0));
	await expect.poll(async () => (await detail()).left).toBe(0);
	const before = await detail();
	expect(before.count).toBeGreaterThan(1);
	expect(before.count).toBeLessThanOrEqual(32);
	await scroller.evaluate(el => el.scrollTo(el.scrollWidth, 0));
	await expect.poll(async () => (await detail()).left).toBeGreaterThan(540);
	const after = await detail();
	expect(after.hasBlueInk).toBe(true);
	expect(after.digest).toEqual(before.digest);
	await scroller.evaluate(el => el.scrollTo(0, 0));
	await expect.poll(async () => (await detail()).left).toBe(0);
});

test('paper inversion applies to the viewer and its tiles while SVG downloads stay original', async ({ page, calibration }) => {
	await page.evaluate(trackPreviewBlobs);
	await importNote(page);
	const toggle = page.getByRole('button', { name: 'Invert PDF paper' });
	await expect(toggle).toHaveAttribute('aria-pressed', 'false');
	const first = page.getByAltText('Rendered preview of page 1');
	const inspect = () => first.evaluate(async (preview: HTMLImageElement) => {
		const blob = window.previewBlobs.get(preview.src)!;
		const svg = await blob.text();
		const image = new Image();
		image.src = preview.src;
		await image.decode();
		const canvas = document.createElement('canvas');
		canvas.width = 612;
		canvas.height = 792;
		const ctx = canvas.getContext('2d')!;
		ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
		return {
			paper: Array.from(ctx.getImageData(36, 3, 1, 1).data),
			blue: svg.includes('#1447ff'),
			tiles: new DOMParser().parseFromString(svg, 'image/svg+xml').querySelectorAll('[data-pdf-detail] image').length
		};
	});
	const original = await inspect();
	expect(original.blue).toBe(true);
	expect(original.paper[0]).toBeLessThan(10);
	await toggle.click();
	await expect(toggle).toHaveAttribute('aria-pressed', 'true');
	await expect.poll(async () => (await inspect()).paper[0]).toBeGreaterThan(245);
	const inverted = await inspect();
	expect(inverted.blue).toBe(true);
	for (const [i, channel] of inverted.paper.slice(0, 3).entries()) {
		expect(Math.abs(channel + original.paper[i] - 255)).toBeLessThanOrEqual(2);
	}

	await page.getByRole('button', { name: 'Zoom and page fit', exact: true }).click();
	await page.getByRole('menuitem', { name: '400%', exact: true }).click();
	await page.locator('.canvas-wrap').evaluate(el => el.scrollTo(0, 0));
	await expect.poll(async () => (await inspect()).tiles).toBeGreaterThan(0);
	const zoomed = await inspect();
	expect(zoomed.paper[0]).toBeGreaterThan(245);
	expect(zoomed.blue).toBe(true);

	await page.getByRole('button', { name: 'Export document', exact: true }).click();
	const dialog = page.getByRole('dialog');
	await dialog.getByLabel('Format', { exact: true }).selectOption('svg');
	const download = page.waitForEvent('download');
	await dialog.getByRole('button', { name: 'Download ZIP' }).click();
	const entries = unzipSync(await readFile(await (await download).path()));
	const reference = await calibration.evaluate(({ session }) => session.render_svg(0, 'auto'));
	expect(sha256(entries['paper-page-001.svg'])).toBe(sha256(new TextEncoder().encode(reference)));
	await dialog.getByRole('button', { name: 'Close', exact: true }).click();
	await toggle.click();
	await expect(toggle).toHaveAttribute('aria-pressed', 'false');
	await expect.poll(async () => (await inspect()).paper[0]).toBeLessThan(10);
});
