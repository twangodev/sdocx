import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { zipSync } from 'fflate';
import { PDFDocument, PDFHexString, PDFObjectParser, PDFString } from 'pdf-lib';
import { pdfObjectText } from '../fixtures/pdf-objects';
import { expect, test } from '../fixtures/browser';
import { join, zero, u16, u32, f32, f64, frame, listNoteMetadata, objectBase, singleLayerPage } from '../fixtures/wdoc';

function cellNote(offset: number) {
	const width = 80;
	const bbox = [0, 0, width, 1000];
	const base = objectBase('tx', bbox);
	const source = 'AV\n\nTo';
	const label = Buffer.from(source, 'utf16le');
	const spans = [
		join(u16(20), ...[3, 0, source.length, 1].map(u32), f32(17)),
		join(u16(20), ...[1, 0, source.length, 1, 0xff252525].map(u32))
	];
	const paragraph = join(u32(1), u16(16), ...[3, 0, 1, 2].map(u32));
	const common = join(u32(source.length), label, u32(spans.length), ...spans, paragraph, zero(16), zero(11));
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

	return zipSync({
		...listNoteMetadata('cell', 800, 1600, 360, 1600, title, body),
		'cell.page': singleLayerPage('cell', 800, 1600)
	});
}

async function pdfText(bytes: number[]) {
	const pdf = await PDFDocument.load(new Uint8Array(bytes));
	const objects = pdfObjectText(pdf);
	const contents = objects.decodedStreams();
	expect(objects.dictionaries()).not.toMatch(/\/Subtype \/Image\b/);
	expect(contents).toMatch(/\b(?:Tj|TJ)\b/);
	return [...contents.matchAll(/\/ActualText\b/g)].map(match => {
		const value = PDFObjectParser.forBytes(Buffer.from(contents.slice(match.index! + match[0].length), 'latin1'), pdf.context).parseObject();
		if (!(value instanceof PDFHexString || value instanceof PDFString)) throw new Error('PDF ActualText must be a string.');
		return value.decodeText();
	});
}

test('native block table text retains its outer SVG clip and selectable PDF text', async ({ page, browserName }) => {
	test.skip(browserName !== 'chromium', 'Chromium preview and vector exports are the immediate target.');
	const note = await readFile(resolve('../crates/sdocx/tests/fixtures/native_body_table.sdocx'));
	await page.route('https://rybbit.twango.dev/api/script.js', route => route.fulfill({ body: '' }));
	await page.goto('/');
	const result = await page.evaluate(async note => {
		const module = await import(`${location.origin}/wasm/sdocx_wasm.js`);
		await module.default();
		const session = new module.DocumentSession(new Uint8Array(note));
		try {
			const svg = session.render_svg(0, 'light');
			const parsed = new DOMParser().parseFromString(svg, 'image/svg+xml');
			const root = document.importNode(parsed.documentElement, true) as unknown as SVGSVGElement;
			root.style.position = 'absolute';
			root.style.opacity = '0';
			document.body.append(root);
			try {
				const groups = [...root.querySelectorAll('text')].map(text => {
					const clips: SVGRectElement[] = [];
					for (let ancestor: Element | null = text; ancestor; ancestor = ancestor.parentElement) {
						const clip = ancestor.getAttribute('clip-path');
						if (!clip) continue;
						const rect = root.getElementById(clip.slice(5, -1))?.querySelector('rect');
						if (!rect) throw new Error(`Missing table clip rectangle for ${clip}.`);
						clips.push(rect);
					}
					const outer = clips.at(-1);
					return {
						source: text.textContent,
						clipCount: clips.length,
						outerClip: outer && [outer.x.baseVal.value, outer.y.baseVal.value, outer.width.baseVal.value, outer.height.baseVal.value]
					};
				});
				return { groups, images: root.querySelectorAll('image, foreignObject').length, pdf: Array.from(session.render_pdf(0, 'light')) as number[] };
			} finally { root.remove(); }
		} finally { session.free(); }
	}, [...note]);
	const runs = ['AV', 'To', 'last', 'To', 'A\u0301B', 'last'];
	expect(result.groups.map(group => group.source)).toEqual(runs);
	expect(result.groups.map(group => group.clipCount)).toEqual([1, 1, 1, 1, 2, 2]);
	for (const group of result.groups) expect(group.outerClip).toEqual([0, 0, 240, 600]);
	expect(result.images).toBe(0);
	expect(await pdfText(result.pdf)).toEqual(runs);
});

test('cell text stays selectable after a 100-unit translation', async ({ page, browserName }) => {
	test.skip(browserName !== 'chromium', 'Chromium preview and vector exports are the immediate target.');
	await page.route('https://rybbit.twango.dev/api/script.js', route => route.fulfill({ body: '' }));
	await page.goto('/');
	// Fractional glyph positions can lose precision when translated by 100 in f32.
	const notes = [0, 100].map(offset => [...cellNote(offset)]);
	const results = await page.evaluate(async notes => {
		const module = await import(`${location.origin}/wasm/sdocx_wasm.js`);
		await module.default();
		return notes.map(note => {
			const session = new module.DocumentSession(new Uint8Array(note));
			try {
				const svg = session.render_svg(0, 'light');
				const parsed = new DOMParser().parseFromString(svg, 'image/svg+xml');
				const groups = [...parsed.querySelectorAll('text')];
				return {
					source: groups.map(group => group.textContent).join(''),
					firstX: Number(groups[0]?.getAttribute('x') ?? NaN),
					images: parsed.querySelectorAll('image, foreignObject').length,
					pdf: Array.from(session.render_pdf(0, 'light')) as number[]
				};
			} finally { session.free(); }
		});
	}, notes);
	expect(results[1].firstX).toBeGreaterThan(results[0].firstX);
	for (const result of results) {
		expect(result.source).toBe('AVTo');
		expect(result.images).toBe(0);
		expect((await pdfText(result.pdf)).join('')).toBe('AVTo');
	}
});
