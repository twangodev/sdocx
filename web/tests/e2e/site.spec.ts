import { basename } from 'node:path';
import { sanitizeStem } from '../../src/lib/converter/files';
import { viewerNotebook } from '../fixtures/pdf-note';
import { expect, test, type Locator, type Page } from '../fixtures/browser';

const analyticsScriptUrl = 'https://rybbit.twango.dev/api/script.js';
const zoomAnchor = { x: 500, y: 400 } as const;

test.beforeEach(async ({ page }) => {
	await page.route(analyticsScriptUrl, (route) =>
		route.fulfill({ contentType: 'application/javascript', body: 'window.rybbit = {};' })
	);
});

function collectUnexpectedRemoteRequests(page: Page): string[] {
	const requests: string[] = [];
	page.on('request', (request) => {
		const url = new URL(request.url());
		if (!['http:', 'https:'].includes(url.protocol) || url.hostname === '127.0.0.1') return;
		if (
			request.url() === analyticsScriptUrl &&
			request.method() === 'GET' &&
			request.postData() === null
		) {
			return;
		}
		requests.push(request.url());
	});
	return requests;
}

interface ImagePoint {
	page?: string;
	x: number;
	y: number;
}

async function pinchAtAnchor(
	canvas: Locator,
	deltaY: number,
	anchor: { x: number; y: number } = zoomAnchor
) {
	return canvas.evaluate(
		async (element, gesture) => {
			const pointAtAnchor = () => {
				const hit = document.elementFromPoint(gesture.x, gesture.y);
				const pageAtPoint = hit?.closest<HTMLElement>('[data-page-index]');
				const image =
					hit?.closest<HTMLImageElement>('img') ?? pageAtPoint?.querySelector<HTMLImageElement>('img');
				if (!pageAtPoint || !image) return undefined;
				const bounds = image.getBoundingClientRect();
				return {
					page: pageAtPoint.dataset.pageIndex,
					x: (gesture.x - bounds.left) / bounds.width,
					y: (gesture.y - bounds.top) / bounds.height
				};
			};
			const pointBefore = pointAtAnchor();
			element.dispatchEvent(
				new WheelEvent('wheel', {
					deltaY: gesture.deltaY,
					ctrlKey: true,
					cancelable: true,
					clientX: gesture.x,
					clientY: gesture.y
				})
			);
			await new Promise<void>((resolveFrame) =>
				requestAnimationFrame(() => requestAnimationFrame(() => resolveFrame()))
			);
			const stack = element.querySelector<HTMLElement>('.page-stack');
			return {
				cachedPages: [...element.querySelectorAll<HTMLCanvasElement>('[data-gesture-preview]')]
					.filter((preview) => preview.style.display === 'block').length,
				pointBefore,
				pointDuring: pointAtAnchor(),
				zoom: stack?.dataset.zoom,
				transform: stack ? getComputedStyle(stack).transform : 'none'
			};
		},
		{ ...anchor, deltaY }
	);
}

function expectSameImagePoint(actual: ImagePoint | undefined, expected: ImagePoint | undefined): void {
	expect(expected).toBeDefined();
	expect(actual?.page).toBe(expected?.page);
	expect(actual?.x).toBeCloseTo(expected?.x ?? 0, 2);
	expect(actual?.y).toBeCloseTo(expected?.y ?? 0, 2);
}

async function surfaceCenterOffset(canvas: Locator): Promise<number> {
	return canvas.evaluate((element) => {
		const surface = element.querySelector<HTMLElement>('.page-stack');
		if (!surface) return Infinity;
		const viewport = element.getBoundingClientRect();
		const bounds = surface.getBoundingClientRect();
		return Math.abs((bounds.left + bounds.right) / 2 - (viewport.left + viewport.right) / 2);
	});
}

async function expectSmoothRecenter(canvas: Locator, surface: Locator): Promise<void> {
	await expect(surface).toHaveClass(/recentering/);
	expect(await surfaceCenterOffset(canvas)).toBeGreaterThan(1);
	await expect(surface).not.toHaveClass(/recentering/);
	await expect.poll(() => surfaceCenterOffset(canvas)).toBeLessThan(1);
}

test('library presents local-only imports', async ({ page }) => {
	const remoteRequests = collectUnexpectedRemoteRequests(page);

	await page.goto('/');

	await expect(page).toHaveTitle(/local Samsung Notes converter/i);
	await expect(page.getByRole('heading', { name: /Your notes, in one place/i })).toBeVisible();
	await expect(page.locator('.lede')).toContainText('Files stay in this browser.');
	await expect(page.locator('input[type=file]')).toHaveAttribute('accept', /\.sdocx/);
	const importNotes = page.getByRole('button', { name: 'Import notes', exact: true });
	await expect(importNotes).toHaveCount(1);
	await expect(importNotes).toBeEnabled();
	await expect(page.getByRole('searchbox')).toHaveCount(0);
	await expect(page.getByRole('checkbox')).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Sort notes' })).toHaveCount(0);
	const analyticsScript = page.locator(`head script[src="${analyticsScriptUrl}"]`);
	await expect(analyticsScript).toHaveAttribute('data-site-id', '84f39267b7e1');
	await expect(analyticsScript).toHaveAttribute('defer', '');
	await expect.poll(() => page.evaluate(() => 'rybbit' in window)).toBe(true);
	expect(remoteRequests).toEqual([]);
});

test('dragging a file expands the drop target across the viewport', async ({ page }) => {
	await page.goto('/', { waitUntil: 'networkidle' });
	const dataTransfer = await page.evaluateHandle(() => {
		const transfer = new DataTransfer();
		transfer.items.add(new File(['fixture'], 'dragged.sdocx', { type: 'application/zip' }));
		return transfer;
	});

	await page.locator('body').dispatchEvent('dragenter', { dataTransfer });

	const overlay = page.locator('.drop-overlay');
	await expect(overlay).toBeVisible();
	await expect.poll(() => overlay.evaluate((element) => Number(getComputedStyle(element).opacity))).toBeGreaterThan(0.9);
	await expect(overlay).toContainText('drop .sdocx files to import');
	const bounds = await overlay.boundingBox();
	expect(bounds).not.toBeNull();
	expect(bounds?.x).toBe(0);
	expect(bounds?.y).toBe(0);
	expect(bounds?.width).toBe(page.viewportSize()?.width);
	expect(bounds?.height).toBe(page.viewportSize()?.height);

	await page.locator('body').dispatchEvent('dragleave', { dataTransfer });
	await expect(overlay).toBeHidden();
	expect(await overlay.evaluate((element) => Number(getComputedStyle(element).opacity))).toBeLessThan(0.1);
});

test('theme preference survives a reload', async ({ page }) => {
	await page.goto('/');
	await page.evaluate(() => localStorage.setItem('sdocx-theme', 'light'));
	await page.reload();
	await page.getByRole('button', { name: 'Use dark theme' }).click();
	await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');

	await page.reload();
	await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
});

test('interface motion follows the reduced-motion preference', async ({ page }) => {
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto('/');

	const timings = await page.locator('.library').evaluate((element) => {
		const introStyles = getComputedStyle(element);
		const overlayStyles = getComputedStyle(document.querySelector('.drop-overlay')!);
		return {
			animationSeconds: Number.parseFloat(introStyles.animationDuration),
			animationDelaySeconds: Number.parseFloat(introStyles.animationDelay),
			transitionSeconds: Number.parseFloat(overlayStyles.transitionDuration),
			transitionDelaySeconds: Number.parseFloat(overlayStyles.transitionDelay)
		};
	});

	expect(timings.animationSeconds).toBeLessThan(0.001);
	expect(timings.animationDelaySeconds).toBe(0);
	expect(timings.transitionSeconds).toBeLessThan(0.001);
	expect(timings.transitionDelaySeconds).toBe(0);
});

test('viewer parses, renders, and exports without an upload', async ({ page }, testInfo) => {
	test.skip(testInfo.project.name !== 'chromium', 'One real WASM smoke test is sufficient.');
	const localFixture = process.env.SDOCX_E2E_FIXTURE ?? viewerNotebook();
	const remoteRequests = collectUnexpectedRemoteRequests(page);

	await page.goto('/');
	await page.locator('input[type=file]').setInputFiles(localFixture);

	await expect(page.getByRole('heading', { name: typeof localFixture === 'string' ? '01-basic-test' : 'Viewer controls' })).toBeVisible();
	await expect(page.getByAltText('Rendered preview of page 1')).toBeVisible();
	await expect(page.getByRole('button', { name: 'Invert PDF paper' })).toHaveCount(0);
	const pageStack = page.locator('.page-stack');
	await expect(pageStack.locator('img')).toHaveCount(5);
	const viewerBody = page.locator('.viewer-body');
	const detailsShell = page.locator('.details-shell');
	await expect(page.getByRole('complementary', { name: 'Document information' })).toBeVisible();
	await expect(viewerBody).toHaveClass(/details-open/);
	await expect.poll(() => detailsShell.evaluate((element) => Number(getComputedStyle(element).opacity))).toBeGreaterThan(0.9);
	await expect(page.getByText('No parser warnings', { exact: true })).toBeVisible();
	await expect(page.getByRole('complementary', { name: 'Document upload notification' })).toContainText('Successfully imported');
	await page.getByRole('button', { name: 'Dismiss notification' }).click();
	await page.getByRole('button', { name: 'Document information' }).click();
	await expect(page.getByRole('complementary', { name: 'Document information' })).toHaveCount(0);
	await expect
		.poll(() => detailsShell.evaluate((element) => Number(getComputedStyle(element).opacity)))
		.toBeLessThan(0.01);
	await expect(pageStack).toHaveAttribute('data-zoom', 'page');
	const colorModes = [
		page.getByRole('radio', { name: 'Automatic color mode' }),
		page.getByRole('radio', { name: 'Light document mode' }),
		page.getByRole('radio', { name: 'Dark document mode' })
	];
	for (const mode of colorModes) await expect(mode.locator('svg')).toHaveCount(1);
	await expect(colorModes[0]).toHaveAttribute('data-state', 'on');
	const canvas = page.locator('.canvas-wrap');
	const preview = pageStack.locator('[data-gesture-preview]').first();
	await expect.poll(() => preview.evaluate((element) => (element as HTMLCanvasElement).width)).toBeGreaterThan(0);
	const fitPagePinch = await pinchAtAnchor(canvas, -40);
	expect(fitPagePinch.zoom).not.toBe('page');
	expect(Number(fitPagePinch.zoom)).toBeGreaterThan(0);
	expect(fitPagePinch.transform).not.toBe('none');
	expect(fitPagePinch.cachedPages).toBeGreaterThan(0);
	expectSameImagePoint(fitPagePinch.pointDuring, fitPagePinch.pointBefore);
	await page.waitForTimeout(160);
	await expect(pageStack).toHaveAttribute('data-zoom', fitPagePinch.zoom!);
	await expect(pageStack).not.toHaveClass(/zooming/);
	await expect(preview).toBeHidden();
	await expect(pageStack.locator('img').first()).toBeVisible();
	await expectSmoothRecenter(canvas, pageStack);

	const manualPinch = await pinchAtAnchor(canvas, -20);
	expectSameImagePoint(manualPinch.pointDuring, manualPinch.pointBefore);
	await page.waitForTimeout(160);
	await expect(pageStack).not.toHaveClass(/zooming/);
	await expectSmoothRecenter(canvas, pageStack);

	const zoomMenu = page.getByRole('button', { name: 'Zoom and page fit' });
	await zoomMenu.click();
	await page.getByRole('menuitem', { name: 'Fit page' }).click();
	await expect(pageStack).toHaveAttribute('data-zoom', 'page');
	await page.getByRole('button', { name: 'Zoom in' }).click();
	await expect(pageStack).toHaveAttribute('data-zoom', '125');
	await zoomMenu.click();
	await page.getByRole('menuitem', { name: 'Fit page' }).click();
	await expect(pageStack).toHaveAttribute('data-zoom', 'page');
	await zoomMenu.click();
	await page.getByRole('menuitem', { name: 'Fit width' }).click();
	await expect(pageStack).toHaveAttribute('data-zoom', '100');
	await page.keyboard.press('Control+=');
	await expect(pageStack).toHaveAttribute('data-zoom', '125');
	await page.keyboard.press('Control+-');
	await expect(pageStack).toHaveAttribute('data-zoom', '100');
	await page.keyboard.press('Control+=');
	await expect(pageStack).toHaveAttribute('data-zoom', '125');
	await page.keyboard.press('Control+0');
	await expect(pageStack).toHaveAttribute('data-zoom', '100');
	await canvas.dispatchEvent('wheel', {
		deltaY: -10,
		ctrlKey: true,
		cancelable: true,
		clientX: 500,
		clientY: 400
	});
	await expect(pageStack).toHaveAttribute('data-zoom', '108.3');
	await canvas.dispatchEvent('wheel', {
		deltaY: 10,
		ctrlKey: true,
		cancelable: true,
		clientX: 500,
		clientY: 400
	});
	await expect(pageStack).toHaveAttribute('data-zoom', '100');
	await expect(pageStack).not.toHaveClass(/zooming/);
	await expect(pageStack).not.toHaveClass(/recentering/);

	const pageSelector = page.getByRole('textbox', { name: 'Page number' });
	await pageSelector.fill('1');
	await pageSelector.press('Enter');
	await expect(pageSelector).toHaveValue('1');
	await page.getByRole('button', { name: 'Next page' }).click();
	await expect(pageSelector).toHaveValue('2');
	await page.getByRole('button', { name: 'Previous page' }).click();
	await expect(pageSelector).toHaveValue('1');
	await page.locator('.canvas-wrap').evaluate((element) => (element.scrollTop = element.scrollHeight));
	await expect(pageSelector).toHaveValue('5');
	await expect.poll(() => preview.evaluate((element) => (element as HTMLCanvasElement).width)).toBe(0);
	await pageSelector.fill('1');
	await pageSelector.press('Enter');
	await expect(pageSelector).toHaveValue('1');
	await pageSelector.blur();
	await page.keyboard.press('PageDown');
	await expect(pageSelector).toHaveValue('2');
	await page.keyboard.press('End');
	await expect(pageSelector).toHaveValue('5');
	await page.keyboard.press('Home');
	await expect(pageSelector).toHaveValue('1');

	const exportMenu = page.getByRole('button', { name: 'Export document' });
	await exportMenu.click();
	await expect(page.getByRole('dialog', { name: 'Export document' })).toBeVisible();
	await page.getByLabel('Format', { exact: true }).selectOption('svg');
	await page.getByRole('radio', { name: 'Current page · 1' }).check();

	const downloadStarted = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Download SVG', exact: true }).click();
	const download = await downloadStarted;
	const filename = typeof localFixture === 'string' ? basename(localFixture) : localFixture.name;
	expect(download.suggestedFilename()).toBe(`${sanitizeStem(filename)}-page-001.svg`);
	await expect(page.getByRole('dialog').getByRole('link', { name: 'Star on GitHub' })).toBeVisible();
	await page.getByRole('button', { name: 'Close', exact: true }).click();
	const oldPreview = await preview.elementHandle();
	const oldSource = await pageStack.locator('img').first().getAttribute('src');
	await colorModes[2].click();
	await expect(pageStack.locator('img').first()).not.toHaveAttribute('src', oldSource!);
	await expect.poll(() => oldPreview!.evaluate((element) => (element as HTMLCanvasElement).width)).toBe(0);
	await expect.poll(() => preview.evaluate((element) => (element as HTMLCanvasElement).width)).toBeGreaterThan(0);
	const backingPixels = await pageStack.locator('[data-gesture-preview]').evaluateAll((elements) =>
		elements.reduce((total, element) => total + (element as HTMLCanvasElement).width * (element as HTMLCanvasElement).height, 0)
	);
	expect(backingPixels).toBeLessThanOrEqual(3 * 4 * 1024 * 1024);
	expect(remoteRequests).toEqual([]);
});
