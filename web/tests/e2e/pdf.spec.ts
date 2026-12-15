import { expect, test, type Page } from '../fixtures/browser';
import { readFile } from 'node:fs/promises';
import { PDFDocument } from 'pdf-lib';
import { pdfObjectText } from '../fixtures/pdf-objects';
import { pdfNote } from '../fixtures/pdf-note';
import type { ConverterRequest } from '../../src/lib/converter/protocol';

declare global {
	interface Window {
		exportPdfGate: { pending: (() => void)[]; release(): void };
	}
}

async function openDocument(page: Page, oversized = false) {
	await page.route('https://rybbit.twango.dev/api/script.js', (route) => route.fulfill({ body: '' }));
	await page.goto('/');
	await page.locator('input[type=file]').setInputFiles({ name: 'vector-note.sdocx', mimeType: 'application/zip', buffer: pdfNote({ oversizedFirstPage: oversized }) });
	await expect(page.getByAltText('Rendered preview of page 2')).toBeAttached();
	await expect(page.getByRole('button', { name: 'Export document', exact: true })).toBeEnabled();
}

for (const scope of ['current', 'all'] as const) {
	test(`PDF exports ${scope} pages with vector paths and original dimensions`, async ({ page, baseURL }) => {
		const localOrigin = new URL(baseURL!).origin;
		const remote: string[] = [];
		const fontRequests: string[] = [];
		page.on('request', (request) => {
			const url = new URL(request.url());
			if (/^https?:$/.test(url.protocol) && url.origin !== localOrigin && url.hostname !== 'rybbit.twango.dev') remote.push(url.href);
			if (url.pathname.startsWith('/pdf-fonts/')) fontRequests.push(url.href);
		});
		await openDocument(page);
		await page.getByRole('radio', { name: 'Dark document mode' }).click();
		await page.getByRole('button', { name: 'Next page' }).click();
		await expect(page.getByRole('textbox', { name: 'Page number' })).toHaveValue('2');
		await page.getByRole('button', { name: 'Export document', exact: true }).click();
		await page.getByLabel('Format', { exact: true }).selectOption('pdf');
		await expect(page.getByRole('radio', { name: 'All pages · 2' })).toBeChecked();
		if (scope === 'current') await page.getByRole('radio', { name: 'Current page · 2' }).check();
		await expect(page.getByLabel('PNG resolution')).toHaveCount(0);
		const started = page.waitForEvent('download');
		await page.getByRole('button', { name: 'Download PDF', exact: true }).click();
		const download = await started;
		expect(download.suggestedFilename()).toBe(scope === 'all' ? 'vector-note.pdf' : 'vector-note-page-002.pdf');
		const pdf = await PDFDocument.load(await readFile((await download.path())!));
		const objects = pdfObjectText(pdf);
		const contents = objects.decodedStreams();
		expect(pdf.getPages().map((page) => page.getSize())).toEqual(scope === 'all'
			? [{ width: 300, height: 600 }, { width: 600, height: 300 }]
			: [{ width: 600, height: 300 }]);
		expect(contents).toContain('30 40 m 150 80 l');
		expect(contents.includes('10 20 m 100 120 l')).toBe(scope === 'all');
		expect(contents).toMatch(/\b1 G\b/); // White stroke from document dark mode.
		const dictionaries = objects.dictionaries();
		expect(dictionaries).not.toContain('/Subtype /Image');
		expect(dictionaries).toContain('/FontFile2');
		expect(dictionaries).toContain('/ToUnicode');
		expect(contents).toContain('<03A9>'); // Unicode mapping for Ω.
		expect(contents).toContain('<00E9>'); // Unicode mapping for é.

		await expect(page.getByRole('dialog').getByText('Download started', { exact: true })).toBeVisible();
		expect(remote).toEqual([]);
		expect(fontRequests, 'Native PDF fonts require no browser fetches').toEqual([]);
	});
}

test('PDF reports unsupported page dimensions without claiming a download', async ({ page }) => {
	await openDocument(page, true);
	await page.getByRole('button', { name: 'Export document', exact: true }).click();
	await page.getByLabel('Format', { exact: true }).selectOption('pdf');
	await page.getByRole('button', { name: 'Download PDF', exact: true }).click();
	await expect(page.getByRole('dialog').getByRole('alert')).toContainText('PDF dimensions');
	await expect(page.getByRole('dialog').getByText('Download started', { exact: true })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Download PDF', exact: true })).toBeEnabled();
	await page.getByRole('radio', { name: 'Custom range' }).check();
	await page.getByRole('textbox', { name: 'Page range' }).fill('2');
	await expect(page.getByRole('button', { name: 'Download PDF', exact: true })).toBeEnabled();
	const started = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Download PDF', exact: true }).click();
	expect((await started).suggestedFilename()).toBe('vector-note-page-002.pdf');
	await expect(page.getByRole('dialog').getByText('Download started', { exact: true })).toBeVisible();
});

test('WASM PDF API validates page, color, fonts and disposed sessions', async ({ page }) => {
	await page.route('https://rybbit.twango.dev/api/script.js', (route) => route.fulfill({ body: '' }));
	await page.goto('/');
	const errors = await page.evaluate(async (bytes) => {
		const module = await import(`${location.origin}/wasm/sdocx_wasm.js`);
		await module.default();
		const session = new module.DocumentSession(new Uint8Array(bytes));
		const message = (task: () => unknown) => {
			try { task(); return ''; } catch (error) { return (error as Error).message; }
		};
		try {
			const selection = Array.from(session.resolve_pages('2, 1–2, 1'));
			const invalidRange = message(() => session.resolve_pages('0'));
			const invalidSubset = message(() => session.render_pdf_pages(new Uint32Array([2]), 'auto'));
			const invalidPage = message(() => session.render_pdf(2, 'auto'));
			const invalidMode = message(() => session.render_pdf(undefined, 'invalid'));
			const invalidFont = message(() => session.add_pdf_font(new Uint8Array([1, 2, 3])));
			session.dispose();
			return { selection, invalidRange, invalidSubset, invalidPage, invalidMode, invalidFont, disposed: message(() => session.render_pdf(undefined, 'auto')) };
		} finally { session.free(); }
	}, [...pdfNote()]);
	expect(errors.selection).toEqual([0, 1]);
	expect(errors.invalidRange).toContain('outside');
	expect(errors.invalidSubset).toContain('out of bounds');
	expect(errors.invalidPage).toContain('out of bounds');
	expect(errors.invalidMode).toContain('color mode');
	expect(errors.invalidFont).toContain('no usable PDF font');
	expect(errors.disposed).toContain('disposed');
});

test('custom ranges validate, retain scope and package original page numbers', async ({ page }) => {
	await page.goto('/');
	await page.locator('input[type=file]').setInputFiles({ name: 'ranges.sdocx', mimeType: 'application/zip', buffer: pdfNote({ threePages: true }) });
	await expect(page.getByAltText('Rendered preview of page 3')).toBeAttached();
	await page.getByRole('button', { name: 'Export document', exact: true }).click();
	const dialog = page.getByRole('dialog');
	await expect(page.getByLabel('Format', { exact: true })).toHaveValue('pdf');
	await expect(page.getByRole('radio', { name: 'All pages · 3' })).toBeChecked();
	await page.getByRole('radio', { name: 'Custom range' }).check();
	const range = page.getByRole('textbox', { name: 'Page range' });
	await range.fill('3-1');
	await expect(range).toHaveAttribute('aria-invalid', 'true');
	await expect(dialog.getByRole('button', { name: 'Download PDF', exact: true })).toBeDisabled();
	await range.fill('3, 1–1, 3');
	await expect(dialog.locator('[data-export-filename]')).toHaveText('ranges-selected.pdf');
	const started = page.waitForEvent('download');
	await dialog.getByRole('button', { name: 'Download PDF', exact: true }).click();
	const download = await started;
	const pdf = await PDFDocument.load(await readFile((await download.path())!));
	expect(pdf.getPages().map((page) => page.getSize())).toEqual([{ width: 300, height: 600 }, { width: 450, height: 450 }]);
	await expect(dialog.getByText('Download started', { exact: true })).toBeVisible();
	await expect(dialog.getByRole('link', { name: 'Star on GitHub' })).not.toBeFocused();
	await page.getByLabel('Format', { exact: true }).selectOption('svg');
	await expect(range).toHaveValue('3, 1–1, 3');
	await expect(dialog.getByText('Download started', { exact: true })).toHaveCount(0);
	await expect(dialog.locator('[data-export-filename]')).toHaveText('ranges-selected-svg.zip');
	const zipped = page.waitForEvent('download');
	await dialog.getByRole('button', { name: 'Download ZIP', exact: true }).click();
	const archive = await zipped;
	const { unzipSync } = await import('fflate');
	expect(Object.keys(unzipSync(await readFile((await archive.path())!)))).toEqual(['ranges-page-001.svg', 'ranges-page-003.svg']);
	await page.getByLabel('Format', { exact: true }).selectOption('json');
	await expect(page.getByRole('radio', { name: 'Custom range' })).toHaveCount(0);
	await expect(page.getByLabel('PNG resolution')).toHaveCount(0);
	await expect(dialog.locator('[data-export-filename]')).toHaveText('ranges.json');
	await page.getByLabel('Format', { exact: true }).selectOption('everything');
	await expect(page.getByLabel('PNG resolution')).toHaveValue('1');
	await page.getByLabel('PNG resolution').selectOption('2');
	await dialog.getByRole('button', { name: 'Close', exact: true }).click();
	await page.getByRole('button', { name: 'Next page', exact: true }).click();
	await page.getByRole('button', { name: 'Export document', exact: true }).click();
	await expect(page.getByLabel('Format', { exact: true })).toHaveValue('pdf');
	await expect(page.getByRole('radio', { name: 'All pages · 3' })).toBeChecked();
	await page.getByLabel('Format', { exact: true }).selectOption('png');
	await expect(page.getByLabel('PNG resolution')).toHaveValue('1');
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(dialog).toBeVisible();
	const bounds = await dialog.boundingBox();
	expect(bounds!.x).toBeGreaterThanOrEqual(0);
	expect(bounds!.x + bounds!.width).toBeLessThanOrEqual(390);
	await page.getByRole('radio', { name: 'Current page · 2' }).check();
	await page.getByLabel('PNG resolution').selectOption('2');
	const pngStarted = page.waitForEvent('download');
	await dialog.getByRole('button', { name: 'Download PNG', exact: true }).click();
	const pngDownload = await pngStarted;
	expect(pngDownload.suggestedFilename()).toBe('ranges-page-002.png');
	const png = await readFile((await pngDownload.path())!);
	expect(png.subarray(0, 8)).toEqual(Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]));
	expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([1600, 800]);
	await page.keyboard.press('Escape');
	await expect(dialog).not.toBeVisible();
	await expect(page.getByRole('button', { name: 'Export document', exact: true })).toBeFocused();
});

test('hiding a busy export keeps the download running', async ({ page }) => {
	await page.addInitScript(() => {
		let released = false;
		const controls = window.exportPdfGate = {
			pending: [] as (() => void)[],
			release() {
				released = true;
				controls.pending.splice(0).forEach(send => send());
			}
		};
		const original = Worker.prototype.postMessage;
		Worker.prototype.postMessage = function(message: ConverterRequest, options?: StructuredSerializeOptions | Transferable[]) {
			const post = original.bind(this);
			const send = () => {
				if (Array.isArray(options)) post(message, options);
				else post(message, options);
			};
			if (!released && message.type === 'exportPdf') controls.pending.push(send);
			else send();
		};
	});
	await openDocument(page);
	await page.getByRole('button', { name: 'Export document', exact: true }).click();
	const started = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Download PDF', exact: true }).click();
	await expect.poll(() => page.evaluate(() => window.exportPdfGate.pending.length)).toBe(1);
	const dialog = page.getByRole('dialog');
	await expect(dialog.getByRole('status')).toContainText('Generating PDF');
	await expect(page.getByLabel('Format', { exact: true })).toBeDisabled();
	await page.keyboard.press('Escape');
	await expect(dialog).not.toBeVisible();
	await page.evaluate(() => window.exportPdfGate.release());
	const download = await started;
	expect(download.suggestedFilename()).toBe('vector-note.pdf');
	const pdf = await PDFDocument.load(await readFile((await download.path())!));
	expect(pdf.getPageCount()).toBe(2);
	await expect(page.getByRole('button', { name: 'Export document', exact: true })).toBeEnabled();
});
