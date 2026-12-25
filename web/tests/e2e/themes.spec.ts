import { corpusNotebooks } from '../fixtures/optional-notebooks';
import { test, expect } from '../fixtures/browser';
import { expectPdfImageLayers, pdfImageLayers, pdfObjectText } from '../fixtures/pdf-objects';
import { readFileSync } from 'node:fs';
import { PDFDocument, PDFName, PDFRawStream, decodePDFRawStream } from 'pdf-lib';

interface LayoutPage {
	source_page_index: number;
	page: {
		objects: {
			content: {
				Element?: { Image?: unknown; TextBox?: { object_spans?: { object_type: string }[] } };
				Stroke?: { rendering?: { pen_name?: string } };
			};
		}[];
	};
}

interface ThemeVectors {
	images: (string | null)[];
	paths: (string | null)[];
}

async function rasterizeSvg(svg: string): Promise<Uint8ClampedArray> {
	const url = URL.createObjectURL(new Blob([svg], { type: 'image/svg+xml' }));
	try {
		const image = new Image();
		image.src = url;
		await image.decode();
		const canvas = document.createElement('canvas');
		canvas.width = 400;
		canvas.height = Math.round(400 * image.naturalHeight / image.naturalWidth);
		const context = canvas.getContext('2d')!;
		context.drawImage(image, 0, 0, canvas.width, canvas.height);
		return context.getImageData(0, 0, canvas.width, canvas.height).data;
	} finally {
		URL.revokeObjectURL(url);
	}
}

for (const fixture of corpusNotebooks()) {
	test(`${fixture.name} preserves SVG paths and PDF image layers across document themes`, async ({ page }, testInfo) => {
		const expectedImageCounts = fixture.name === 'image-placement.sdocx' ? [3, 2, 2] : undefined;
		const marker4Fixture = fixture.name === 'marker4-highlighter.sdocx';
		const mixedShapes = fixture.name === 'shapes-and-dot-calibration.sdocx';
		const reference = await PDFDocument.load(readFileSync(fixture.reference));
		const referenceInk = mixedShapes || marker4Fixture ? pdfImageLayers(reference).filter(layer => layer.mask) : [];
		if (marker4Fixture) expect(referenceInk).toHaveLength(2);
		const pageCount = reference.getPageCount();
		expect(pageCount).toBeGreaterThan(0);
		if (expectedImageCounts) expect(pageCount).toBe(expectedImageCounts.length);
		test.setTimeout(testInfo.timeout + pageCount * 10_000);
		await page.route('**/__theme.sdocx', route => route.fulfill({ path: fixture.path }));
		await page.goto('/');
		const wasm = await test.step('Initialize browser WASM', () => page.evaluateHandle(async () => {
			const moduleUrl = '/wasm/sdocx_wasm.js';
			const module = await import(moduleUrl) as {
				default: () => Promise<unknown>;
				DocumentSession: new (bytes: Uint8Array) => {
					render_svg(page: number, color: string): string;
					inspection(): { layout: { pages: LayoutPage[] } };
					render_pdf_pages(pages: Uint32Array, color: string): Uint8Array;
					debug(request: string): string;
					free(): void;
				};
			};
			await module.default();
			return module;
		}));
		const session = await test.step('Read and parse theme fixture', () => wasm.evaluateHandle(async (module) => {
			const bytes = new Uint8Array(await (await fetch('/__theme.sdocx')).arrayBuffer());
			return new module.DocumentSession(bytes);
		})).catch(async (error) => {
			await wasm.dispose();
			throw error;
		});
		try {
			const pages = await test.step('Inspect physical pages', () => session.evaluate(session =>
				session.inspection().layout.pages.map(({ source_page_index, page }) => ({
					sourcePage: source_page_index,
					hasImages: page.objects.some(({ content }) =>
						content.Element?.Image || content.Element?.TextBox?.object_spans?.some(span => span.object_type === 'Image')
					),
					hasMarker4: page.objects.some(({ content }) => content.Stroke?.rendering?.pen_name?.endsWith('.Marker4'))
				}))
			));
			expect(pages, 'Visible pages in Samsung reference PDF').toHaveLength(pageCount);
			for (const [pageIndex, { sourcePage, hasImages, hasMarker4 }] of pages.entries()) {
				const expectedImageCount = expectedImageCounts?.[pageIndex];
				const expectImages = expectedImageCount === undefined ? hasImages : expectedImageCount > 0;
				let original: ThemeVectors | undefined;
				for (const mode of ['auto', 'light', 'dark']) {
					const row = await test.step(`Page ${pageIndex + 1}, ${mode}`, async () => {
						const svg = await test.step('Render exported SVG', () => session.evaluate((session, { pageIndex, mode }) => session.render_svg(pageIndex, mode), { pageIndex, mode }));
						const replay = await test.step('Render replay SVG', () => session.evaluate((session, { sourcePage, mode }) =>
							JSON.parse(session.debug(JSON.stringify({ kind: 'replay-svg', page: sourcePage, colorMode: mode }))) as { svg: string; defaultInk: string },
							{ sourcePage, mode }));
						const normalPixels = await test.step('Decode and rasterize exported SVG', () => page.evaluateHandle(rasterizeSvg, svg));
						try {
							const replayPixels = await test.step('Decode and rasterize replay SVG', () => page.evaluateHandle(rasterizeSvg, replay.svg));
							try {
								const pixels = await test.step('Compare replay pixels and visible ink', () => normalPixels.evaluate((normal, { replay, mode }) => {
									let changed = 0, visible = 0;
									const paper = mode === 'dark' ? 37 : 252;
									for (let i = 0; i < normal.length; i += 4) {
										if ([0, 1, 2, 3].some(c => normal[i + c] !== replay[i + c])) changed++;
										if ([0, 1, 2].some(c => Math.abs(normal[i + c] - paper) > 40)) visible++;
									}
									return { changed, visible };
								}, { replay: replayPixels, mode }));
								const vectors = await test.step('Inspect SVG vectors and assets', () => page.evaluate(svg => {
									const xml = new DOMParser().parseFromString(svg, 'image/svg+xml');
									return {
										background: xml.querySelector('rect')?.getAttribute('fill'),
										images: [...xml.querySelectorAll('image')].map(image => image.getAttribute('href')),
										filters: xml.querySelectorAll('filter').length,
										paths: [...xml.querySelectorAll('path')].map(path => path.getAttribute('d'))
									};
								}, svg));
								const pdf = await test.step('Render PDF', () => session.evaluate((session, { pageIndex, mode }) =>
									Array.from(session.render_pdf_pages(new Uint32Array([pageIndex]), mode)), { pageIndex, mode }));
								return { svg, defaultInk: replay.defaultInk, ...pixels, ...vectors, pdf };
							} finally { await replayPixels.dispose(); }
						} finally { await normalPixels.dispose(); }
					});
					await test.step(`Verify page ${pageIndex + 1}, ${mode}`, async () => {
						original ??= row;
						expect(row.background).toBe(mode === 'dark' ? '#252525' : '#fcfcfc');
						expect(row.defaultInk).toBe(mode === 'dark' ? '#ffffff' : '#1a1a1a');
						expect(row.changed, 'Replay and exported SVG pixels').toBe(0);
						expect(row.visible, 'Content distinguishable from paper').toBeGreaterThan(0);
						expect(row.filters).toBe(0);
						expect(row.images).toEqual(original.images);
						if (expectedImageCount !== undefined) expect(row.images, 'SVG image placements').toHaveLength(expectedImageCount);
						else if (expectImages) expect(row.images.length).toBeGreaterThan(0);
						else expect(row.images).toHaveLength(0);
						expect(row.paths, 'Theme must not change vector geometry').toEqual(original.paths);
						const pdf = await PDFDocument.load(new Uint8Array(row.pdf));
						expect(pdf.getPageCount()).toBe(1);
						const dictionaries = pdfObjectText(pdf).dictionaries();
						if (mixedShapes) {
							const penLayers = pdfImageLayers(pdf);
							expect(penLayers).toHaveLength(2);
							for (const layer of penLayers) {
								expect(layer.mask).toBeDefined();
								expect(layer.width).toBe(referenceInk[0].width);
								expect(layer.height).toBe(referenceInk[0].height);
							}
						} else if (marker4Fixture) expectPdfImageLayers(pdf, referenceInk);
						else if (expectImages) expect(dictionaries).toContain('/Subtype /Image');
						else expect(dictionaries).not.toContain('/Subtype /Image');
						const contents = pdf.context.enumerateIndirectObjects().map(([, value]) => value)
							.filter((v): v is PDFRawStream => v instanceof PDFRawStream && v.dict.get(PDFName.of('Subtype'))?.toString() !== '/Image')
							.map(v => Buffer.from(decodePDFRawStream(v).decode()).toString('latin1')).join('\n');
						expect(contents).toMatch(mode === 'dark' ? /0\.145\d+ g\b/ : /0\.988\d+ g\b/);
						if (marker4Fixture || hasMarker4) expect(dictionaries).toContain(mode === 'dark' ? '/BM /Lighten' : '/BM /Darken');
						await testInfo.attach(`page-${pageIndex + 1}-${mode}.svg`, { body: row.svg, contentType: 'image/svg+xml' });
					});
				}
			}
		} finally {
			try { await session.evaluate(session => session.free()); }
			finally { await session.dispose(); await wasm.dispose(); }
		}
	});
}
