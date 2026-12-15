import type { PageRenderReport, PdfRenderResult, SourceObjectDiagnostic, SvgRenderResult } from './protocol';

function isRecord(value: unknown): value is Record<string, unknown> {
	return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function integerIn(value: unknown, min: number, max: number): value is number {
	return typeof value === 'number' && Number.isSafeInteger(value) && value >= min && value <= max;
}

function isSourceObjectDiagnostic(issue: unknown): issue is SourceObjectDiagnostic {
	return isRecord(issue)
		&& typeof issue.kind === 'string' && typeof issue.object_uuid === 'string'
		&& (issue.source_offset === undefined || issue.source_offset === null
			|| integerIn(issue.source_offset, 0, Number.MAX_SAFE_INTEGER));
}

function isPageReport(value: unknown): value is PageRenderReport {
	return isRecord(value)
		&& integerIn(value.page_index, 0, Number.MAX_SAFE_INTEGER)
		&& integerIn(value.source_page_index, 0, Number.MAX_SAFE_INTEGER)
		&& Array.isArray(value.text_diagnostics)
		&& value.text_diagnostics.every(issue => isRecord(issue)
			&& typeof issue.kind === 'string' && typeof issue.family === 'string'
			&& Array.isArray(issue.codepoints)
			&& issue.codepoints.every(point => integerIn(point, 0, 0xffffffff)))
		&& Array.isArray(value.object_diagnostics)
		&& value.object_diagnostics.every(issue => isRecord(issue)
			&& typeof issue.kind === 'string'
			&& integerIn(issue.anchor_utf16, -0x80000000, 0x7fffffff))
		&& Array.isArray(value.geometry_diagnostics)
		&& value.geometry_diagnostics.every(isSourceObjectDiagnostic)
		&& Array.isArray(value.background_diagnostics)
		&& value.background_diagnostics.every(issue => isRecord(issue)
			&& typeof issue.kind === 'string'
			&& (issue.record_count === undefined || integerIn(issue.record_count, 1, 0x7fffffff)))
		&& Array.isArray(value.paint_diagnostics)
		&& value.paint_diagnostics.every(issue => isSourceObjectDiagnostic(issue)
			&& (issue.role === 'Fill' || issue.role === 'Outline'));
}

export function validateSvgResult(value: unknown, pageIndex: number): SvgRenderResult {
	if (!isPageReport(value) || value.paper_page !== undefined || typeof value.svg !== 'string' || value.page_index !== pageIndex) {
		throw new Error('The renderer returned an invalid SVG page report.');
	}
	return value as SvgRenderResult;
}

function matchesPdfSelection(reports: unknown[], selected: readonly number[]): boolean {
	if (reports.length === 0) return false;
	const singleCanvas = selected.length === 1 && selected[0] === 0;
	for (const [index, report] of reports.entries()) {
		if (!isPageReport(report)) return false;
		const paper = report.paper_page;
		if (paper === undefined) {
			if (reports.length !== selected.length || report.page_index !== selected[index]) return false;
		} else if (!singleCanvas || report.page_index !== 0 || report.source_page_index !== 0
			|| !isRecord(paper) || paper.index !== index || paper.count !== reports.length) {
			return false;
		}
	}
	return true;
}

export function validatePdfResult(value: unknown, pageIndices: readonly number[]): PdfRenderResult {
	if (!isRecord(value) || !(value.bytes instanceof Uint8Array)
		|| !(value.bytes.buffer instanceof ArrayBuffer) || !Array.isArray(value.pages)
		|| !matchesPdfSelection(value.pages, pageIndices)) {
		throw new Error('The renderer returned an invalid PDF page report.');
	}
	return value as PdfRenderResult;
}

export function pageReport({ svg: _svg, ...report }: SvgRenderResult): PageRenderReport {
	return report;
}

export function reportPageLabel(report: PageRenderReport): string {
	return report.paper_page ? `PDF page ${report.paper_page.index + 1}` : `Page ${report.page_index + 1}`;
}

export function renderNoticeCount(reports: readonly PageRenderReport[]): number {
	return reports.reduce((count, report) => count + report.text_diagnostics.length + report.object_diagnostics.length + report.geometry_diagnostics.length + report.paint_diagnostics.length + report.background_diagnostics.length, 0);
}

export function diagnosticLabel(kind: string): string {
	return kind.replace(/([a-z0-9])([A-Z])/g, '$1 $2').replace(/[_-]+/g, ' ');
}

export function diagnosticObjectLocation(issue: SourceObjectDiagnostic): string {
	const object = `object ${issue.object_uuid || '(unnamed)'}`;
	return issue.source_offset == null ? object : `${object} · source byte ${issue.source_offset}`;
}

export function resultTransfers(value: unknown): Transferable[] {
	if (isRecord(value) && value.bytes instanceof Uint8Array && value.bytes.buffer instanceof ArrayBuffer) {
		return [value.bytes.buffer];
	}
	return [];
}
