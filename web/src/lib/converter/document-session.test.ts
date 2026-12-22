import { afterEach, describe, expect, it, vi } from 'vitest';
import { strFromU8, unzipSync } from 'fflate';
import type { ConverterClientPort, ProgressListener } from './client';
import { DocumentSession } from './document-session.svelte';
import type { ConverterProgress, DocumentSummary, PdfRenderResult, SvgRenderResult } from './protocol';
import * as files from './files';

afterEach(() => vi.restoreAllMocks());

function deferred<T>() {
	let resolve!: (value: T) => void;
	let reject!: (reason?: unknown) => void;
	const promise = new Promise<T>((resolvePromise, rejectPromise) => {
		resolve = resolvePromise;
		reject = rejectPromise;
	});
	return { promise, resolve, reject };
}

function file(name: string, bytes: Promise<ArrayBuffer>): File {
	return { name, size: 1, arrayBuffer: () => bytes } as File;
}

function clientWith(load: ConverterClientPort['load']): ConverterClientPort {
	return {
		load,
		inspect: vi.fn(),
		renderPage: vi.fn(),
		exportJson: vi.fn(),
		exportPdf: vi.fn(),
		resolvePages: vi.fn(),
		dispose: vi.fn(),
		cancel: vi.fn(),
		destroy: vi.fn()
	};
}

function svgResult(page_index = 0): SvgRenderResult {
	return { svg: '<svg/>', page_index, source_page_index: page_index, text_diagnostics: [], object_diagnostics: [], geometry_diagnostics: [], paint_diagnostics: [], background_diagnostics: [] };
}

function pdfSummary(pageCount: number): DocumentSummary {
	const pages = Array.from({ length: pageCount }, () => ({
		page: { width: 1080, height: 1397, background: { pdf_paper: [{ media_id: 0 }] } }
	}));
	return { pageCount, inspection: { layout: { pages } } };
}

function pdfResult(indices: number[]): PdfRenderResult {
	return { bytes: new Uint8Array([37, 80, 68, 70]), pages: indices.map(index => ({
		page_index: index, source_page_index: index, text_diagnostics: [], object_diagnostics: [], geometry_diagnostics: [], paint_diagnostics: [], background_diagnostics: []
	})) };
}

const emptySummary: DocumentSummary = { pageCount: 0, inspection: {} };
const renderProgress: ConverterProgress = {
	type: 'progress', id: 2, generation: 1, operation: 'renderPage', phase: 'rendering',
	message: 'Composing vector objects', progress: { stage: 'rendering', completed: 1, total: 2 }
};

describe('DocumentSession loading', () => {
	it('ignores the old worker while the replacement file is still being read', async () => {
		const reading = deferred<ArrayBuffer>();
		const first = deferred<DocumentSummary>();
		const started = deferred<number>();
		const load = vi.fn<ConverterClientPort['load']>()
			.mockImplementationOnce((_, generation) => {
				started.resolve(generation);
				return first.promise;
			})
			.mockResolvedValueOnce(emptySummary);
		let progress!: ProgressListener;
		const session = new DocumentSession({ createClient: (listener) => {
			progress = listener;
			return clientWith(load);
		} });
		session.start();

		const previous = session.load(file('old.sdocx', Promise.resolve(new ArrayBuffer(1))));
		const generation = await started.promise;
		const replacement = session.load(file('new.sdocx', reading.promise));
		const current = session.progress;
		progress({ ...renderProgress, generation, operation: 'load' });
		first.reject(new Error('Late worker failure'));
		await previous;

		expect(session.activeFile?.name).toBe('new.sdocx');
		expect(session.phase).toBe('loading');
		expect(session.progress).toBe(current);
		expect(session.parsing).toBe(true);
		expect(session.error).toBe('');
		reading.resolve(new ArrayBuffer(2));
		await replacement;
		expect(session.summary).toBe(emptySummary);
		session.destroy();
	});

	it('ignores an older file read that finishes after a newer selection', async () => {
		const olderBytes = deferred<ArrayBuffer>();
		const load = vi.fn(async () => emptySummary);
		const client = clientWith(load);
		const session = new DocumentSession({ createClient: () => client });
		session.start();

		const olderLoad = session.load(file('older.sdocx', olderBytes.promise));
		await session.load(file('newer.sdocx', Promise.resolve(new ArrayBuffer(2))));
		olderBytes.resolve(new ArrayBuffer(1));
		await olderLoad;

		expect(load).toHaveBeenCalledTimes(1);
		expect(session.activeFile?.name).toBe('newer.sdocx');
		expect(session.summary).toBe(emptySummary);
	});

	it('does not restore a document after it is closed during worker loading', async () => {
		const loaded = deferred<DocumentSummary>();
		const client = clientWith(vi.fn(() => loaded.promise));
		const session = new DocumentSession({ createClient: () => client });
		session.start();

		const loading = session.load(file('older.sdocx', Promise.resolve(new ArrayBuffer(1))));
		await Promise.resolve();
		expect(client.load).toHaveBeenCalledOnce();
		expect(session.parsing).toBe(true);
		await session.close();
		expect(session.parsing).toBe(false);
		expect(session.rendering).toBe(false);
		loaded.resolve(emptySummary);
		await loading;

		expect(session.activeFile).toBeNull();
		expect(session.summary).toBeNull();
		expect(session.status).toBe('Waiting for a document');
		expect(session.parsing).toBe(false);
		session.destroy();
	});

	it('propagates a stale close failure without clearing a newer document', async () => {
		const disposed = deferred<void>();
		const client = clientWith(vi.fn(async () => emptySummary));
		client.dispose = vi.fn(() => disposed.promise);
		const session = new DocumentSession({ createClient: () => client });
		session.start();

		const closing = session.close();
		await session.load(file('newer.sdocx', Promise.resolve(new ArrayBuffer(1))));
		const rejection = expect(closing).rejects.toThrow('dispose failed');
		disposed.reject(new Error('dispose failed'));
		await rejection;

		expect(session.activeFile?.name).toBe('newer.sdocx');
		expect(session.summary).toBe(emptySummary);
	});
});

describe('document-scoped worker requests', () => {
	it('rejects a debugger result after close with the debugger message', async () => {
		const result = deferred<unknown>();
		const client = clientWith(vi.fn(async () => emptySummary));
		client.debug = vi.fn(() => result.promise);
		const session = new DocumentSession({ createClient: () => client });
		const stop = session.start();
		try {
			await session.load(file('note.sdocx', Promise.resolve(new ArrayBuffer(1))));
			const request = { kind: 'index' } as const;
			const rejection = expect(session.debug(request)).rejects.toThrow(/^Document replaced$/);
			expect(client.debug).toHaveBeenCalledWith(request);
			await session.close();
			result.resolve({ entries: [] });
			await rejection;
		} finally {
			stop();
		}
	});

	it('rejects stale page resolution even when the same file is reopened', async () => {
		const indices = deferred<number[]>();
		const client = clientWith(vi.fn(async () => emptySummary));
		const session = new DocumentSession({ createClient: () => client });
		const stop = session.start();
		try {
			const source = file('note.sdocx', Promise.resolve(new ArrayBuffer(1)));
			await session.load(source);
			vi.mocked(client.resolvePages).mockReturnValueOnce(indices.promise).mockResolvedValueOnce([1, 0]);
			const rejection = expect(session.resolvePages('1')).rejects.toThrow(/^Document replaced\.$/);
			await session.load(source);
			indices.resolve([0]);
			await rejection;
			await expect(session.resolvePages('2,1')).resolves.toEqual([1, 0]);
		} finally {
			stop();
		}
	});
});

describe('PDF preview window', () => {
	it('inverts only PDF previews and resets the setting on document replacement', async () => {
		const summary = { pageCount: 2, inspection: { layout: { pages: [
			{ page: { width: 1080, height: 1397, background: { pdf_paper: [{ media_id: 0 }] } } },
			{ page: { width: 1080, height: 1397, background: {} } }
		] } } };
		const client = clientWith(vi.fn(async () => summary));
		client.renderPage = vi.fn(async index => svgResult(index));
		vi.spyOn(files, 'svgToPng').mockResolvedValue(new Blob(['png']));
		vi.spyOn(files, 'downloadBlob').mockImplementation(() => {});
		const session = new DocumentSession({ createClient: () => client });
		const stop = session.start();
		try {
			const source = file('mixed.sdocx', Promise.resolve(new ArrayBuffer(1)));
			await session.load(source);
			session.setPreviewWindow(new Map([[0, 1080], [1, 1080]]));
			await vi.waitFor(() => expect(session.previewUrls[1]).toBeTruthy());
			const ordinary = session.previewUrls[1];
			const original = session.previewUrls[0];
			session.togglePdfInversion();
			await vi.waitFor(() => expect(session.previewUrls[0]).not.toBe(original));
			expect(session.previewUrls[1]).toBe(ordinary);
			expect(client.renderPage).toHaveBeenLastCalledWith(0, 'auto', undefined, { pageWidth: 1080, inverted: true });
			expect(session.colorMode).toBe('auto');
			await session.renderThumbnailSvg(source);
			expect(client.renderPage).toHaveBeenLastCalledWith(0, 'auto', undefined, 384);
			await session.renderExportPreview(0, 'light');
			expect(client.renderPage).toHaveBeenLastCalledWith(0, 'light');
			await session.downloadExport({ format: 'png', pageIndices: [0], pngScale: 2 });
			expect(client.renderPage).toHaveBeenLastCalledWith(0, 'auto', expect.any(Function), 2160);
			await session.load(file('next.sdocx', Promise.resolve(new ArrayBuffer(1))));
			expect(session.invertPdfPaper).toBe(false);
			expect(client.renderPage).toHaveBeenLastCalledWith(0, 'auto', expect.any(Function), 1080);
		} finally {
			stop();
		}
	});

	it('clears a failed inversion when switching back to the displayed paper', async () => {
		const client = clientWith(vi.fn(async () => pdfSummary(1)));
		client.renderPage = vi.fn(async () => svgResult());
		const session = new DocumentSession({ createClient: () => client });
		const stop = session.start();
		try {
			await session.load(file('paper.sdocx', Promise.resolve(new ArrayBuffer(1))));
			const original = session.previewUrls[0];
			vi.mocked(client.renderPage).mockRejectedValueOnce(new Error('Inversion failed'));
			session.togglePdfInversion();
			await vi.waitFor(() => expect(session.previewErrors.get(0)).toBe('Inversion failed'));
			session.togglePdfInversion();
			expect(session.previewErrors.size).toBe(0);
			expect(session.previewUrls[0]).toBe(original);
			expect(client.renderPage).toHaveBeenCalledTimes(2);
		} finally {
			stop();
		}
	});

	it('coalesces identical viewport requests and discards stale tiles during a pan', async () => {
		const client = clientWith(vi.fn(async () => pdfSummary(1)));
		client.renderPage = vi.fn(async () => svgResult());
		const pending = deferred<SvgRenderResult>();
		const session = new DocumentSession({ createClient: () => client });
		const stop = session.start();
		const pan = (left: number) => session.setPreviewWindow(new Map([[0, {
			pageWidth: 8192, edges: [left, 0, left + 768, 512] as const
		}]]));
		try {
			await session.load(file('pan.sdocx', Promise.resolve(new ArrayBuffer(1))));
			const initial = session.previewUrls[0];
			vi.mocked(client.renderPage).mockReturnValueOnce(pending.promise);
			pan(0);
			pan(256);
			pan(512);
			pan(512);
			pending.reject(new Error('Stale tile'));
			await vi.waitFor(() => expect(session.previewUrls[0]).not.toBe(initial));
			pan(512);
			expect(client.renderPage).toHaveBeenCalledTimes(3);
			expect(vi.mocked(client.renderPage).mock.calls[2][3]).toEqual({ pageWidth: 8192, edges: [512, 0, 1280, 512] });
			expect(session.previewErrors.size).toBe(0);
		} finally {
			stop();
		}
	});

	it('clears only the recovered sheet error and keeps export failures separate', async () => {
		const client = clientWith(vi.fn(async () => pdfSummary(3)));
		client.renderPage = vi.fn(async index => svgResult(index));
		const session = new DocumentSession({ createClient: () => client });
		const stop = session.start();
		try {
			await session.load(file('paper.sdocx', Promise.resolve(new ArrayBuffer(1))));
			vi.mocked(client.renderPage)
				.mockRejectedValueOnce(new Error('First sheet failed'))
				.mockRejectedValueOnce(new Error('Second sheet failed'));
			const visible = new Map([[0, 2160], [1, 2160], [2, 2160]]);
			session.setPreviewWindow(visible);
			await vi.waitFor(() => expect(session.previewUrls[2]).toBeTruthy());
			expect(session.error).toBe('');
			expect(session.previewErrors.get(0)).toBe('First sheet failed');
			expect(session.previewErrors.get(1)).toBe('Second sheet failed');

			vi.mocked(client.exportPdf).mockRejectedValueOnce(new Error('Export failed'));
			await session.downloadExport({ format: 'pdf', pageIndices: [0], pngScale: 1 });
			const original = session.previewUrls[0];
			vi.mocked(client.renderPage)
				.mockResolvedValueOnce(svgResult(0))
				.mockRejectedValueOnce(new Error('Still unavailable'));
			session.setPreviewWindow(visible);
			await vi.waitFor(() => expect(session.previewErrors.get(1)).toBe('Still unavailable'));
			expect(session.previewUrls[0]).not.toBe(original);
			expect(session.previewErrors.has(0)).toBe(false);
			expect(session.error).toBe('Export failed');
			session.setPreviewWindow(new Map());
			expect(session.previewErrors.size).toBe(0);
		} finally {
			stop();
		}
	});

	it('skips superseded renders and releases offscreen and replaced URLs', async () => {
		const client = clientWith(vi.fn(async () => pdfSummary(100)));
		const pending = deferred<SvgRenderResult>();
		client.renderPage = vi.fn(async index => index === 1 ? pending.promise : svgResult(index));
		const revoke = vi.spyOn(URL, 'revokeObjectURL');
		const session = new DocumentSession({ createClient: () => client });
		const stop = session.start();
		try {
			await session.load(file('paper.sdocx', Promise.resolve(new ArrayBuffer(1))));
			expect(client.renderPage).toHaveBeenCalledTimes(1);
			const first = session.previewUrls[0];
			session.setPreviewWindow(new Map([[1, 1080], [2, 1080]]));
			session.setPreviewWindow(new Map([[99, 1080]]));
			expect(revoke).toHaveBeenCalledWith(first);
			expect(client.renderPage).toHaveBeenCalledTimes(2);
			pending.resolve(svgResult(1));
			await vi.waitFor(() => expect(session.previewUrls[99]).toBeTruthy());
			expect(session.previewUrls.filter(Boolean)).toHaveLength(1);
			expect(session.previewReports.map(page => page.page_index)).toEqual([0, 99]);
			const last = session.previewUrls[99];
			session.setPreviewWindow(new Map([[99, 2160]]));
			await vi.waitFor(() => expect(revoke).toHaveBeenCalledWith(last));
			expect(session.previewReports).toHaveLength(2);
			expect(vi.mocked(client.renderPage).mock.calls.map(([i, , , w]) => [i, w])).toEqual([
				[0, 1080], [1, 1080], [99, 1080], [99, 2160]
			]);
			const replacement = session.previewUrls[99];
			session.setPreviewWindow(new Map());
			expect(revoke).toHaveBeenCalledWith(replacement);
			expect(session.previewUrls.filter(Boolean)).toEqual([]);
		} finally {
			stop();
		}
	});

	it('does not publish late PDF pages after a theme change or cancellation', async () => {
		const client = clientWith(vi.fn(async () => pdfSummary(3)));
		const pending = deferred<SvgRenderResult>();
		client.renderPage = vi.fn(async (index, mode) =>
			index === 1 && mode === 'auto' ? pending.promise : svgResult(index));
		const session = new DocumentSession({ createClient: () => client });
		const stop = session.start();
		try {
			await session.load(file('paper.sdocx', Promise.resolve(new ArrayBuffer(1))));
			session.setPreviewWindow(new Map([[1, 1080]]));
			await session.setColorMode('light');
			const visible = session.previewUrls[1];
			pending.resolve(svgResult(1));
			await pending.promise;
			expect(session.previewUrls[1]).toBe(visible);
			const late = deferred<SvgRenderResult>();
			vi.mocked(client.renderPage).mockReturnValueOnce(late.promise);
			session.setPreviewWindow(new Map([[2, 1080]]));
			session.cancel();
			late.resolve(svgResult(2));
			await late.promise;
			expect(session.previewUrls).toEqual([]);
			expect(session.previewReports).toEqual([]);
		} finally {
			stop();
		}
	});
});

describe('render report scopes', () => {
	it('uses the requested PNG scale for PDF paper in single-page and ZIP exports', async () => {
		const client = clientWith(vi.fn(async () => pdfSummary(2)));
		client.renderPage = vi.fn(async index => svgResult(index));
		vi.spyOn(files, 'svgToPng').mockResolvedValue(new Blob(['png']));
		vi.spyOn(files, 'downloadBlob').mockImplementation(() => {});
		const session = new DocumentSession({ createClient: () => client });
		const stop = session.start();
		try {
			await session.load(file('paper.sdocx', Promise.resolve(new ArrayBuffer(1))));
			vi.mocked(client.renderPage).mockClear();
			await session.downloadExport({ format: 'png', pageIndices: [1], pngScale: 2 });
			await session.downloadExport({ format: 'png', pageIndices: [0, 1], pngScale: 2 });
			expect(vi.mocked(client.renderPage).mock.calls.map(([page, , , width]) => [page, width]))
				.toEqual([[1, 2160], [0, 2160], [1, 2160]]);
		} finally {
			stop();
		}
	});

	it('collects ZIP reports once per rendered page while reusing SVG for PNG output', async () => {
		const client = clientWith(vi.fn(async () => ({ pageCount: 2, inspection: {} })));
		client.renderPage = vi.fn(async index => ({ ...svgResult(index), object_diagnostics: [{ kind: 'ArchiveNotice', anchor_utf16: index }] }));
		client.exportJson = vi.fn(async () => '{}');
		vi.spyOn(files, 'svgToPng').mockResolvedValue(new Blob(['png'], { type: 'image/png' }));
		const download = vi.spyOn(files, 'downloadBlob').mockImplementation(() => {});
		const session = new DocumentSession({ createClient: () => client });
		session.start();
		await session.load(file('note.sdocx', Promise.resolve(new ArrayBuffer(1))));
		vi.mocked(client.renderPage).mockClear();
		await session.downloadExport({ format: 'everything', pageIndices: [], pngScale: 1, colorMode: 'dark' });
		expect(vi.mocked(client.renderPage).mock.calls.map(([page, mode]) => [page, mode])).toEqual([[0, 'dark'], [1, 'dark']]);
		expect(files.svgToPng).toHaveBeenCalledTimes(2);
		expect(session.exportReports.map(report => report.page_index)).toEqual([0, 1]);
		const entries = unzipSync(new Uint8Array(await download.mock.calls[0][0].arrayBuffer()));
		expect(Object.keys(entries)).toEqual(['document.json', 'manifest.json', 'note-page-001.svg', 'note-page-001.png', 'note-page-002.svg', 'note-page-002.png']);
		expect(strFromU8(entries['document.json'])).toBe('{}');
		expect(JSON.parse(strFromU8(entries['manifest.json']))).toMatchObject({
			source: 'note.sdocx', pageCount: 2, colorMode: 'dark'
		});
		expect(strFromU8(entries['note-page-001.svg'])).toBe('<svg/>');
		session.destroy();
	});

	it('keeps viewer, thumbnail, export preview, and ordered PDF reports separate', async () => {
		const client = clientWith(vi.fn(async () => ({ pageCount: 2, inspection: {} })));
		client.renderPage = vi.fn(async index => ({ ...svgResult(index), object_diagnostics: [{ kind: 'ViewerNotice', anchor_utf16: 0 }] }));
		const session = new DocumentSession({ createClient: () => client });
		session.start();
		const source = file('note.sdocx', Promise.resolve(new ArrayBuffer(1)));
		await session.load(source);
		const viewerReports = [...session.previewReports];
		client.renderPage = vi.fn(async index => ({ ...svgResult(index), object_diagnostics: [{ kind: 'OtherNotice', anchor_utf16: 1 }] }));
		expect((await session.renderExportPreview(1, 'dark')).object_diagnostics[0].kind).toBe('OtherNotice');
		for (const mode of ['dark', 'light', 'auto'] as const) {
			session.colorMode = mode;
			expect(await session.renderThumbnailSvg(source)).toBe('<svg/>');
			expect(client.renderPage).toHaveBeenLastCalledWith(0, 'auto', undefined, 384);
		}
		expect(session.previewReports).toEqual(viewerReports);
		expect(session.exportReports).toEqual([]);
		client.exportPdf = vi.fn(async (indices: number[]) => {
			const result = pdfResult(indices);
			return { ...result, pages: result.pages.map(report => ({
				...report, object_diagnostics: [{ kind: 'DownloadNotice', anchor_utf16: report.page_index }]
			})) };
		});
		const download = vi.spyOn(files, 'downloadBlob').mockImplementation(() => {});
		session.colorMode = 'dark';
		await session.downloadExport({ format: 'pdf', pageIndices: [1, 0, 1], pngScale: 1 });
		expect(client.exportPdf).toHaveBeenCalledWith([1, 0, 1], 'dark', expect.any(Function));
		expect(download.mock.calls[0][0].type).toBe('application/pdf');
		expect(session.exporting).toBe(false);
		expect(session.exportReports.map(report => report.page_index)).toEqual([1, 0, 1]);
		expect(session.exportReports.every(report => report.object_diagnostics[0].kind === 'DownloadNotice')).toBe(true);
		expect(session.exportColorMode).toBe('dark');
		expect(session.previewReports).toEqual(viewerReports);
		vi.mocked(client.exportPdf).mockRejectedValueOnce(new Error('PDF failed'));
		await session.downloadExport({ format: 'pdf', pageIndices: [0], pngScale: 1 });
		expect(session.error).toBe('PDF failed');
		expect(session.exportReports).toEqual([]);
		await session.close();
		expect(session.previewReports).toEqual([]);
		expect(session.exportReports).toEqual([]);
		session.destroy();
	});

	it('does not publish stale theme reports or rendered pages', async () => {
		const client = clientWith(vi.fn(async () => ({ pageCount: 2, inspection: {} })));
		client.renderPage = vi.fn(async index => svgResult(index));
		const onPageRendered = vi.fn();
		const session = new DocumentSession({ createClient: () => client, onPageRendered });
		session.start();
		await session.load(file('note.sdocx', Promise.resolve(new ArrayBuffer(1))));
		onPageRendered.mockClear();
		const darkPage = deferred<SvgRenderResult>();
		client.renderPage = vi.fn(async (index, mode) => mode === 'dark' ? darkPage.promise : {
			...svgResult(index), object_diagnostics: [{ kind: 'LightNotice', anchor_utf16: 0 }]
		});
		const darkRender = session.setColorMode('dark');
		const [, , reportDarkProgress] = vi.mocked(client.renderPage).mock.calls[0];
		reportDarkProgress?.(renderProgress);
		expect(session.progress).toEqual(renderProgress.progress);
		await session.setColorMode('light');
		const urls = [...session.previewUrls];
		reportDarkProgress?.(renderProgress);
		expect(session.progress).toBeNull();
		darkPage.resolve({ ...svgResult(), object_diagnostics: [{ kind: 'StaleDarkNotice', anchor_utf16: 0 }] });
		await darkRender;
		expect(session.previewUrls).toEqual(urls);
		expect(session.previewColorMode).toBe('light');
		expect(session.previewReports.map(report => report.object_diagnostics[0].kind)).toEqual(['LightNotice', 'LightNotice']);
		expect(onPageRendered).toHaveBeenCalledTimes(2);
		expect(client.renderPage).toHaveBeenCalledTimes(3);
		session.destroy();
	});

	it('snapshots viewer colors for all pages in an in-flight render', async () => {
		const client = clientWith(vi.fn(async () => ({ pageCount: 2, inspection: {} })));
		client.renderPage = vi.fn(async index => svgResult(index));
		const session = new DocumentSession({ createClient: () => client });
		session.start();
		await session.load(file('note.sdocx', Promise.resolve(new ArrayBuffer(1))));
		const first = deferred<SvgRenderResult>();
		vi.mocked(client.renderPage).mockClear().mockReturnValueOnce(first.promise);
		const rendering = session.setColorMode('dark');
		session.colorMode = 'light';
		first.resolve(svgResult());
		await rendering;
		expect(vi.mocked(client.renderPage).mock.calls.map(([page, mode]) => [page, mode])).toEqual([[0, 'dark'], [1, 'dark']]);
		expect(session.previewColorMode).toBe('dark');
		session.destroy();
	});
});

it('downloads individual images with their media type and multiple pages as a ZIP', async () => {
	const client = clientWith(vi.fn(async () => ({ pageCount: 3, inspection: {} })));
	client.renderPage = vi.fn(async index => svgResult(index));
	vi.spyOn(files, 'svgToPng').mockResolvedValue(new Blob(['png'], { type: 'image/png' }));
	const download = vi.spyOn(files, 'downloadBlob').mockImplementation(() => {});
	const session = new DocumentSession({ createClient: () => client });
	session.start();
	try {
		await session.load(file('note.sdocx', Promise.resolve(new ArrayBuffer(1))));
		await session.downloadExport({ format: 'png', pageIndices: [0, 2], pngScale: 1 });

		expect(download).toHaveBeenCalledExactlyOnceWith(expect.any(Blob), 'note-selected-png.zip');
		const [blob] = download.mock.calls[0];
		expect(blob.type).toBe('application/zip');
		const archive = unzipSync(new Uint8Array(await blob.arrayBuffer()));
		expect(Object.keys(archive)).toEqual(['note-page-001.png', 'note-page-003.png']);

		for (const [format, type] of [['svg', 'image/svg+xml'], ['png', 'image/png']] as const) {
			await session.downloadExport({ format, pageIndices: [1], pngScale: 1 });
			expect(download).toHaveBeenLastCalledWith(expect.objectContaining({ type }), `note-page-002.${format}`);
		}
	} finally {
		session.destroy();
	}
});

it('snapshots archive pages and colors while settings change', async () => {
	const client = clientWith(vi.fn(async () => ({ pageCount: 3, inspection: {} })));
	client.renderPage = vi.fn(async index => svgResult(index));
	const session = new DocumentSession({ createClient: () => client });
	session.start();
	await session.load(file('note.sdocx', Promise.resolve(new ArrayBuffer(1))));
	const download = vi.spyOn(files, 'downloadBlob').mockImplementation(() => {});
	const rendered = deferred<SvgRenderResult>();
	const started = deferred<void>();
	vi.mocked(client.renderPage).mockClear().mockImplementationOnce(async () => {
		started.resolve();
		return rendered.promise;
	});
	session.colorMode = 'dark';
	const indices = [0, 2];
	const exporting = session.downloadExport({ format: 'svg', pageIndices: indices, pngScale: 1 });
	await started.promise;
	indices.splice(0, 2, 1);
	session.colorMode = 'light';
	rendered.resolve(svgResult());
	await exporting;
	expect(vi.mocked(client.renderPage).mock.calls.map(([page, mode]) => [page, mode])).toEqual([[0, 'dark'], [2, 'dark']]);
	expect(download).toHaveBeenCalledWith(expect.any(Blob), 'note-selected-svg.zip');
	const entries = unzipSync(new Uint8Array(await download.mock.calls[0][0].arrayBuffer()));
	expect(Object.keys(entries)).toEqual(['note-page-001.svg', 'note-page-003.svg']);
	session.destroy();
});

it('publishes a rendered first page before later pages finish and ignores cancelled renders', async () => {
	const laterPage = deferred<SvgRenderResult>();
	const client = clientWith(vi.fn(async () => ({ pageCount: 2, inspection: {} })));
	vi.mocked(client.renderPage).mockResolvedValueOnce(svgResult()).mockReturnValueOnce(laterPage.promise);
	const onPageRendered = vi.fn();
	const session = new DocumentSession({ createClient: () => client, onPageRendered });
	const stop = session.start();
	const input = file('note.sdocx', Promise.resolve(new ArrayBuffer(1)));
	const loading = session.load(input);
	await vi.waitFor(() => expect(onPageRendered).toHaveBeenCalledWith({ file: input, pageIndex: 0, svg: '<svg/>' }));
	await session.close();
	laterPage.resolve(svgResult(1));
	await loading;
	expect(onPageRendered).toHaveBeenCalledOnce();
	stop();
});


describe('canonical thumbnail rendering', () => {
	it('rejects thumbnail results after the document is replaced', async () => {
		const rendered = deferred<SvgRenderResult>();
		const client = clientWith(vi.fn(async () => emptySummary));
		client.renderPage = vi.fn(() => rendered.promise);
		const session = new DocumentSession({ createClient: () => client });
		session.start();
		const source = file('old.sdocx', Promise.resolve(new ArrayBuffer(1)));
		await session.load(source);
		const pending = expect(session.renderThumbnailSvg(source)).rejects.toThrow(/^Document replaced\.$/);
		await session.load(file('new.sdocx', Promise.resolve(new ArrayBuffer(1))));
		rendered.resolve(svgResult());
		await pending;
		await expect(session.renderThumbnailSvg(source)).rejects.toThrow(/^Document replaced\.$/);
		session.destroy();
	});
});


describe('export preview colors', () => {
	it('rejects invalid previews and reports progress only for the current document', async () => {
		const client = clientWith(vi.fn(async () => ({ pageCount: 1, inspection: {} })));
		client.renderPage = vi.fn(async index => svgResult(index));
		const session = new DocumentSession({ createClient: () => client });
		session.start();
		await expect(session.renderExportPreview(0, 'auto')).rejects.toThrow('No document loaded.');
		await session.load(file('note.sdocx', Promise.resolve(new ArrayBuffer(1))));
		await expect(session.renderExportPreview(1, 'auto')).rejects.toThrow('valid preview page');
		const result = deferred<SvgRenderResult>();
		vi.mocked(client.renderPage).mockClear().mockReturnValueOnce(result.promise);
		const onProgress = vi.fn();
		const pending = expect(session.renderExportPreview(0, 'dark', onProgress)).rejects.toThrow(/^Document replaced\.$/);
		const [, , reportPreviewProgress] = vi.mocked(client.renderPage).mock.calls[0];
		await session.setColorMode('light');
		reportPreviewProgress?.(renderProgress);
		expect(onProgress).toHaveBeenCalledWith(renderProgress.progress);
		expect(session.progress).toBeNull();
		expect(session.exportWork).toBeNull();
		session.cancel();
		reportPreviewProgress?.(renderProgress);
		expect(onProgress).toHaveBeenCalledOnce();
		result.resolve(svgResult());
		await pending;
		session.destroy();
	});
});

it('keeps vector rendering progress separate from export progress and clears it on cancellation', async () => {
	const client = clientWith(vi.fn(async () => ({ pageCount: 1, inspection: {} })));
	client.renderPage = vi.fn(async (_index, _mode, listener) => {
		listener?.(renderProgress);
		return svgResult();
	});
	const session = new DocumentSession({ createClient: () => client });
	session.start();
	await session.load(file('note.sdocx', Promise.resolve(new ArrayBuffer(1))));
	const download = vi.spyOn(files, 'downloadBlob').mockImplementation(() => {});
	const exported = deferred<PdfRenderResult>();
	let listener: import('./client').ProgressListener | undefined;
	client.exportPdf = vi.fn((_indices, _mode, progress) => { listener = progress; return exported.promise; });
	const exporting = session.downloadExport({ format: 'pdf', pageIndices: [0], pngScale: 1 });
	const event = { type: 'progress', id: 3, generation: 1, operation: 'exportPdf', phase: 'rendering', message: 'Writing PDF pages', progress: { stage: 'writingPdf', completed: 0, total: 1 } } as const;
	listener?.(event);
	expect(session.exportWork).toEqual(event.progress);
	expect(session.progress).toBeNull();
	session.cancel();
	listener?.({ ...event, progress: { ...event.progress, completed: 1 } });
	expect(session.exportWork).toBeNull();
	exported.resolve(pdfResult([0]));
	await exporting;
	expect(download).not.toHaveBeenCalled();
	expect(session.exporting).toBe(false);
	expect(session.exportReports).toEqual([]);
	expect(session.error).toBe('');
	session.destroy();
});

it.each(['document.json', 'note-page-001.svg', 'note-page-001.png'])(
	'stops work when the ZIP writer cancels after %s',
	async (lastEntry) => {
		const client = clientWith(vi.fn(async () => ({ pageCount: 1, inspection: {} })));
		client.renderPage = vi.fn(async index => svgResult(index));
		client.exportJson = vi.fn(async () => '{}');
		const session = new DocumentSession({ createClient: () => client });
		session.start();
		await session.load(file('note.sdocx', Promise.resolve(new ArrayBuffer(1))));
		const rasterize = vi.spyOn(files, 'svgToPng').mockResolvedValue(new Blob(['png']));
		const download = vi.spyOn(files, 'downloadBlob').mockImplementation(() => {});
		const written: string[] = [];
		vi.spyOn(files, 'createZip').mockImplementation(async (entries) => {
			for await (const entry of entries) {
				written.push(entry.name);
				if (entry.name === lastEntry) session.cancel();
			}
			return new Blob();
		});

		await session.downloadExport({ format: 'everything', pageIndices: [], pngScale: 1 });
		expect(written.at(-1)).toBe(lastEntry);
		expect(rasterize).toHaveBeenCalledTimes(lastEntry.endsWith('.png') ? 1 : 0);
		expect(download).not.toHaveBeenCalled();
		expect(session.exportWork).toBeNull();
		expect(session.exportProgress).toBe('');
		expect(session.error).toBe('');
		session.destroy();
	}
);

it('stops archive packaging when cancelled while reading encoded PNG bytes', async () => {
	const client = clientWith(vi.fn(async () => ({ pageCount: 1, inspection: {} })));
	client.renderPage = vi.fn(async index => svgResult(index));
	client.exportJson = vi.fn(async () => '{}');
	const pngBytes = deferred<ArrayBuffer>();
	const readingPng = deferred<void>();
	const png = new Blob(['png'], { type: 'image/png' });
	vi.spyOn(png, 'arrayBuffer').mockImplementation(() => {
		readingPng.resolve();
		return pngBytes.promise;
	});
	vi.spyOn(files, 'svgToPng').mockResolvedValue(png);
	const download = vi.spyOn(files, 'downloadBlob').mockImplementation(() => {});
	const session = new DocumentSession({ createClient: () => client });
	session.start();
	await session.load(file('note.sdocx', Promise.resolve(new ArrayBuffer(1))));
	const exporting = session.downloadExport({ format: 'everything', pageIndices: [], pngScale: 1 });
	await readingPng.promise;
	session.cancel();
	pngBytes.resolve(new ArrayBuffer(3));
	await exporting;

	expect(download).not.toHaveBeenCalled();
	expect(session.exportReports).toEqual([]);
	expect(session.exportWork).toBeNull();
	expect(session.error).toBe('');
	session.destroy();
});

describe('document lifecycle reset ownership', () => {
	it('does not carry rendering state into a zero-page replacement', async () => {
		const rendered = deferred<SvgRenderResult>();
		const client = clientWith(vi.fn().mockResolvedValueOnce({ pageCount: 1, inspection: {} }).mockResolvedValueOnce(emptySummary));
		vi.mocked(client.renderPage).mockReturnValue(rendered.promise);
		const session = new DocumentSession({ createClient: () => client });
		session.start();
		const older = session.load(file('rendering.sdocx', Promise.resolve(new ArrayBuffer(1))));
		await vi.waitFor(() => expect(client.renderPage).toHaveBeenCalledOnce());
		expect(session.rendering).toBe(true);
		await session.load(file('empty.sdocx', Promise.resolve(new ArrayBuffer(1))));
		expect(session.rendering).toBe(false);
		rendered.resolve(svgResult());
		await older;
		expect(session.rendering).toBe(false);
		expect(session.previewUrls).toEqual([]);
		session.destroy();
	});

	it('resets work on destruction and ignores a late render failure', async () => {
		const rendered = deferred<SvgRenderResult>();
		const client = clientWith(vi.fn(async () => ({ pageCount: 1, inspection: {} })));
		vi.mocked(client.renderPage).mockReturnValue(rendered.promise);
		const session = new DocumentSession({ createClient: () => client });
		session.start();
		const loading = session.load(file('rendering.sdocx', Promise.resolve(new ArrayBuffer(1))));
		await vi.waitFor(() => expect(client.renderPage).toHaveBeenCalledOnce());
		session.destroy();
		expect(session.rendering).toBe(false);
		expect(session.parsing).toBe(false);
		rendered.reject(new Error('late render failure'));
		await loading;
		expect(session.error).toBe('');
	});
});
