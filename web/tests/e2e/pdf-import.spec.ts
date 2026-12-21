import { createHash } from 'node:crypto';
import { decodePDFRawStream, PDFArray, PDFDict, PDFDocument, PDFName, PDFRawStream, type PDFPage } from 'pdf-lib';
import { expect } from '../fixtures/browser';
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

test('thumbnail and 2× paper change only the embedded raster', async ({ calibration }) => {
	const result = await calibration.evaluate(async ({ session }) => {
		const sizes = [];
		const layers: string[] = [];
		for (const width of [384, 1080, 2160]) {
			const { svg } = session.render_svg_with_pdf_width(0, 'light', width);
			const root = new DOMParser().parseFromString(svg, 'image/svg+xml').documentElement;
			const paper = root.querySelector('image')!;
			const image = new Image();
			image.src = paper.getAttribute('href')!;
			await image.decode();
			sizes.push([image.naturalWidth, image.naturalHeight]);
			paper.removeAttribute('href');
			layers.push(root.outerHTML);
		}
		return { sizes, identical: layers.every(layer => layer === layers[0]) };
	});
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
