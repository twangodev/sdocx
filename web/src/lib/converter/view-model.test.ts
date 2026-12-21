import { describe, expect, it } from 'vitest';
import { pdfPreviewLayout, toInspectionView } from './view-model';

describe('inspection presentation', () => {
	it('reads visible sheet dimensions in layout order only for notes using PDF paper', () => {
		const blank = { page: { width: 300, height: 500 } };
		const imported = { page: { width: 300, height: 200, background: { pdf_paper: [{}] } } };
		const layout = { pages: [imported, blank] };
		expect(pdfPreviewLayout({ layout }, 2)).toEqual([
			{ width: 300, height: 200, hasPdf: true }, { width: 300, height: 500, hasPdf: false }
		]);
		expect(pdfPreviewLayout({ layout }, 3)).toEqual([]);
		expect(pdfPreviewLayout({ layout: { pages: [blank] } }, 1)).toEqual([]);
		expect(pdfPreviewLayout({ layout: { pages: [imported, {}] } }, 2)).toEqual([]);
	});

	it('reads both document metadata and parser diagnostics', () => {
		const view = toInspectionView({
			document: {
				metadata: {
					format_version: 5500,
					page_dimensions: [1440, 1920],
					media_assets: [{ name: 'image.png' }],
					note_title: { text: 'Field notes' }
				}
			},
			report: {
				diagnostics: [
					{ code: 'UnknownObjectType', message: 'Skipped a future object', archive_entry: '1.page' }
				]
			}
		});

		expect(view.title).toBe('Field notes');
		expect(view.formatVersion).toBe('5500');
		expect(view.dimensions).toBe('1440 × 1920');
		expect(view.mediaCount).toBe(1);
		expect(view.diagnostics).toEqual([
			{
				code: 'UnknownObjectType',
				message: 'Skipped a future object',
				entry: '1.page'
			}
		]);
	});

	it('degrades safely when future inspection fields are absent', () => {
		expect(toInspectionView(null)).toMatchObject({ mediaCount: 0, diagnostics: [] });
	});
});
