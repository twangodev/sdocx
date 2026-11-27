import type { DebugRequest } from '$lib/debugger/model';
import type { ColorMode, DocumentSummary, PdfRenderResult, SvgRenderResult } from './protocol';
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

function callWasmMethod<Args extends unknown[], Result>(
	receiver: object,
	method: ((...args: Args) => Result) | undefined,
	feature: string,
	...args: Args
): Result {
	if (typeof method !== 'function') {
		throw new Error(`Rebuild the WASM package to enable ${feature}.`);
	}
	return method.call(receiver, ...args);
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
		const input = new Uint8Array(bytes);
		const session = onProgress
			? callWasmMethod(
				DocumentSession, DocumentSession.create_with_progress, 'live progress',
				input, nativeProgressCallback(onProgress)
			)
			: new DocumentSession(input);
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

	renderPage(pageIndex: number, colorMode: ColorMode, onProgress?: WorkListener): SvgRenderResult {
		this.assertActive();
		const result = onProgress
			? callWasmMethod(
				this.inner, this.inner.render_svg_detailed_with_progress, 'live progress',
				pageIndex, colorMode, nativeProgressCallback(onProgress)
			)
			: callWasmMethod(
				this.inner, this.inner.render_svg_detailed, 'SVG rendering reports', pageIndex, colorMode
			);
		return validateSvgResult(result, pageIndex);
	}

	resolvePages(selection: string): number[] {
		this.assertActive();
		return Array.from(this.inner.resolve_pages(selection));
	}

	async exportPdf(pageIndices: number[], colorMode: ColorMode, onProgress?: WorkListener): Promise<PdfRenderResult> {
		this.assertActive();
		const indices = new Uint32Array(pageIndices);
		const result = onProgress
			? callWasmMethod(
				this.inner, this.inner.render_pdf_pages_detailed_with_progress, 'live progress',
				indices, colorMode, nativeProgressCallback(onProgress)
			)
			: callWasmMethod(
				this.inner, this.inner.render_pdf_pages_detailed, 'PDF rendering reports', indices, colorMode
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
