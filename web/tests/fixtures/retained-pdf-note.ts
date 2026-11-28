import { zipSync } from 'fflate';
import { join, zero, u16, u32, f32, frame, objectBase, pageObject, singleLayerPage } from './wdoc';

export const retainedSource = '\u2066لا\u2069_123';

export function retainedPdfNote(styles: { bold?: boolean; italic?: boolean } = {}): Buffer {
	const label = Buffer.from(retainedSource, 'utf16le');
	const family = Buffer.from('DejaVu Sans', 'utf8');
	const fontName = join(zero(8), u16(family.length + 1), family, zero(1));
	const spans = [
		join(u16(20), ...[3, 0, retainedSource.length, 1].map(u32), f32(20)),
		join(u16(20), ...[1, 0, retainedSource.length, 1, 0xff000000].map(u32)),
		join(u16(16 + fontName.length), ...[4, 0, retainedSource.length, 1].map(u32), fontName)
	];
	for (const kind of [styles.bold ? 5 : undefined, styles.italic ? 6 : undefined]) {
		if (kind !== undefined) spans.push(join(u16(18), ...[kind, 0, retainedSource.length, 1].map(u32), u16(1)));
	}
	const common = join(u32(retainedSource.length), label, u32(spans.length), ...spans, u32(0), zero(16), zero(11));
	const base = objectBase('tx', [10, 20, 310, 220]);
	const payload = join(base, frame(6, 0), frame(7, 1, zero(0), join(u32(common.length), common)), frame(2, 0));
	return Buffer.from(zipSync({
		'text.page': singleLayerPage('text', 400, 400, pageObject(2, payload))
	}));
}
