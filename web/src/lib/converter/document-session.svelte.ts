import { SvelteMap } from 'svelte/reactivity';
import { svgBlob } from '../svg-image';
import type { DebugRequest } from '$lib/debugger/model';
import {
	ConverterClient,
	type ConverterClientPort,
	type ProgressListener
} from './client';
import { downloadBlob, sanitizeStem } from './files';
import { buildDocumentExport } from './document-export';
import {
	assertAcceptedFile,
	isLargeFile,
	type ColorMode,
	type DocumentSummary,
	type PageRenderReport,
	type PdfRenderTarget,
	type SvgRenderResult,
	type WorkerPhase
} from './protocol';
import { exportDetails, requiresWholeDocument, type ExportRequest } from './export-options';
import { pdfPreviewLayout, toInspectionView, type InspectionView, type PreviewPage } from './view-model';
import { THUMBNAIL_EDGE } from '../library/thumbnail';
import { pageReport } from './render-reports';
import { PdfPreviewQueue, samePdfTarget } from './pdf-preview-queue';
import { pendingProgress, type ProcessingProgress, type WorkListener } from './progress';

export interface RenderedPage {
	file: File;
	pageIndex: number;
	svg: string;
}

interface DocumentSessionOptions {
	onPageRendered?: (page: RenderedPage) => void;
	onResetView?: () => void;
	createClient?: (onProgress: ProgressListener) => ConverterClientPort;
}

export class DocumentSession {
	activeFile = $state<File | null>(null);
	summary = $state<DocumentSummary | null>(null);
	details = $state<InspectionView | null>(null);
	colorMode = $state<ColorMode>('auto');
	invertPdfPaper = $state(false);
	previewUrls = $state<string[]>([]);
	readonly previewErrors = new SvelteMap<number, string>();
	pdfLayout = $state.raw<PreviewPage[]>([]);
	previewReports = $state<PageRenderReport[]>([]);
	previewColorMode = $state<ColorMode>('auto');
	exportReports = $state<PageRenderReport[]>([]);
	exportColorMode = $state<ColorMode>('auto');
	phase = $state<WorkerPhase | null>(null);
	status = $state('Waiting for a document');
	error = $state('');
	parsing = $state(false);
	rendering = $state(false);
	exporting = $state(false);
	exportProgress = $state('');
	progress = $state<ProcessingProgress | null>(null);
	exportWork = $state<ProcessingProgress | null>(null);

	private client: ConverterClientPort | undefined;
	private documentGeneration = 0;
	private previewGeneration = 0;
	private previewQueue?: PdfPreviewQueue;
	private previewWindow?: ReadonlyMap<number, PdfRenderTarget>;
	private readonly onResetView?: () => void;
	private readonly onPageRendered?: (page: RenderedPage) => void;
	private readonly createClient: (onProgress: ProgressListener) => ConverterClientPort;

	constructor(options: DocumentSessionOptions = {}) {
		this.onResetView = options.onResetView;
		this.onPageRendered = options.onPageRendered;
		this.createClient = options.createClient ?? ((onProgress) => new ConverterClient(onProgress));
	}

	get hasDocument(): boolean {
		return this.summary !== null && this.activeFile !== null;
	}

	get stem(): string {
		return this.activeFile ? sanitizeStem(this.activeFile.name) : 'document';
	}

	start(): () => void {
		this.client = this.createClient((event) => {
			if (event.operation !== 'load' || !this.isCurrentDocument(event.generation)) return;
			this.phase = event.phase;
			this.status = event.message;
			this.progress = event.progress;
		});
		return () => this.destroy();
	}

	destroy(): void {
		this.documentGeneration += 1;
		this.resetWork();
		this.client?.destroy();
		this.client = undefined;
		this.releasePreviews();
		this.previewReports = [];
		this.exportReports = [];
	}

	async load(file: File): Promise<void> {
		this.error = '';
		try {
			assertAcceptedFile(file);
		} catch (cause) {
			this.error = messageFrom(cause);
			this.status = 'Could not open document';
			return;
		}

		if (
			isLargeFile(file) &&
			!window.confirm(
				'This file is over 100 MiB. Parsing may use substantial memory. Continue locally?'
			)
		) {
			return;
		}

		const generation = ++this.documentGeneration;
		try {
			this.clearDocument();
			this.activeFile = file;
			this.parsing = true;
			this.status = 'Reading file from this device';
			this.phase = 'loading';
			this.progress = pendingProgress('reading');
			const bytes = await file.arrayBuffer();
			if (!this.isCurrentDocument(generation)) return;
			const nextSummary = await this.requireClient().load(bytes, generation);
			if (!this.isCurrentDocument(generation)) return;
			this.summary = nextSummary;
			this.pdfLayout = pdfPreviewLayout(nextSummary.inspection, nextSummary.pageCount);
			this.details = toInspectionView(nextSummary.inspection);
			this.status = `${nextSummary.pageCount} ${nextSummary.pageCount === 1 ? 'page' : 'pages'} ready`;
			this.phase = 'ready';
			this.progress = null;

			if (nextSummary.pageCount > 0) await this.renderPreviews();
		} catch (cause) {
			if (!this.isCurrentDocument(generation)) return;
			this.clearDocument();
			this.error = messageFrom(cause);
			this.status = 'Could not open document';
		} finally {
			if (this.isCurrentDocument(generation)) this.parsing = false;
		}
	}

	debug(request: DebugRequest): Promise<unknown> {
		return this.requestCurrentDocument((client) => {
			if (!client.debug) throw new Error('Debugger unavailable');
			return client.debug(request);
		}, 'Document replaced');
	}

	async close(): Promise<void> {
		const generation = ++this.documentGeneration;
		try {
			await this.requireClient().dispose(generation);
		} finally {
			if (this.isCurrentDocument(generation)) {
				this.clearDocument();
				this.status = 'Waiting for a document';
			}
		}
	}

	cancel(): void {
		this.documentGeneration += 1;
		try {
			this.client?.cancel();
		} finally {
			this.clearDocument();
			this.status = 'Processing cancelled';
		}
	}

	async setColorMode(colorMode: ColorMode): Promise<void> {
		this.colorMode = colorMode;
		await this.renderPreviews();
	}

	togglePdfInversion(): void {
		if (!this.previewWindow || !this.pdfLayout.length) return;
		this.invertPdfPaper = !this.invertPdfPaper;
		for (const index of this.previewErrors.keys()) {
			if (this.pdfLayout[index]?.hasPdf) this.previewErrors.delete(index);
		}
		void this.previewQueue?.update(this.previewTargets(this.previewWindow));
	}

	private previewTargets(pages: ReadonlyMap<number, PdfRenderTarget>): ReadonlyMap<number, PdfRenderTarget> {
		if (!this.invertPdfPaper) return pages;
		const targets = new Map(pages);
		for (const [index, target] of pages) {
			if (!this.pdfLayout[index]?.hasPdf) continue;
			const view = typeof target === 'number' ? { pageWidth: target } : target;
			targets.set(index, { ...view, inverted: true });
		}
		return targets;
	}

	setPreviewWindow(pages: ReadonlyMap<number, PdfRenderTarget>): void {
		for (const index of this.previewErrors.keys()) {
			if (!samePdfTarget(pages.get(index), this.previewWindow?.get(index))) this.previewErrors.delete(index);
		}
		this.previewWindow = pages;
		void this.previewQueue?.update(this.previewTargets(pages));
	}

	async renderThumbnailSvg(file: File): Promise<string> {
		if (this.activeFile !== file) throw new Error('Document replaced.');
		const result = await this.requestCurrentDocument(client => client.renderPage(0, 'auto', undefined, THUMBNAIL_EDGE));
		return result.svg;
	}

	async renderExportPreview(pageIndex: number, colorMode: ColorMode, onProgress?: WorkListener): Promise<SvgRenderResult> {
		if (!this.summary || !this.activeFile) throw new Error('No document loaded.');
		if (!Number.isInteger(pageIndex) || pageIndex < 0 || pageIndex >= this.summary.pageCount) {
			throw new Error('Select a valid preview page.');
		}
		return this.renderCurrentPage(pageIndex, colorMode, onProgress);
	}

	resolvePages(selection: string): Promise<number[]> {
		return this.requestCurrentDocument((client) => client.resolvePages(selection));
	}

	async downloadExport(request: ExportRequest): Promise<void> {
		if (!this.summary || !this.activeFile || this.exporting) return;
		const isCurrent = this.captureDocumentCheck();
		const stem = this.stem;
		const sourceName = this.activeFile.name;
		const pageCount = this.summary.pageCount;
		const colorMode = request.colorMode ?? this.colorMode;
		const client = this.requireClient();
		const { format, pngScale } = request;
		const indices = requiresWholeDocument(format)
			? Array.from({ length: pageCount }, (_, index) => index)
			: [...request.pageIndices];
		const { filename } = exportDetails({ format, pageIndices: indices, pngScale }, pageCount, stem);
		const assertCurrent = () => {
			if (!isCurrent()) throw new Error('Export cancelled.');
		};
		const onProgress = forwardProgressWhile(
			() => isCurrent() && this.exporting,
			(progress) => { this.exportWork = progress; }
		);
		this.exportReports = [];
		this.exportColorMode = colorMode;
		await this.withExport(isCurrent, async () => {
			const { blob, reports } = await buildDocumentExport({
				client, format, pngScale, indices, pageCount, colorMode, stem, sourceName, pdfLayout: this.pdfLayout,
				assertCurrent, onProgress,
				onStatus: (status) => { this.exportProgress = status; },
				onWork: (progress) => { this.exportWork = progress; }
			});
			assertCurrent();
			downloadBlob(blob, filename);
			this.exportReports = reports;
		});
	}

	private async renderPreviews(): Promise<void> {
		if (!this.summary || this.summary.pageCount === 0) return;
		const previewGeneration = ++this.previewGeneration;
		const isCurrentDocument = this.captureDocumentCheck();
		const isCurrent = () => previewGeneration === this.previewGeneration && isCurrentDocument();
		const onProgress = forwardProgressWhile(isCurrent, (progress) => { this.progress = progress; });
		const pageCount = this.summary.pageCount;
		const colorMode = this.colorMode;
		this.rendering = true;
		this.phase = 'rendering';
		this.progress = pendingProgress('preparing');
		this.error = '';
		this.releasePreviews();
		this.previewUrls = Array(pageCount).fill('');
		this.previewReports = [];
		this.previewColorMode = colorMode;
		try {
			if (this.pdfLayout.length) {
				this.previewQueue = new PdfPreviewQueue({
					render: (index, target) => this.requireClient().renderPage(
						index, colorMode, this.rendering ? onProgress : undefined, target
					),
					show: page => this.showPreview(page),
					release: index => this.releasePreview(index),
					fail: (index, cause) => { this.previewErrors.set(index, messageFrom(cause)); }
				});
				this.previewWindow ??= new Map([[0, this.pdfLayout[0].width]]);
				await this.previewQueue.update(this.previewTargets(this.previewWindow));
			} else {
				for (let index = 0; index < pageCount; index += 1) {
					this.status = `Rendering page ${index + 1} of ${pageCount}`;
					const result = await this.requireClient().renderPage(index, colorMode, onProgress);
					if (!isCurrent()) return;
					this.showPreview(result);
				}
			}
			if (isCurrent()) this.status = `${pageCount} ${pageCount === 1 ? 'page' : 'pages'} ready`;
		} catch (cause) {
			if (isCurrent()) this.error = messageFrom(cause);
		} finally {
			if (isCurrent()) {
				this.rendering = false;
				this.phase = this.error ? null : 'ready';
				this.progress = null;
			}
		}
	}

	private resetWork(): void {
		this.previewGeneration += 1;
		this.previewWindow = undefined;
		this.parsing = false;
		this.rendering = false;
		this.exporting = false;
		this.phase = null;
		this.progress = null;
		this.exportWork = null;
		this.exportProgress = '';
	}

	private clearDocument(): void {
		this.resetWork();
		this.releasePreviews();
		this.previewReports = [];
		this.exportReports = [];
		this.activeFile = null;
		this.summary = null;
		this.pdfLayout = [];
		this.invertPdfPaper = false;
		this.details = null;
		this.onResetView?.();
	}

	private showPreview(result: SvgRenderResult): void {
		const index = result.page_index;
		const report = pageReport(result);
		const existing = this.previewQueue
			? this.previewReports.findIndex(item => item.page_index === index)
			: -1;
		if (existing < 0) {
			this.previewReports.push(report);
			if (this.activeFile) this.onPageRendered?.({ file: this.activeFile, pageIndex: index, svg: result.svg });
		} else {
			this.previewReports[existing] = report;
		}
		const url = URL.createObjectURL(svgBlob(result.svg));
		this.releasePreview(index);
		this.previewErrors.delete(index);
		this.previewUrls[index] = url;
	}

	private releasePreview(index: number): void {
		const url = this.previewUrls[index];
		if (!url) return;
		URL.revokeObjectURL(url);
		this.previewUrls[index] = '';
	}

	private releasePreviews(): void {
		this.previewQueue?.dispose();
		this.previewQueue = undefined;
		this.previewErrors.clear();
		for (const url of this.previewUrls) {
			if (url) URL.revokeObjectURL(url);
		}
		this.previewUrls = [];
	}

	private async withExport(isCurrent: () => boolean, task: () => Promise<void>): Promise<void> {
		this.exporting = true;
		this.error = '';
		this.exportProgress = 'Preparing download';
		this.exportWork = pendingProgress('preparing');
		try {
			await task();
			if (isCurrent()) this.status = 'Download started';
		} catch (cause) {
			if (isCurrent()) this.error = messageFrom(cause);
		} finally {
			if (isCurrent()) {
				this.exporting = false;
				this.exportProgress = '';
				this.exportWork = null;
			}
		}
	}

	private isCurrentDocument(generation: number): boolean {
		return generation === this.documentGeneration;
	}

	private captureDocumentCheck(): () => boolean {
		const generation = this.documentGeneration;
		return () => this.isCurrentDocument(generation);
	}

	private async requestCurrentDocument<T>(
		request: (client: ConverterClientPort, isCurrent: () => boolean) => Promise<T>,
		replacedMessage = 'Document replaced.'
	): Promise<T> {
		const isCurrent = this.captureDocumentCheck();
		const result = await request(this.requireClient(), isCurrent);
		if (!isCurrent()) throw new Error(replacedMessage);
		return result;
	}

	private renderCurrentPage(
		pageIndex: number,
		colorMode: ColorMode,
		onWork?: WorkListener
	): Promise<SvgRenderResult> {
		return this.requestCurrentDocument((client, isCurrent) => {
			if (!onWork) return client.renderPage(pageIndex, colorMode);
			return client.renderPage(pageIndex, colorMode, forwardProgressWhile(isCurrent, onWork));
		});
	}

	private requireClient(): ConverterClientPort {
		if (!this.client) throw new Error('The converter is not ready yet.');
		return this.client;
	}
}

function forwardProgressWhile(isCurrent: () => boolean, onWork: WorkListener): ProgressListener {
	return ({ progress }) => {
		if (isCurrent()) onWork(progress);
	};
}

function messageFrom(cause: unknown): string {
	return cause instanceof Error ? cause.message : 'The document could not be processed.';
}
