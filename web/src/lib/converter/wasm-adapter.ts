import type { DebugRequest } from '$lib/debugger/model';
import type { ColorMode, DocumentSummary, PdfRenderTarget, PdfRenderResult, SvgRenderResult } from './protocol';
import { validatePdfResult, validateSvgResult } from './render-reports';
import { readNativeProgress, type WorkListener } from './progress';

type NativeProgressCallback = (value: unknown) => void;

interface WasmDocumentSession {
	page_count: number | (() => number);
	inspection: unknown | (() => unknown);
	debug?: (request: string) => string;
	resolve_pages(selection: string): Uint32Array;
	render_pdf_pages_detailed?(pageIndices: Uint32Array, colorMode: ColorMode): unknown;
	render_svg_detailed?(pageIndex: number, colorMode: ColorMode): unknown;
	render_svg_viewport?(pageIndex: number, colorMode: ColorMode, pageWidth: number, edges: Uint32Array, onProgress?: NativeProgressCallback, inverted?: boolean): unknown;
	render_svg_with_pdf_width?(pageIndex: number, colorMode: ColorMode, width: number, onProgress?: NativeProgressCallback, inverted?: boolean): unknown;
	dispose?: () => void;
	render_svg_detailed_with_progress?: (pageIndex: number, colorMode: ColorMode, onProgress: NativeProgressCallback) => unknown;
	render_pdf_pages_detailed_with_progress?: (pageIndices: Uint32Array, colorMode: ColorMode, onProgress: NativeProgressCallback) => unknown;
	free?: () => void;
}

interface WasmModule {
	default?: (
		moduleOrPath?: { module_or_path: string | URL | Request } | string | URL | Request
	) => Promise<unknown>;
	DocumentSession?: {
		new (bytes: Uint8Array): WasmDocumentSession;
		create_with_progress?: (bytes: Uint8Array, onProgress: NativeProgressCallback) => WasmDocumentSession;
	};
}

let modulePromise: Promise<WasmModule> | undefined;

async function loadModule(): Promise<WasmModule> {
	const pending = modulePromise ??= (async () => {
		const moduleUrl = `${self.location.origin}/wasm/sdocx_wasm.js`;
		const wasmUrl = `${self.location.origin}/wasm/sdocx_wasm_bg.wasm`;
		const module = (await import(/* @vite-ignore */ moduleUrl)) as WasmModule;
		await module.default?.({ module_or_path: wasmUrl });
		return module;
	})();

	try {
		return await pending;
	} catch (error) {
		if (modulePromise === pending) modulePromise = undefined;
		throw error;
	}
}

function requireWasmMethod<Args extends unknown[], Result>(
	method: ((...args: Args) => Result) | undefined,
	feature: string
): (...args: Args) => Result {
	if (typeof method !== 'function') {
		throw new Error(`Rebuild the WASM package to enable ${feature}.`);
	}
	return method;
}

function nativeProgressCallback(onProgress: WorkListener): NativeProgressCallback {
	return value => onProgress(readNativeProgress(value));
}

function callOrRead<T>(value: T | (() => T), receiver: object): T {
	return typeof value === 'function' ? (value as () => T).call(receiver) : value;
}

function normalizeInspection(value: unknown): unknown {
	if (typeof value !== 'string') return value;

	try {
		return JSON.parse(value) as unknown;
	} catch {
		return value;
	}
}

export class BrowserDocumentSession {
	private disposed = false;

	private constructor(private readonly inner: WasmDocumentSession) {}

	static async create(bytes: ArrayBuffer, onProgress?: WorkListener): Promise<BrowserDocumentSession> {
		const { DocumentSession } = await loadModule();
		if (!DocumentSession) {
			throw new Error('This sdocx WASM build does not include DocumentSession. Rebuild the WASM package.');
		}
		const session = onProgress
			? requireWasmMethod(DocumentSession.create_with_progress, 'live progress').call(
				DocumentSession, new Uint8Array(bytes), nativeProgressCallback(onProgress)
			)
			: new DocumentSession(new Uint8Array(bytes));
		return new BrowserDocumentSession(session);
	}

	summary(): DocumentSummary {
		this.assertActive();
		return {
			pageCount: callOrRead(this.inner.page_count, this.inner),
			inspection: this.inspection()
		};
	}

	inspection(): unknown {
		this.assertActive();
		return normalizeInspection(callOrRead(this.inner.inspection, this.inner));
	}

	renderPage(pageIndex: number, colorMode: ColorMode, onProgress?: WorkListener, pdfTarget?: PdfRenderTarget): SvgRenderResult {
		this.assertActive();
		if (pdfTarget !== undefined) {
			const callback = onProgress && nativeProgressCallback(onProgress);
			const { pageWidth, edges, inverted } = typeof pdfTarget === 'number' ? { pageWidth: pdfTarget } : pdfTarget;
			if (edges) {
				const render = requireWasmMethod(this.inner.render_svg_viewport, 'PDF viewport rendering');
				return validateSvgResult(render.call(this.inner, pageIndex, colorMode, pageWidth, Uint32Array.from(edges), callback, inverted), pageIndex);
			}
			const render = requireWasmMethod(this.inner.render_svg_with_pdf_width, 'PDF background sizing');
			return validateSvgResult(render.call(this.inner, pageIndex, colorMode, pageWidth, callback, inverted), pageIndex);
		}
		const result = onProgress
			? requireWasmMethod(this.inner.render_svg_detailed_with_progress, 'live progress').call(
				this.inner, pageIndex, colorMode, nativeProgressCallback(onProgress)
			)
			: requireWasmMethod(this.inner.render_svg_detailed, 'SVG rendering reports').call(
				this.inner, pageIndex, colorMode
			);
		return validateSvgResult(result, pageIndex);
	}

	resolvePages(selection: string): number[] {
		this.assertActive();
		return Array.from(this.inner.resolve_pages(selection));
	}

	async exportPdf(pageIndices: number[], colorMode: ColorMode, onProgress?: WorkListener): Promise<PdfRenderResult> {
		this.assertActive();
		const result = onProgress
			? requireWasmMethod(this.inner.render_pdf_pages_detailed_with_progress, 'live progress').call(
				this.inner, new Uint32Array(pageIndices), colorMode, nativeProgressCallback(onProgress)
			)
			: requireWasmMethod(this.inner.render_pdf_pages_detailed, 'PDF rendering reports').call(
				this.inner, new Uint32Array(pageIndices), colorMode
			);
		return validatePdfResult(result, pageIndices);
	}

	debug(request: DebugRequest): unknown {
		this.assertActive();
		if (!this.inner.debug) throw new Error("Rebuild WASM to enable the debugger.");
		return JSON.parse(this.inner.debug(JSON.stringify(request)));
	}

	dispose(): void {
		if (this.disposed) return;
		this.disposed = true;
		try {
			this.inner.dispose?.();
		} finally {
			this.inner.free?.();
		}
	}

	private assertActive(): void {
		if (this.disposed) throw new Error('The document session has been disposed.');
	}
}
