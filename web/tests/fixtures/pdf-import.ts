import type { JSHandle } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { test as base } from './browser';

const corpus = process.env.SDOCX_CORPUS_DIR;

export function readImportFile(name: string) {
	return new Uint8Array(readFileSync(resolve(corpus!, 'pdf-import', name)));
}

// Run in the browser so that the preview and Samsung reference share a pixel grid.
async function openCalibration(bytes: Uint8Array) {
	const wasm = await import(`${location.origin}/wasm/sdocx_wasm.js`);
	await wasm.default();
	const session = new wasm.DocumentSession(bytes);
	const scale = 2; // pixels per displayed PDF point

	function measure(canvas: HTMLCanvasElement) {
		const w = canvas.width / scale, h = canvas.height / scale;
		const context = canvas.getContext('2d', { willReadFrequently: true })!;
		const pixel = (x: number, y: number) => [...context.getImageData(x * scale, y * scale, 1, 1).data].slice(0, 3);
		function blueCenter(x: number, y: number, width: number, height: number) {
			const region = context.getImageData(x * scale, y * scale, width * scale, height * scale);
			let sx = 0, sy = 0, count = 0;
			for (let i = 0; i < region.data.length; i += 4) {
				// The pen is #1447ff. Exclude the crosshairs and the purple rings on page 3.
				const r = region.data[i], g = region.data[i + 1], b = region.data[i + 2];
				if (b < 180 || b - r < 100 || b - g < 80) continue;
				sx += (i / 4) % region.width + 0.5;
				sy += Math.floor(i / 4 / region.width) + 0.5;
				count++;
			}
			if (!count) throw new Error(`Missing blue ink in the ${width} × ${height} pt region at (${x}, ${y})`);
			return { x: x + sx / count / scale, y: y + sy / count / scale };
		}

		// The asymmetric corner bars and the printed color strip follow the
		// displayed page, including its rotation and nonzero crop origin.
		const paper = [pixel(36, 3), pixel(w - 18, h - 3), pixel(w - 184, h - 54), pixel(w - 148, h - 54)];
		const targets = [[54, 54], [w - 54, 54], [w / 2, h / 2], [54, h - 54], [w - 54, h - 54]];
		const marks = targets.map(([x, y]) => blueCenter(x - 10, y - 10, 20, 20));
		marks.push(blueCenter(w / 2 + 43, h > w ? 577 : 415, 116, 70));
		return { width: w, height: h, paper, marks };
	}

	async function pdf(data: Uint8Array, displaySizes?: { width: number; height: number }[]) {
		const pdfjs: typeof import('pdfjs-dist') = await import(`${location.origin}/pdf.mjs`);
		pdfjs.GlobalWorkerOptions.workerSrc = '/pdf.worker.mjs';
		const task = pdfjs.getDocument({ data });
		try {
			const pdfDocument = await task.promise;
			const pages = [];
			for (let i = 1; i <= pdfDocument.numPages; i++) {
				const page = await pdfDocument.getPage(i);
				const viewport = page.getViewport({ scale });
				const size = displaySizes?.[i - 1];
				const canvas = document.createElement('canvas');
				canvas.width = size ? size.width * scale : viewport.width;
				canvas.height = size ? size.height * scale : viewport.height;
				const transform = size ? [canvas.width / viewport.width, 0, 0, canvas.height / viewport.height, 0, 0] : undefined;
				await page.render({ canvas, viewport, transform }).promise;
				pages.push(measure(canvas));
			}
			return pages;
		} finally { await task.destroy(); }
	}

	async function measureImage(blob: Blob, size: { width: number; height: number }) {
		const url = URL.createObjectURL(blob);
		try {
			const image = new Image();
			image.src = url;
			await image.decode();
			const canvas = document.createElement('canvas');
			canvas.width = size.width * scale;
			canvas.height = size.height * scale;
			canvas.getContext('2d')!.drawImage(image, 0, 0, canvas.width, canvas.height);
			return { ...measure(canvas), size: [image.naturalWidth, image.naturalHeight] };
		} finally { URL.revokeObjectURL(url); }
	}

	async function previews(sizes: { width: number; height: number }[]) {
		const pages = [];
		for (const [i, size] of sizes.entries()) {
			const { svg, background_diagnostics } = session.render_svg_detailed(i, 'light');
			const image = await measureImage(new Blob([svg], { type: 'image/svg+xml' }), size);
			pages.push({ ...image, background_diagnostics });
		}
		return pages;
	}

	function embeddedPdf(name: string) {
		// Session inspection summarizes resources. The full parser exposes their bytes.
		const resources = wasm.parse(bytes).metadata.archive_resources;
		const resource = resources.find((entry: { name: string }) => entry.name === name);
		return new Uint8Array(resource.content.Opaque.data);
	}

	return { session, embeddedPdf, pdf, previews, measureImage };
}

type Calibration = Awaited<ReturnType<typeof openCalibration>>;
export type Measurements = Awaited<ReturnType<Calibration['pdf']>>;

export const test = base.extend<{ calibration: JSHandle<Calibration> }>({
	calibration: async ({ page }, use) => {
		base.skip(!corpus, 'Set SDOCX_CORPUS_DIR to run the PDF import calibration.');
		await page.route('https://rybbit.twango.dev/api/script.js', route => route.fulfill({ body: '' }));
		for (const file of ['pdf.mjs', 'pdf.worker.mjs']) {
			await page.route(`**/${file}`, route => route.fulfill({
				path: resolve('node_modules/pdfjs-dist/build', file), contentType: 'text/javascript'
			}));
		}
		await page.goto('/');
		const calibration = await page.evaluateHandle(openCalibration, readImportFile('page-list.sdocx'));
		try { await use(calibration); }
		finally {
			await calibration.evaluate(({ session }) => session.free());
			await calibration.dispose();
		}
	}
});
