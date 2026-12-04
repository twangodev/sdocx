import { describe, expect, it, vi } from 'vitest';
import { BrowserDocumentSession } from './wasm-adapter';

type TestInner = {
	page_count: number;
	inspection: () => unknown;
	render_svg_detailed?: (pageIndex: number, colorMode: string) => unknown;
	render_svg_detailed_with_progress?: (
		pageIndex: number,
		colorMode: string,
		onProgress: (value: unknown) => void
	) => unknown;
	render_pdf_pages_detailed?: (pageIndices: Uint32Array, colorMode: string) => unknown;
	dispose: () => void;
	free: () => void;
};

function sessionFrom(inner: TestInner): BrowserDocumentSession {
	const Session = BrowserDocumentSession as unknown as new (
		inner: TestInner
	) => BrowserDocumentSession;
	return new Session(inner);
}

describe('BrowserDocumentSession WASM compatibility', () => {
	it('reports a stale WASM package without inventing empty rendering reports', async () => {
		const session = sessionFrom({
			page_count: 1,
			inspection: () => ({}),
			dispose: vi.fn(),
			free: vi.fn()
		});
		expect(() => session.renderPage(0, 'auto')).toThrow(/enable SVG rendering reports/);
		await expect(session.exportPdf([0], 'auto')).rejects.toThrow(/enable PDF rendering reports/);
		session.dispose();
	});

	it('requires the progress entry points when a listener is supplied', async () => {
		const render = vi.fn();
		const session = sessionFrom({
			page_count: 1,
			inspection: () => ({}),
			render_svg_detailed: render,
			render_pdf_pages_detailed: render,
			dispose: vi.fn(),
			free: vi.fn()
		});
		const onProgress = vi.fn();

		expect(() => session.renderPage(0, 'auto', onProgress)).toThrow(/enable live progress/);
		await expect(session.exportPdf([0], 'auto', onProgress)).rejects.toThrow(/enable live progress/);
		expect(render).not.toHaveBeenCalled();
		expect(onProgress).not.toHaveBeenCalled();
	});

	it('checks PDF export availability before reading page indices', async () => {
		const session = sessionFrom({
			page_count: 1,
			inspection: () => ({}),
			dispose: vi.fn(),
			free: vi.fn()
		});
		const pageIndices = [0];
		const readIndices = vi.fn(() => {
			throw new Error('Page indices were read');
		});
		Object.defineProperty(pageIndices, Symbol.iterator, { value: readIndices });

		await expect(session.exportPdf(pageIndices, 'auto')).rejects.toThrow(/enable PDF rendering reports/);
		await expect(session.exportPdf(pageIndices, 'auto', vi.fn())).rejects.toThrow(/enable live progress/);
		expect(readIndices).not.toHaveBeenCalled();
	});

	it('forwards progress with the WASM receiver and still validates the report', () => {
		const progress = { stage: 'rendering', completed: 1, total: 2 };
		const render = vi.fn((_page: number, _mode: string, callback: (value: unknown) => void) => {
			callback({ ...progress, extra: true });
			return { svg: '<svg/>' };
		});
		const inner: TestInner = {
			page_count: 1,
			inspection: () => ({}),
			render_svg_detailed_with_progress: render,
			dispose: vi.fn(),
			free: vi.fn()
		};
		const session = sessionFrom(inner);
		const onProgress = vi.fn();

		expect(() => session.renderPage(0, 'auto', onProgress)).toThrow(/invalid SVG page report/);
		expect(render.mock.contexts[0]).toBe(inner);
		expect(onProgress).toHaveBeenCalledExactlyOnceWith(progress);
	});
});

describe('BrowserDocumentSession disposal', () => {
	it('disposes and frees the WASM wrapper only once', () => {
		const inner: TestInner = {
			page_count: 1,
			inspection: () => ({}),
			render_svg_detailed: () => ({ svg: '<svg/>', page_index: 0, source_page_index: 0, text_diagnostics: [], object_diagnostics: [], geometry_diagnostics: [], paint_diagnostics: [], background_diagnostics: [] }),
			dispose: vi.fn(),
			free: vi.fn()
		};
		const session = sessionFrom(inner);

		session.dispose();
		session.dispose();

		expect(inner.dispose).toHaveBeenCalledTimes(1);
		expect(inner.free).toHaveBeenCalledTimes(1);
		expect(() => session.summary()).toThrow(/disposed/i);
	});

	it('still frees the wrapper if Rust disposal throws', () => {
		const inner: TestInner = {
			page_count: 1,
			inspection: () => ({}),
			render_svg_detailed: () => ({ svg: '<svg/>', page_index: 0, source_page_index: 0, text_diagnostics: [], object_diagnostics: [], geometry_diagnostics: [], paint_diagnostics: [], background_diagnostics: [] }),
			dispose: vi.fn(() => {
				throw new Error('dispose failed');
			}),
			free: vi.fn()
		};
		const session = sessionFrom(inner);

		expect(() => session.dispose()).toThrow('dispose failed');
		expect(inner.free).toHaveBeenCalledTimes(1);
		expect(() => session.dispose()).not.toThrow();
	});
});
