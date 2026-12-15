import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { PDFDocument } from 'pdf-lib';
import { dottedCalibrationNotebook, externalNotebook } from '../fixtures/optional-notebooks';
import { viewerNotebook } from '../fixtures/pdf-note';
import { test, expect, type Page } from '../fixtures/browser';

function denseReplayNotebook() {
	const file = externalNotebook('SDOCX_DEBUG_FIXTURE');
	test.slow();
	return file;
}

function replayNotebook() {
	return process.env.SDOCX_DEBUG_FIXTURE ? denseReplayNotebook() : viewerNotebook();
}

async function captureViewerBlobs(page: Page) {
	await page.evaluate(() => {
		const blobs = new Map<string, Blob>();
		const create = URL.createObjectURL.bind(URL);
		URL.createObjectURL = value => {
			const url = create(value);
			if (value instanceof Blob) blobs.set(url, value);
			return url;
		};
		Object.assign(window, { viewerBlobs: blobs });
	});
}

async function openReplay(page: Page, notebook: string | ReturnType<typeof viewerNotebook>) {
	await page.locator('input[type=file]').setInputFiles(notebook);
	await page.getByRole('button', { name: 'Debugger', exact: true }).click();
	await expect(page.getByRole('button', { name: 'Play', exact: true })).toBeEnabled({ timeout: 60_000 });
}

async function restartReplay(page: Page) {
	await page.getByRole('button', { name: 'Restart replay', exact: true }).click();
	const vector = page.locator('[data-replay-overlay] .vector-page > svg');
	await expect(vector).toHaveAttribute('data-render-version', /.+/);
	return vector;
}

async function closeDebugger(page: Page) {
	await page.getByRole('button', { name: 'Close debugger', exact: true }).click();
	await expect(page.getByRole('complementary', { name: 'File debugger', exact: true })).toHaveCount(0);
}

test.beforeEach(async ({ page }) => {
	await page.route('https://rybbit.twango.dev/api/script.js', (r) =>
		r.fulfill({ body: '' })
	);
});
test('V14 fountain SVG paints the brightest stamp in either order when loaded as an image', async ({ page }, testInfo) => {
	const handwriting = fileURLToPath(
		new URL('../../../crates/sdocx/tests/fixtures/native/itest_pens/fountain-v14.sdocx', import.meta.url)
	);
	await page.goto('/');
	await openReplay(page, handwriting);
	const vector = await restartReplay(page);
	const result = await vector.evaluate(async (element) => {
		const parsed = new DOMParser().parseFromString(element.outerHTML, 'image/svg+xml');
		const filter = [...parsed.querySelectorAll('filter')].find(node => node.querySelector('feColorMatrix'));
		if (!filter) throw new Error('Fixture must contain shaded V14 fountain ink');
		const source = parsed.querySelector(`[filter="url(#${filter.id})"]`);
		const stroke = source?.closest('[data-replay-stroke]');
		if (!stroke) throw new Error('Fountain colorizer has no replay stroke');
		const svg = parsed.documentElement.cloneNode(false) as SVGSVGElement;
		const size = 128;
		svg.setAttribute('width', String(size));
		svg.setAttribute('height', String(size));
		const region = ['x', 'y', 'width', 'height'].map(name => Number(filter.getAttribute(name)));
		if (!region.every(Number.isFinite) || region[2] <= 0 || region[3] <= 0) {
			throw new Error('Fountain filter has no finite paint region');
		}
		svg.setAttribute('viewBox', region.join(' '));
		svg.append(stroke.cloneNode(true));
		// Isolate the production stroke without synthesizing or dropping its resources.
		const ids = new Set([...svg.querySelectorAll('[id]')].map(node => node.id));
		for (const node of svg.querySelectorAll('*')) {
			for (const attribute of node.attributes) {
				const references = [...attribute.value.matchAll(/url\(['"]?#([^)'"\s]+)['"]?\)/g)].map(match => match[1]);
				if (attribute.localName === 'href' && attribute.value.startsWith('#')) references.push(attribute.value.slice(1));
				for (const id of references) {
					if (!ids.has(id)) throw new Error(`Isolated fountain resource ${id} is missing`);
				}
			}
		}
		svg.removeAttribute('style');
		for (const node of svg.querySelectorAll<SVGElement>('[style]')) {
			node.style.removeProperty('display');
		}
		const serializer = new XMLSerializer();
		const canvas = document.createElement('canvas');
		canvas.width = canvas.height = size;
		const context = canvas.getContext('2d', { willReadFrequently: true })!;
		async function alphaAtEachPixel(markup: string) {
			const url = URL.createObjectURL(new Blob([markup], { type: 'image/svg+xml' }));
			try {
				const image = new Image();
				image.src = url;
				await image.decode();
				context.clearRect(0, 0, size, size);
				context.drawImage(image, 0, 0);
				return context.getImageData(0, 0, size, size).data.filter((_, i) => i % 4 === 3);
			} finally {
				URL.revokeObjectURL(url);
			}
		}
		const isolated = serializer.serializeToString(svg);
		const wholeStroke = await alphaAtEachPixel(isolated);
		const stamps = [...svg.querySelectorAll<SVGElement>('[data-replay-part]')];
		const [first, second] = stamps;
		const layer = first?.parentElement;
		if (!layer || second?.parentElement !== layer) throw new Error('Expected two fountain stamps in one layer');
		stamps.forEach(stamp => stamp.remove());
		const coverage = (...order: SVGElement[]) => {
			layer.append(...order);
			const markup = serializer.serializeToString(svg);
			order.forEach(stamp => stamp.remove());
			return alphaAtEachPixel(markup);
		};
		const firstAlpha = await coverage(first);
		const secondAlpha = await coverage(second);
		const overlap = firstAlpha.findIndex((alpha, i) => alpha === 255 && secondAlpha[i] > 32 && secondAlpha[i] < 224);
		if (overlap < 0) throw new Error('Expected a shaded stamp over a fully opaque stamp');
		const forward = await coverage(first, second);
		const reverse = await coverage(second, first);
		second.style.mixBlendMode = 'normal';
		const unblended = await coverage(first, second);
		return {
			isolated,
			wholeStroke: wholeStroke[overlap],
			bright: firstAlpha[overlap],
			shaded: secondAlpha[overlap],
			unblended: unblended[overlap],
			forward: forward[overlap],
			reverse: reverse[overlap]
		};
	});
	await testInfo.attach('isolated-fountain.svg', {
		body: result.isolated,
		contentType: 'image/svg+xml'
	});
	expect(result.wholeStroke).toBe(result.bright);
	expect(result.unblended).toBe(result.shaded);
	expect(result.forward).toBe(result.bright);
	expect(result.reverse).toBe(result.bright);
});
test('debugger exposes physical pages, metadata and original source bytes', async ({
	page
}) => {
	const fixture = viewerNotebook();
	const errors: string[] = [];
	page.on('pageerror', (e) => errors.push(e.message));
	await page.goto('/');
	await page.locator('input[type=file]').setInputFiles(fixture);
	await page.getByRole('button', { name: 'Debugger', exact: true }).click();
	await expect(
		page.getByRole('heading', { name: 'Stored pages' })
	).toBeVisible();
	await page.getByRole('button', { name: /Page 1 ·/ }).click();
	await expect(
		page.getByRole('button', { name: /Layer 0/ }).first()
	).toBeVisible();
	await page.getByRole('button', { name: 'Original file bytes' }).click();
	await expect(page.locator('.hex')).toContainText('50 4b 03 04');
	await page.getByLabel('Byte offset').fill('16');
	await page.getByLabel('Byte offset').press('Tab');
	await expect(page.locator('.hex')).toContainText('00000010');
	await page.getByRole('button', { name: 'Tree', exact: true }).click();
	await page
		.getByRole('button', { name: 'Document metadata & diagnostics' })
		.click();
	await page.getByRole('button', { name: /Properties \(/ }).click();
	await expect(
		page.getByRole('button', { name: /diagnostics \(/ })
	).toBeVisible();
	await closeDebugger(page);
	await page.setViewportSize({ width: 390, height: 844 });
	await page.locator('input[type=file]').setInputFiles(fixture);
	await page.getByRole('button', { name: 'Debugger', exact: true }).click();
	await expect(page.getByLabel('Debugger page')).toBeVisible();
	await page.getByRole('button', { name: 'Tree', exact: true }).click();
	await expect(page.getByLabel('Search file tree')).toBeVisible();
	await page.getByRole('button', { name: 'Original file bytes' }).click();
	await expect(page.locator('.hex')).toContainText('50 4b 03 04');
	expect(errors).toEqual([]);
});
test('handwriting replay scrubs and selects source samples', async ({
	page
}) => {
	const handwriting = replayNotebook();
	const errors: string[] = [];
	page.on('pageerror', (e) => errors.push(e.message));
	await page.goto('/');
	await openReplay(page, handwriting);
	await restartReplay(page);
	await page.getByRole('button', { name: 'Next stroke' }).click();
	await expect(
		page.getByRole('heading', { name: /Stroke samples/ })
	).toBeVisible();
	await expect(page.locator('.hex')).toContainText('0000');
	await page.getByTitle('Sample 0', { exact: true }).click();
	await page.getByRole('button', { name: 'Play', exact: true }).click();
	await expect(
		page.getByRole('button', { name: 'Pause', exact: true })
	).toBeVisible();
	await page.getByRole('button', { name: 'Pause', exact: true }).click();
	await page.getByLabel('Playback speed').selectOption('2');
	await closeDebugger(page);
	expect(errors).toEqual([]);
});
test('dense replay measures frame cadence and releases browser resources', async ({
	page,
	browserName
}, testInfo) => {
	test.skip(
		browserName !== 'chromium',
		'Chromium with local dense fixture required'
	);
	const handwriting = denseReplayNotebook();
	await page.goto('/');
	await page.evaluate(() => {
		const live = new Set<string>();
		const create = URL.createObjectURL.bind(URL),
			revoke = URL.revokeObjectURL.bind(URL);
		URL.createObjectURL = (object) => {
			const url = create(object);
			live.add(url);
			return url;
		};
		URL.revokeObjectURL = (url) => {
			live.delete(url);
			revoke(url);
		};
		Object.assign(window, { debuggerLiveUrls: live });
	});
	await openReplay(page, handwriting);
	await page
		.getByLabel('Replay position')
		.evaluate((element: HTMLInputElement) => {
			element.value = String(Number(element.max) * 0.75);
			element.dispatchEvent(new Event('input', { bubbles: true }));
		});
	// Let the completed-stroke cache settle before measuring continuous playback.
	await page.evaluate(
		() =>
			new Promise((resolve) =>
				requestAnimationFrame(() => requestAnimationFrame(resolve))
			)
	);
	await page.getByRole('button', { name: 'Play', exact: true }).click();
	const frames = await page.evaluate(async () => {
		const values: number[] = [];
		let last = performance.now();
		for (let i = 0; i < 120; i++) {
			await new Promise(requestAnimationFrame);
			const now = performance.now();
			values.push(now - last);
			last = now;
		}
		return values.slice(5).sort((a, b) => a - b);
	});
	await page.getByRole('button', { name: 'Pause', exact: true }).click();
	const vector = page.locator('[data-replay-overlay] .vector-page > svg');
	await expect(vector).toHaveAttribute('data-render-version', /.+/);
	const metrics = {
		medianFrameMs: frames[Math.floor(frames.length * 0.5)],
		p95FrameMs: frames[Math.floor(frames.length * 0.95)],
		vectorNodes: await vector.locator('*').count(),
		canvasCount: await page.locator('[data-replay-overlay] canvas').count()
	};
	expect(metrics.canvasCount).toBe(0);
	console.log('Debugger dense replay', JSON.stringify(metrics));
	await testInfo.attach('replay-metrics', {
		body: JSON.stringify(metrics, null, 2),
		contentType: 'application/json'
	});
	await page
		.getByRole('button', { name: 'Back to library', exact: true })
		.click();
	await expect(page.locator('[data-replay-overlay] canvas')).toHaveCount(0);
	await expect(page.locator('article.note img')).toHaveCount(1);
	await expect.poll(() => page.evaluate(() => {
		const live = (window as unknown as { debuggerLiveUrls: Set<string> }).debuggerLiveUrls;
		const thumbnails = new Set(Array.from(document.querySelectorAll<HTMLImageElement>('article.note img'), (image) => image.src));
		return [...live].filter((url) => !thumbnails.has(url));
	})).toEqual([]);
	await page.getByRole('searchbox', { name: 'Search notes' }).fill('no matching note');
	await expect.poll(() => page.evaluate(() => (window as unknown as { debuggerLiveUrls: Set<string> }).debuggerLiveUrls.size)).toBe(0);
});

test('sidebar preserves the viewer images, camera and gesture cache', async ({
	page
}) => {
	const handwriting = replayNotebook();
	await page.goto('/');
	await page.locator('input[type=file]').setInputFiles(handwriting);
	const image = page.locator(
		'[data-page-index="0"] img[data-page-zoom-target]'
	);
	await expect(image).toBeVisible({ timeout: 60000 });
	await image.evaluate((image: HTMLImageElement) => image.decode());
	await expect
		.poll(() =>
			page
				.locator('[data-page-index="0"] [data-gesture-preview]')
				.evaluate((canvas: HTMLCanvasElement) => canvas.width)
		)
		.toBeGreaterThan(0);
	await page
		.getByRole('button', { name: 'Zoom and page fit', exact: true })
		.click();
	await page.getByRole('menuitem', { name: 'Fit width', exact: true }).click();
	const zoom = await page.locator('.page-stack').getAttribute('data-zoom');
	const before = await image.evaluate((element) => {
		Object.assign(window, {
			retainedViewerImage: element,
			retainedGestureCanvas: element.parentElement?.querySelector(
				'[data-gesture-preview]'
			)
		});
		return element.getAttribute('src');
	});
	await page.getByRole('button', { name: 'Debugger', exact: true }).click();
	await expect(
		page.getByRole('complementary', { name: 'File debugger', exact: true })
	).toBeVisible();
	await expect(
		page.getByRole('button', { name: 'Zoom and page fit', exact: true })
	).toBeVisible();
	await expect(page.locator('[data-replay-overlay] canvas')).toHaveCount(0);
	await expect(image).toHaveAttribute('src', before!);
	await expect(page.locator('.page-stack')).toHaveAttribute('data-zoom', zoom!);
	expect(
		await image.evaluate(
			(element) =>
				element ===
				(window as unknown as { retainedViewerImage: Element })
					.retainedViewerImage
		)
	).toBe(true);
	expect(
		await page
			.locator('[data-page-index="0"] [data-gesture-preview]')
			.evaluate(
				(element) =>
					element ===
					(window as unknown as { retainedGestureCanvas: Element })
						.retainedGestureCanvas
			)
	).toBe(true);
	await expect(
		page.getByRole('button', { name: 'Play', exact: true })
	).toBeEnabled();
	const vector = await restartReplay(page);
	await expect(vector).toBeVisible();
	await expect(image).toHaveCSS('visibility', 'hidden');
	await page.locator('.canvas-wrap').evaluate((element) => {
		element.dispatchEvent(
			new WheelEvent('wheel', {
				deltaY: -10,
				ctrlKey: true,
				cancelable: true,
				bubbles: true,
				clientX: 500,
				clientY: 300
			})
		);
	});
	await expect(
		page.locator('[data-page-index="0"] [data-gesture-preview]')
	).toHaveCSS('display', 'none');
	await expect(image).toHaveAttribute('src', before!);
	await closeDebugger(page);
	await expect(page.locator('[data-replay-overlay]')).toHaveCount(0);
	await expect(image).toHaveCSS('visibility', 'visible');
	expect(
		await image.evaluate(
			(element) =>
				element ===
				(window as unknown as { retainedViewerImage: Element })
					.retainedViewerImage
		)
	).toBe(true);
	await expect(
		page.locator('[data-page-index="0"] [data-gesture-preview]')
	).toHaveCount(1);
});

test('sidebar and existing page navigation stay synchronized', async ({
	page
}) => {
	const fixture = viewerNotebook();
	await page.goto('/');
	await page.locator('input[type=file]').setInputFiles(fixture);
	await page.getByRole('button', { name: 'Debugger', exact: true }).click();
	await expect(page.getByLabel('Page number', { exact: true })).toBeEnabled();
	await page.getByLabel('Page number', { exact: true }).fill('3');
	await page.getByLabel('Page number', { exact: true }).press('Enter');
	await page.getByLabel('Page number', { exact: true }).press('Tab');
	await expect(page.getByLabel('Debugger page')).toHaveValue('2');
	await page.getByLabel('Debugger page').selectOption('1');
	await expect(page.getByLabel('Page number', { exact: true })).toHaveValue(
		'2'
	);
	await page.getByLabel('Debugger page').selectOption('5');
	await expect(
		page.getByText('This stored page has no visible preview.')
	).toBeVisible();
	await expect(page.getByLabel('Page number', { exact: true })).toHaveValue(
		'2'
	);
	await closeDebugger(page);
	await expect(page.getByAltText('Rendered preview of page 5')).toBeAttached();
	await page.getByRole('button', { name: 'Export document', exact: true }).click();
	const dialog = page.getByRole('dialog', { name: 'Export document' });
	await expect(dialog.getByRole('radio', { name: 'All pages · 5' })).toBeChecked();
	const started = page.waitForEvent('download');
	await dialog.getByRole('button', { name: 'Download PDF', exact: true }).click();
	const download = await started;
	expect(download.suggestedFilename()).toBe('viewer-pages.pdf');
	const pdf = await PDFDocument.load(await readFile((await download.path())!));
	expect(pdf.getPageCount()).toBe(5);
});

test('dense vector scrubbing preserves state across reverse seeks', async ({ page }, testInfo) => {
	const handwriting = denseReplayNotebook();
	await page.goto('/');
	await captureViewerBlobs(page);
	await openReplay(page, handwriting);
	const vector = await restartReplay(page);
	const metrics = await page.evaluate(async () => {
		const slider = document.querySelector<HTMLInputElement>('[aria-label="Replay position"]')!;
		const root = document.querySelector<SVGSVGElement>('[data-replay-overlay] .vector-page > svg')!;
		const seek = async (fraction: number) => {
			const start = performance.now();
			slider.value = String(Math.floor(Number(slider.max) * fraction));
			slider.dispatchEvent(new Event('input', { bubbles: true }));
			for (let i = 0; i < 120; i++) {
				await new Promise(requestAnimationFrame);
				if (root.dataset.renderVersion === slider.value) {
					await new Promise(requestAnimationFrame);
					return performance.now() - start;
				}
			}
			throw new Error(JSON.stringify({ wanted: slider.value, previous: root.dataset.renderVersion, connected: root.isConnected, current: document.querySelector<SVGSVGElement>('[data-replay-overlay] .vector-page > svg')?.dataset.renderVersion }));
		};
		await seek(0.5);
		const state = () => {
			const copy = root.cloneNode(true) as SVGSVGElement;
			for (const node of copy.querySelectorAll<SVGElement>('[style]')) {
				if (node.style.cssText) node.setAttribute('style', node.style.cssText);
				else node.removeAttribute('style');
			}
			return copy.outerHTML;
		};
		const expected = state();
		const times = [];
		for (const fraction of [0.95, 0.2, 0.8, 0.1, 1]) {
			times.push(await seek(fraction));
		}
		const copy = root.cloneNode(true) as SVGSVGElement;
		copy.removeAttribute('style');
		const url = URL.createObjectURL(new Blob([new XMLSerializer().serializeToString(copy)], { type: 'image/svg+xml' }));
		const viewer = document.querySelector<HTMLImageElement>('img[data-page-zoom-target]')!;
		const baselineBlob = (window as unknown as { viewerBlobs: Map<string, Blob> }).viewerBlobs.get(viewer.currentSrc);
		if (!baselineBlob) throw new Error('Viewer source SVG was not captured');
		const baselineSvg = new DOMParser().parseFromString(await baselineBlob.text(), 'image/svg+xml');
		const filters = (svg: ParentNode) => [...svg.querySelectorAll('filter')].map(filter =>
			[filter, ...filter.querySelectorAll('*')].map(node => ({
				tag: node.localName,
				attributes: [...node.attributes].map(attribute => [attribute.name, attribute.value]).sort(([a], [b]) => a.localeCompare(b))
			}))
		);
		let sameCompletedPixels: boolean;
		try {
			const image = new Image(); image.src = url; await image.decode();
			const baseline = new Image(); baseline.src = viewer.currentSrc; await baseline.decode();
			const canvas = document.createElement('canvas');
			canvas.width = 462; canvas.height = Math.round(462 * image.naturalHeight / image.naturalWidth);
			const ctx = canvas.getContext('2d')!;
			ctx.drawImage(baseline, 0, 0, canvas.width, canvas.height);
			const expected = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
			ctx.clearRect(0, 0, canvas.width, canvas.height);
			ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
			const actual = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
			sameCompletedPixels = actual.every((value, i) => value === expected[i]);
		} finally { URL.revokeObjectURL(url); }
		await seek(0.5);
		return {
			sameCompletedPixels,
			sameVectors: state() === expected,
			sameRoot: root === document.querySelector('[data-replay-overlay] .vector-page > svg'),
			medianSeekMs: times.sort((a, b) => a - b)[Math.floor(times.length / 2)],
			maxSeekMs: Math.max(...times),
			gradients: root.querySelectorAll('linearGradient').length,
			images: root.querySelectorAll('image').length,
			filters: root.querySelectorAll('filter').length,
			expectedFilters: baselineSvg.querySelectorAll('filter').length,
			sameFilterDefinitions: JSON.stringify(filters(root)) === JSON.stringify(filters(baselineSvg)),
			unsupportedFilterPrimitives: [...root.querySelectorAll('filter > *')].filter(node => node.localName !== 'feColorMatrix').length
		};
	});
	console.log('Vector scrubbing', JSON.stringify(metrics));
	await testInfo.attach('vector-scrubbing-metrics', { body: JSON.stringify(metrics), contentType: 'application/json' });
	expect(metrics.sameCompletedPixels).toBe(true);
	expect(metrics.sameVectors).toBe(true);
	expect(metrics.sameRoot).toBe(true);
	expect(metrics.gradients).toBeGreaterThan(0);
	expect(metrics.images).toBe(0);
	expect(metrics.expectedFilters).toBeGreaterThan(0);
	expect(metrics.sameFilterDefinitions).toBe(true);
	expect(metrics.unsupportedFilterPrimitives).toBe(0);
	await expect(page.locator('[data-replay-overlay] canvas')).toHaveCount(0);
	await closeDebugger(page);
	await expect(vector).toHaveCount(0);
});

test.describe('vector replay at high screen density', () => {
	test.use({ deviceScaleFactor: 2 });
	test('retains vector geometry through zoom and scrolling', async ({ page }) => {
		const handwriting = replayNotebook();
		const errors: string[] = [];
		page.on('pageerror', error => errors.push(error.message));
		const { vector, geometry, initial } = await test.step('Prepare high-density vector replay', async () => {
			await page.goto('/');
			await openReplay(page, handwriting);
			await page.getByLabel('Replay position').evaluate((input: HTMLInputElement) => {
				input.value = String(Math.floor(Number(input.max) * 0.9));
				input.dispatchEvent(new Event('input', { bubbles: true }));
			});
			const vector = page.locator('[data-replay-overlay] .vector-page > svg');
			await expect(vector).toHaveAttribute('data-render-version', /.+/);
			const geometry = await vector.innerHTML();
			const initial = (await vector.boundingBox())!;
			return { vector, geometry, initial };
		});
		await test.step('Zoom replay to 400% and verify its size', async () => {
			await page.getByRole('button', { name: 'Zoom and page fit', exact: true }).click();
			await page.getByRole('menuitem', { name: '400%', exact: true }).click();
			await expect.poll(async () => (await vector.boundingBox())!.width).toBeGreaterThan(initial.width * 4);
		});
		await test.step('Scroll replay and verify its position', async () => {
			await page.locator('.canvas-wrap').evaluate(element => { element.scrollTop = 0; element.scrollLeft = 0; });
			const before = (await vector.boundingBox())!.y;
			await page.locator('.canvas-wrap').evaluate(element => { element.scrollTop += 450; });
			await expect.poll(async () => (await vector.boundingBox())!.y).toBeLessThan(before - 400);
		});
		await test.step('Verify unchanged vector geometry without a canvas overlay', async () => {
			expect(await vector.innerHTML()).toBe(geometry);
			await expect(page.locator('[data-replay-overlay] canvas')).toHaveCount(0);
		});
		expect(errors).toEqual([]);
	});
});

test('dotted fixture shares native geometry between the viewer and replay', async ({ page }) => {
	const shapes = dottedCalibrationNotebook();
	const errors: string[] = [];
	page.on('pageerror', (error) => errors.push(error.message));
	await page.goto('/');
	await captureViewerBlobs(page);
	await page.locator('input[type=file]').setInputFiles(shapes);
	const viewer = page.locator(
		'[data-page-index="0"] img[data-page-zoom-target]'
	);
	await expect(viewer).toBeVisible({ timeout: 60000 });
	await expect(page.locator('img[data-page-zoom-target]')).toHaveCount(1);
	await expect
		.poll(() =>
			viewer.evaluate(
				(image: HTMLImageElement) => image.complete && image.naturalWidth > 0
			)
		)
		.toBe(true);
	const svg = await viewer.evaluate((image: HTMLImageElement) =>
		(
			window as unknown as { viewerBlobs: Map<string, Blob> }
		).viewerBlobs
			.get(image.src)!
			.text()
	);
	const exported = await page.evaluate(svg => {
		const document = new DOMParser().parseFromString(svg, 'image/svg+xml');
		const paths = [...document.querySelectorAll<SVGPathElement>('path:not([data-page-template])')];
		const template = document.querySelector('[data-page-template="dots"]')!;
		return {
			template: Object.fromEntries([...template.attributes].map(attribute => [attribute.name, attribute.value])),
			starts: paths.map(path => { const point = path.getPointAtLength(0); return [point.x, point.y]; })
		};
	}, svg);
	const savedShapeStarts = [
		[466.0503845214844, 403.8978271484375],
		[678.822021484375, 398.5047912597656]
	];
	for (const [x, y] of savedShapeStarts) {
		expect(exported.starts.some(([actualX, actualY]) => Math.abs(actualX - x) < 0.001 && Math.abs(actualY - y) < 0.001)).toBe(true);
	}
	await page.getByRole('button', { name: 'Debugger', exact: true }).click();
	await expect(page.getByLabel('Debugger page').locator('option')).toHaveCount(
		2
	);
	await expect(
		page.getByRole('button', { name: 'Play', exact: true })
	).toBeEnabled();
	const background = await restartReplay(page);
	const replayBackground = await background.evaluate(element => {
		const template = element.querySelector('[data-page-template="dots"]')!;
		return {
			template: Object.fromEntries([...template.attributes].map(attribute => [attribute.name, attribute.value])),
			paths: [...element.querySelectorAll('path:not([data-page-template])')].filter(path => !path.closest('[data-replay-stroke]')).length,
			strokes: element.querySelectorAll('[data-replay-stroke]').length,
			stamps: element.querySelectorAll('[data-replay-part]').length
		};
	});
	expect(replayBackground.template).toEqual(exported.template);
	expect(replayBackground.paths).toBe(6);
	// This calibration page has 77 V16 strokes and 3,777 native geometry instances.
	expect(replayBackground.strokes).toBe(77);
	expect(replayBackground.stamps).toBe(3777);
	const pixels = await background.evaluate(async element => {
		const copy = element.cloneNode(true) as SVGSVGElement;
		copy.removeAttribute('style');
		const svg = new XMLSerializer().serializeToString(copy);
		const url = URL.createObjectURL(new Blob([svg], { type: 'image/svg+xml' }));
		try {
			const image = new Image(); image.src = url; await image.decode();
			const canvas = document.createElement('canvas');
			canvas.width = image.naturalWidth; canvas.height = image.naturalHeight;
			const context = canvas.getContext('2d')!;
			context.drawImage(image, 0, 0);
			return {
				dot: Array.from(context.getImageData(917, 1054, 1, 1).data),
				margin: Array.from(context.getImageData(917, 20, 1, 1).data)
			};
		} finally { URL.revokeObjectURL(url); }
	});
	expect(pixels.dot[3]).toBe(255);
	expect(pixels.dot[0]).toBeLessThan(225);
	expect(pixels.margin).toEqual([252, 252, 252, 255]);
	await page.getByRole('button', { name: 'Next stroke' }).click();
	await expect(
		page.getByRole('heading', { name: /Stroke samples/ })
	).toBeVisible();
	await page.getByRole('button', { name: /Properties \(/ }).click();
	await page.getByRole('button', { name: /rendering \(/ }).click();
	await expect(page.getByText('reconstructed', { exact: true })).toBeVisible();
	await page.getByLabel('Debugger page').selectOption('1');
	await expect(
		page.getByText('This stored page has no visible preview.')
	).toBeVisible();
	await expect(page.locator('img[data-page-zoom-target]')).toHaveCount(1);
	expect(errors).toEqual([]);
});
