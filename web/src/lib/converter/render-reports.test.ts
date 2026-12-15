import { describe, expect, it } from 'vitest';
import { renderNoticeCount, reportPageLabel, resultTransfers, validatePdfResult, validateSvgResult } from './render-reports';

function page(page_index: number) {
	return {
		page_index,
		source_page_index: page_index,
		text_diagnostics: [{ kind: 'FutureFontNotice', family: 'Example', codepoints: [0x1f600], detail: { fallback: true } }],
		object_diagnostics: [{ kind: 'FutureObjectNotice', anchor_utf16: -1, source: 'retained' }],
		geometry_diagnostics: [{ kind: 'FutureGeometryNotice', object_uuid: 'line-id', source_offset: 123, source: { retained: true } }],
		paint_diagnostics: [{ kind: 'FuturePaintNotice', role: 'Fill' as const, object_uuid: 'shape-id', source_offset: null, source: { saved: true } }],
		background_diagnostics: [{ kind: 'pdf_paper_omitted', record_count: 2 }]
	};
}

describe('render report boundary', () => {
	it('preserves unfamiliar kinds and additional fields without an enum whitelist', () => {
		const result = { ...page(2), source_page_index: 9, svg: '<svg/>', future_summary: { count: 1 } };
		expect(validateSvgResult(result, 2)).toBe(result);
		expect(validateSvgResult(result, 2).text_diagnostics[0].detail).toEqual({ fallback: true });
		expect(validateSvgResult(result, 2).source_page_index).toBe(9);
		expect(validateSvgResult(result, 2).geometry_diagnostics[0].source).toEqual({ retained: true });
		expect(validateSvgResult(result, 2).paint_diagnostics[0].source).toEqual({ saved: true });
		expect(renderNoticeCount([result])).toBe(5);
		expect(reportPageLabel(result)).toBe('Page 3');
		expect(() => validateSvgResult(result, 1)).toThrow(/invalid SVG/);
		expect(() => validateSvgResult({ ...result, text_diagnostics: [{ kind: 'FutureNotice', family: '', codepoints: ['65'] }] }, 2)).toThrow(/invalid SVG/);
		expect(() => validateSvgResult({ ...result, object_diagnostics: [{ kind: 'FutureNotice', anchor_utf16: 0.5 }] }, 2)).toThrow(/invalid SVG/);
	});

	it('accepts Rust optional source offsets and rejects malformed geometry identities', () => {
		const result = { ...page(0), svg: '<svg/>' };
		for (const source_offset of [null, undefined, 0, 42]) {
			expect(() => validateSvgResult({ ...result, geometry_diagnostics: [{ kind: 'FutureNotice', object_uuid: 'id', source_offset }] }, 0)).not.toThrow();
		}
		for (const source_offset of [-1, 0.5, NaN, Number.MAX_SAFE_INTEGER + 1, '42']) {
			expect(() => validateSvgResult({ ...result, geometry_diagnostics: [{ kind: 'FutureNotice', object_uuid: 'id', source_offset }] }, 0)).toThrow(/invalid SVG/);
		}
		expect(() => validateSvgResult({ ...result, source_page_index: undefined }, 0)).toThrow(/invalid SVG/);
		expect(() => validateSvgResult({ ...result, geometry_diagnostics: undefined }, 0)).toThrow(/invalid SVG/);
		expect(() => validateSvgResult({ ...result, geometry_diagnostics: [{ kind: 'FutureNotice', object_uuid: 42 }] }, 0)).toThrow(/invalid SVG/);
	});

	it('requires a typed paint role and identity while preserving unfamiliar paint kinds', () => {
		const result = { ...page(0), svg: '<svg/>' };
		for (const role of ['Fill', 'Outline']) {
			for (const source_offset of [null, undefined, 0, 42]) {
				expect(() => validateSvgResult({ ...result, paint_diagnostics: [{ kind: 'FuturePaintNotice', role, object_uuid: 'shape', source_offset }] }, 0)).not.toThrow();
			}
		}
		for (const role of [undefined, null, 'Stroke', 1]) {
			expect(() => validateSvgResult({ ...result, paint_diagnostics: [{ kind: 'FuturePaintNotice', role, object_uuid: 'shape' }] }, 0)).toThrow(/invalid SVG/);
		}
		for (const source_offset of [-1, 0.5, NaN, Number.MAX_SAFE_INTEGER + 1, '42']) {
			expect(() => validateSvgResult({ ...result, paint_diagnostics: [{ kind: 'FuturePaintNotice', role: 'Fill', object_uuid: 'shape', source_offset }] }, 0)).toThrow(/invalid SVG/);
		}
		expect(() => validateSvgResult({ ...result, paint_diagnostics: undefined }, 0)).toThrow(/invalid SVG/);
		expect(() => validateSvgResult({ ...result, paint_diagnostics: [{ kind: 'FuturePaintNotice', role: 'Fill', object_uuid: 42 }] }, 0)).toThrow(/invalid SVG/);
		expect(() => validateSvgResult({ ...result, paint_diagnostics: [{ kind: null, role: 'Fill', object_uuid: 'shape' }] }, 0)).toThrow(/invalid SVG/);
	});

	it('requires every physical page of a retained canvas in plan order', () => {
		const bytes = new Uint8Array([37, 80, 68, 70]);
		const paper = (index: number) => ({ ...page(0), paper_page: { index, count: 2 } });
		const result = { bytes, pages: [paper(0), paper(1)] };
		expect(validatePdfResult(result, [0]).pages.map(reportPageLabel)).toEqual(['PDF page 1', 'PDF page 2']);
		expect(() => validateSvgResult({ ...paper(0), svg: '<svg/>' }, 0)).toThrow(/invalid SVG/);
		expect(() => validatePdfResult(result, [1])).toThrow(/invalid PDF/);
		expect(() => validatePdfResult(result, [0, 0])).toThrow(/invalid PDF/);

		for (const pages of [
			[paper(0)],
			[paper(0), paper(0)],
			[paper(1), paper(0)],
			[paper(0), { ...paper(1), page_index: 1 }],
			[paper(0), { ...paper(1), source_page_index: 1 }],
			[paper(0), page(0)],
			[page(0), page(0)]
		]) {
			expect(() => validatePdfResult({ bytes, pages }, [0])).toThrow(/invalid PDF/);
		}
	});

	it('keeps PDF report order and repeats and transfers the nested owned bytes', () => {
		const result = { bytes: new Uint8Array([37, 80, 68, 70]), pages: [page(1), page(0), page(1)] };
		expect(validatePdfResult(result, [1, 0, 1])).toBe(result);
		expect(() => validatePdfResult(result, [0, 1, 1])).toThrow(/invalid PDF/);
		expect(() => validatePdfResult({ ...result, pages: result.pages.slice(0, 2) }, [1, 0, 1])).toThrow(/invalid PDF/);
		const transferred = structuredClone(result, { transfer: resultTransfers(result) });
		expect(result.bytes.byteLength).toBe(0);
		expect(Array.from(transferred.bytes)).toEqual([37, 80, 68, 70]);
		expect(transferred.pages.map(report => report.page_index)).toEqual([1, 0, 1]);
		expect(transferred.pages.map(report => report.geometry_diagnostics[0].object_uuid)).toEqual(['line-id', 'line-id', 'line-id']);
		expect(transferred.pages.map(report => report.paint_diagnostics[0])).toEqual([page(1).paint_diagnostics[0], page(0).paint_diagnostics[0], page(1).paint_diagnostics[0]]);
	});
});
