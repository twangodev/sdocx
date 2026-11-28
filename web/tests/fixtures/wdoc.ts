import { createHash } from 'node:crypto';

export const join = (...parts: Uint8Array[]) => Buffer.concat(parts);
export const zero = (length: number) => Buffer.alloc(length);
export const u16 = (value: number) => { const bytes = Buffer.alloc(2); bytes.writeUInt16LE(value); return bytes; };
export const u32 = (value: number) => { const bytes = Buffer.alloc(4); bytes.writeUInt32LE(value); return bytes; };
export const f32 = (value: number) => { const bytes = Buffer.alloc(4); bytes.writeFloatLE(value); return bytes; };
export const f64 = (value: number) => { const bytes = Buffer.alloc(8); bytes.writeDoubleLE(value); return bytes; };

export function frame(kind: number, fields: number, fixed = zero(0), flexible = zero(0), properties = kind === 0 ? 8 : 0) {
	const offset = 18 + fixed.length;
	return join(u32(offset + flexible.length), u16(kind), u32(offset), Buffer.from([2]), u16(properties), Buffer.from([4]), u32(fields), fixed, flexible);
}

export const lengthPrefixedUtf16 = (value: string) => join(u16(value.length), Buffer.from(value, 'utf16le'));

export function objectBase(id: string, bounds: readonly number[]) {
	const identity = Buffer.from(id);
	const fixed = join(u32(5500), u16(identity.length), identity, zero(8), ...bounds.map(f64), zero(5));
	return frame(0, 1, fixed, f32(0));
}

export function pageObject(kind: number, payload: Buffer) {
	return join(Buffer.from([kind]), u16(0), u32(payload.length + 32), payload, zero(32));
}

export function singleLayerPage(id: string, width: number, height: number, ...objects: Buffer[]) {
	const header = join(
		zero(8), Buffer.from([1, 0, 5]), zero(5), ...[0, width, height, 0, 0].map(u32),
		lengthPrefixedUtf16(id), zero(8), u32(5500), u32(4000)
	);
	header.writeUInt32LE(header.length, 0);
	header.writeUInt32LE(header.length, 4);
	const layer = join(
		u32(20), zero(4), Buffer.from([2, 2, 0, 3, 0, 0, 0]), zero(5),
		u32(objects.length), ...objects, zero(32)
	);
	return join(header, u16(1), u16(0), layer, zero(32), Buffer.from('Page for SAMSUNG S-Pen SDK'));
}

export function listNoteMetadata(
	id: string, width: number, height: number, pageWidth: number, pageHeight: number,
	title: Buffer, body: Buffer
) {
	const app = lengthPrefixedUtf16('Samsung Notes');
	const note = join(
		zero(4), Buffer.from([1, 0, 1, 0]), u32(5500), lengthPrefixedUtf16(id), u32(12), zero(16),
		...[width, height, 0, 0, 4000].map(u32), u32(title.length), title, u32(body.length), body,
		u32(pageWidth), u32(pageHeight)
	);
	note.writeUInt32LE(note.length, 0);
	const completeNote = join(note, app);
	const tag = join(
		u32(5500), lengthPrefixedUtf16(id), zero(8), u32(0), lengthPrefixedUtf16(''),
		u32(width), f32(height), app, u32(4), u32(4), lengthPrefixedUtf16(''), u32(4000),
		zero(8), u32(0), u16(0), Buffer.from('Document for S-Pen SDK')
	);
	return {
		'note.note': join(completeNote, createHash('sha256').update(completeNote).digest()),
		'end_tag.bin': join(u16(tag.length), tag)
	};
}
