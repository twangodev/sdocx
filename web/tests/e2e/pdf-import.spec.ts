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

async function expectPreservedPaper(bytes: Uint8Array) {
	const source = await PDFDocument.load(readImportFile('source.pdf'));
	const output = await PDFDocument.load(bytes);
	expect(source.getPageCount()).toBe(4);
	expect(output.getPageCount()).toBe(4);
	expect(source.getPages().map(p => p.getRotation().angle)).toEqual([0, 0, 90, 0]);
	expect(source.getPage(3).getMediaBox()).toEqual({ x: 0, y: 0, width: 684, height: 864 });
	expect(source.getPage(3).getCropBox()).toEqual({ x: 24, y: 48, ...portrait });
	for (const [i, page] of output.getPages().entries()) {
		const original = source.getPage(i);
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
	if (visible.count === 5) {
		expect(visible.indices).toEqual([0, 1, 2, 3, 4]);
		test.fail(true, 'Layout currently retains the trailing blank record with different paper.');
	}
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
	if (diagnostics.some(d => d.length)) {
		expect(diagnostics).toEqual(sizes.map(() => [{ kind: 'pdf_paper_omitted', record_count: 1 }]));
		for (const preview of previews) expect(preview.paper).toEqual(Array(4).fill([252, 252, 252]));
		test.fail(true, 'SVG currently reports and omits all four PDF backgrounds.');
	}
	expect(diagnostics).toEqual([[], [], [], []]);
	expectPaper(previews);
});

test('page-list PDF export preserves the four source pages and aligned ink', async ({ calibration }) => {
	const result = await calibration.evaluate(({ session }) => {
		try { return { bytes: session.render_pdf(undefined, 'light') as Uint8Array }; }
		catch (error) { return { error: (error as Error).message }; }
	});
	test.fail(result.error === 'cannot export output page 0 (source page 0): 1 retained PDF paper record(s) are not supported by this export route',
		'The PDF exporter currently accepts only continuous PDF paper.');
	expect(result.error).toBeUndefined();
	await expectPreservedPaper(result.bytes!);
	const output = await calibration.evaluate(({ pdf }, data) => pdf(data), result.bytes!);
	const reference = await calibration.evaluate(({ pdf }, data) => pdf(data), readImportFile('page-list.pdf'));
	expectPaper(output);
	expectInk(output, reference);
});
