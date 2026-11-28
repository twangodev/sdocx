import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { zipSync } from 'fflate';
import { PDFDocument, PDFHexString, PDFObjectParser, PDFString } from 'pdf-lib';
import { pdfObjectText } from '../fixtures/pdf-objects';
import { expect, test } from '../fixtures/browser';
import { join, zero, u16, u32, f32, f64, frame, lengthPrefixedUtf16, objectBase, singleLayerPage } from '../fixtures/wdoc';

interface CellLayout {
	text: string;
	width: number;
	fontSize: number | null;
	runs: { positions: number[]; baseline: number }[];
}

function cellNote(source: CellLayout, offset: number) {
	const width = source.width;
	const bbox = [0, 0, width, 1000];
	const base = objectBase('tx', bbox);
	const label = Buffer.from(source.text, 'utf16le');
	const spans = source.fontSize === null ? [] : [
		join(u16(20), ...[3, 0, source.text.length, 1].map(u32), f32(source.fontSize)),
		join(u16(20), ...[1, 0, source.text.length, 1, 0xff252525].map(u32))
	];
	const paragraph = join(u32(1), u16(16), ...[3, 0, 1, 2].map(u32));
	const common = join(u32(source.text.length), label, u32(spans.length), ...spans, paragraph, zero(16), zero(11));
	const text = join(base, frame(6, 0), frame(7, 1, zero(0), join(u32(common.length), common)));
	const record = (fixed: Buffer) => join(u32(0), Buffer.from([1, 0, 1, 0]), fixed);
	const cell = record(join(...[0, 1, 1, 0].map(u32), ...bbox.map(f64), zero(1), u32(text.length), text));
	const row = record(join(f32(1000), u32(0), u32(1), u32(cell.length), cell));
	const table = join(base, frame(22, 12, zero(0), join(u32(1), f32(width), u32(1), u32(row.length), row), 4));
	const objectSpan = join(u32(1), u32(0), u32(1), u32(table.length + 20), u32(table.length), u32(22), table, u32(0), u32(1), u32(0));
	const bodyCommon = join(u32(1), u16(0xfffc), u32(0), u32(0), ...[offset, 0, 0, 0].map(f32), zero(1), u16(1), u32(0), u32(1), objectSpan);
	const body = join(base, frame(6, 0), frame(7, 1, zero(0), join(u32(bodyCommon.length), bodyCommon)));
	const emptyCommon = join(u32(0), u32(0), u32(0), zero(16), zero(11));
	const title = join(base, frame(6, 0), frame(7, 1, zero(0), join(u32(emptyCommon.length), emptyCommon)));

	const note = join(zero(4), Buffer.from([1, 0, 1, 0]), u32(5500), lengthPrefixedUtf16('cell'), u32(12), zero(16), ...[800, 1600, 0, 0, 4000].map(u32), u32(title.length), title, u32(body.length), body, u32(360), u32(1600));
	note.writeUInt32LE(note.length, 0);
	const completeNote = join(note, lengthPrefixedUtf16('Samsung Notes'));
	const tag = join(u32(5500), lengthPrefixedUtf16('cell'), zero(8), u32(0), lengthPrefixedUtf16(''), u32(800), f32(1600), lengthPrefixedUtf16('Samsung Notes'), u32(4), u32(4), lengthPrefixedUtf16(''), u32(4000), zero(8), u32(0), u16(0), Buffer.from('Document for S-Pen SDK'));
	return zipSync({
		'note.note': join(completeNote, createHash('sha256').update(completeNote).digest()),
		'cell.page': singleLayerPage('cell', 800, 1600),
		'end_tag.bin': join(u16(tag.length), tag)
	});
}

interface ParsedTableCell {
	content: {
		text: string;
		font_size: number;
		gravity: number;
		color: { r: number; g: number; b: number };
	};
}

interface ParsedTable {
	column_widths: number[];
	rows: { height: number; cells: ParsedTableCell[] }[];
	style: { content_bbox: { x_min: number; y_min: number; x_max: number; y_max: number } };
}

test('public block table preview and PDF retain captured per-run native clips', async ({ page, browserName }) => {
	test.skip(browserName !== 'chromium', 'Chromium preview and vector exports are the immediate target.');
	const note = await readFile(resolve('../crates/sdocx/tests/fixtures/native_body_table.sdocx'));
	expect(createHash('sha256').update(note).digest('hex')).toBe('68d94a73f18d44e28ecc41de819171f01fbca2d497808680797a2ecc654e735a');
	await page.route('https://rybbit.twango.dev/api/script.js', route => route.fulfill({ body: '' }));
	await page.goto('/');
	const result = await page.evaluate(async note => {
		const module = await import(`${location.origin}/wasm/sdocx_wasm.js`);
		await module.default();
		const session = new module.DocumentSession(new Uint8Array(note));
		try {
			const parsed = session.inspection().document.metadata.note_text;
			const svg = session.render_svg(0, 'light');
			const document = new DOMParser().parseFromString(svg, 'image/svg+xml');
			const groups = [...document.querySelectorAll('text')].map(text => {
				const clips: number[][] = [];
				for (let ancestor: Element | null = text; ancestor; ancestor = ancestor.parentElement) {
					const clip = ancestor.getAttribute('clip-path');
					if (!clip) continue;
					const rect = document.getElementById(clip.slice(5, -1))!.querySelector('rect')!;
					clips.push(['x', 'y', 'width', 'height'].map(attribute => Number(rect.getAttribute(attribute))));
				}
				return {
					source: text.textContent,
					origin: ['x', 'y'].map(attribute => Number(text.getAttribute(attribute))),
					positions: [...text.querySelectorAll('tspan')].flatMap(span => span.getAttribute('x')!.trim().split(/\s+/).map(Number)),
					clips
				};
			});
			const metadata = session.inspection().document.metadata;
			return { parsed, dimensions: metadata.default_page_dimensions, padding: metadata.flow_page_padding, pageMode: metadata.page_mode, groups, images: document.querySelectorAll('image, foreignObject').length, pdf: Array.from(session.render_pdf(0, 'light')) as number[] };
		} finally { session.free(); }
	}, [...note]);
	expect(result.parsed.text).toBe('\ufffc');
	expect(result.parsed.font_size ?? null).toBeNull();
	expect(result.parsed.spans).toEqual([]);
	expect(result.parsed.object_spans[0].layout_option).toBe('Block');
	expect(result.parsed.object_spans[0].layout_constraint).toBe('OverPages');
	expect(result.dimensions).toEqual([360, 600]);
	expect(result.padding).toEqual([0, 0]);
	expect(result.pageMode ?? 0).toBe(0);
	const [width, height] = [240, 600];
	expect(result.parsed.bbox).toEqual({ x_min: 0, y_min: 0, x_max: width, y_max: height });
	const table = result.parsed.object_spans[0].content.Table as ParsedTable;
	const texts = ['AV\nTo\nlast', 'To', 'A\u0301B', 'last'];
	expect(table.style.content_bbox).toEqual({ x_min: 0, y_min: 0, x_max: 160, y_max: 8 });
	expect(table.column_widths).toEqual([80, 80]);
	expect(table.rows.map(row => row.height)).toEqual([4, 4]);
	const cells = table.rows.flatMap(row => row.cells);
	for (const [index, cell] of cells.entries()) {
		expect(cell.content.text).toBe(texts[index]);
		expect(cell.content.font_size).toBe(17);
		expect(cell.content.gravity).toBe(1);
		expect(cell.content.color).toEqual({ r: 37, g: 37, b: 37 });
	}
	const expectedRuns = [
		{ text: 'AV', x: [29.40609359741211, 39.77390670776367], y: 31 },
		{ text: 'To', x: [0, 9.31820297241211], y: 53.95000076293945 },
		{ text: 'last', x: [0, 4.130000114440918, 13.380000114440918, 22.150001525878906], y: 76.90000534057617 },
		{ text: 'To', x: [110.49089813232422, 119.80910110473633], y: 31 },
		{ text: 'A\u0301B', x: [29.165000915527344, 40.255001068115234], y: 100, clip: [29.165000915527344, 84.50656127929688, 50.834999084472656, 105.94999694824219] },
		{ text: 'last', x: [106.1500015258789, 110.28000259399414, 119.53000259399414, 128.3000030517578], y: 100, clip: [106.1500015258789, 84.50656127929688, 133.85000610351562, 105.94999694824219] },
	];
	expect(result.groups).toHaveLength(expectedRuns.length);
	for (const [index, group] of result.groups.entries()) {
		const run = expectedRuns[index];
		expect(group.origin).toEqual([run.x[0], run.y]);
		expect(group.positions).toEqual(run.x);
		expect(group.source).toBe(run.text);
		expect(group.clips.at(-1)).toEqual([0, 0, width, height]);
		expect(group.clips).toHaveLength(run.clip ? 2 : 1);
		if (run.clip) {
			const [left, top, right, bottom] = run.clip;
			expect(group.clips[0]).toEqual([left, top, right - left, bottom - top]);
		}
	}
	expect(result.groups.flatMap(group => group.clips.slice(0, -1))).toHaveLength(2);
	expect(result.images).toBe(0);
	const pdf = await PDFDocument.load(new Uint8Array(result.pdf));
	const objects = pdfObjectText(pdf);
	const dictionaries = objects.dictionaries();
	const contents = objects.decodedStreams();
	expect(dictionaries).toContain('/ToUnicode');
	expect(dictionaries).toContain('/FontFile2');
	expect(dictionaries).not.toMatch(/\/Subtype \/Image\b/);
	const actualText = [...contents.matchAll(/\/ActualText\b/g)].map(match => {
		const value = PDFObjectParser.forBytes(Buffer.from(contents.slice(match.index! + match[0].length), 'latin1'), pdf.context).parseObject();
		if (!(value instanceof PDFHexString || value instanceof PDFString)) throw new Error('PDF ActualText must be a string.');
		return value.decodeText();
	});
	expect(actualText).toEqual(result.groups.map(group => group.source));
});

test('certified cell text preserves captured runs, wrapping and translated selectable vector exports', async ({ page, browserName }) => {
	test.skip(browserName !== 'chromium', 'Chromium preview and vector exports are the immediate target.');
	const cases: CellLayout[] = [
		{ text: 'AV abc', width: 40, fontSize: null, runs: [
			{ positions: [4.75341796875], baseline: 50 },
			{ positions: [4.09423828125], baseline: 117.5 },
			{ positions: [13.81103515625], baseline: 185 },
			{ positions: [6.4013671875], baseline: 252.5 },
			{ positions: [5.97412109375], baseline: 320 },
			{ positions: [6.9140625], baseline: 387.5 },
		] },
		{ text: 'AV abc', width: 80, fontSize: 17, runs: [
			{ positions: [13.456092834472656, 23.82390594482422, 34.64390563964844, 38.853904724121094, 48.103904724121094, 57.64390563964844], baseline: 17 },
		] },
		{ text: 'AV\n\nTo', width: 80, fontSize: 17, runs: [
			{ positions: [29.40609359741211, 39.77390670776367], baseline: 17 },
			{ positions: [0, 9.31820297241211], baseline: 62.90000534057617 },
		] },
	];
	await page.route('https://rybbit.twango.dev/api/script.js', route => route.fulfill({ body: '' }));
	await page.goto('/');
	const results = await page.evaluate(async notes => {
		const module = await import(`${location.origin}/wasm/sdocx_wasm.js`);
		await module.default();
		return notes.map(note => {
			const session = new module.DocumentSession(new Uint8Array(note));
			try {
				const svg = session.render_svg(0, 'light');
				const document = new DOMParser().parseFromString(svg, 'image/svg+xml');
				return {
					constraint: session.inspection().document.metadata.note_text.object_spans[0].layout_constraint,
					groups: [...document.querySelectorAll('text')].map(text => ({
						source: text.textContent,
						spans: [...text.querySelectorAll('tspan')].map(span => ({
							x: span.getAttribute('x')!.trim().split(/\s+/).map(Number),
							y: Number(span.getAttribute('y')),
							size: Number(span.getAttribute('font-size'))
						}))
					})),
					images: document.querySelectorAll('image, foreignObject').length,
					pdf: Array.from(session.render_pdf(0, 'light')) as number[]
				};
			} finally { session.free(); }
		});
	}, cases.flatMap(source => [0, 1, 100].map(offset => [...cellNote(source, offset)])));
	for (const [index, source] of cases.entries()) {
		const original = results[index * 3];
		const translated = results[index * 3 + 1];
		const largeTranslation = results[index * 3 + 2];
		const expected = source.runs;
		expect(original.constraint).toBe('Normal');
		expect(translated.constraint).toBe('Normal');
		expect(largeTranslation.constraint).toBe('Normal');
		expect(original.groups).toHaveLength(expected.length);
		expect(original.groups.map(group => group.source).join('')).toBe(source.text.replaceAll('\n', ''));
		const xShift = original.groups[0].spans[0].x[0] - expected[0].positions[0];
		const yShift = original.groups[0].spans[0].y - expected[0].baseline;
		for (const [run, group] of original.groups.entries()) {
			const positions = group.spans.flatMap(span => span.x);
			expect(positions).toHaveLength(expected[run].positions.length);
			for (const [glyph, x] of positions.entries()) expect(x).toBe(expected[run].positions[glyph] + xShift);
			for (const span of group.spans) {
				expect(span.y).toBe(expected[run].baseline + yShift);
				expect(span.size).toBe(source.fontSize ?? 50);
			}
		}
		expect(translated.groups).toHaveLength(original.groups.length);
		for (const [run, group] of translated.groups.entries()) {
			expect(group.source).toBe(original.groups[run].source);
			for (const [span, value] of group.spans.entries()) {
				expect(value.x).toEqual(original.groups[run].spans[span].x.map(x => x + 1));
				expect(value.y).toBe(original.groups[run].spans[span].y);
			}
		}
		if (source.text.includes('\n\n')) {
			const localX = expected[0].positions[0];
			expect(Math.fround(localX + 100)).not.toBe(localX + 100);
		}
		for (const result of [original, translated, largeTranslation]) {
			expect(result.groups.map(group => group.source).join('')).toBe(source.text.replaceAll('\n', ''));
			expect(result.images).toBe(0);
			const pdf = await PDFDocument.load(new Uint8Array(result.pdf));
			const objects = pdfObjectText(pdf);
			const dictionaries = objects.dictionaries();
			const contents = objects.decodedStreams();
			expect(dictionaries).toContain('/ToUnicode');
			expect(dictionaries).toContain('/FontFile2');
			expect(dictionaries).not.toMatch(/\/Subtype \/Image\b/);
			expect(contents).toMatch(/\b(?:Tj|TJ)\b/);
			const actualText = [...contents.matchAll(/\/ActualText\b/g)].map(match => {
				const value = PDFObjectParser.forBytes(Buffer.from(contents.slice(match.index! + match[0].length), 'latin1'), pdf.context).parseObject();
				if (!(value instanceof PDFHexString || value instanceof PDFString)) throw new Error('PDF ActualText must be a string.');
				return value.decodeText();
			});
			expect(actualText.join('')).toBe(source.text.replaceAll('\n', ''));
		}
	}
});
