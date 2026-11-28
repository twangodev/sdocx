import { zipSync } from 'fflate';
import { join, zero, u16, u32, f32, f64, frame, lengthPrefixedUtf16, listNoteMetadata, objectBase, pageObject, singleLayerPage } from './wdoc';

// Synthetic WDoc records following crates/sdocx/tests/{support,structural_strokes,
// structural_text_boxes}. No external corpus or parser mocks are required.
const defaultBounds = [10, 20, 210, 160];

function stroke(index: number, sampleIntervalMs?: number) {
	const points = index === 0 ? [10, 20, 100, 120, 200, 20] : [30, 40, 150, 80, 250, 40];
	const timestamps = [0, 1, 2].map(sample => u32(sample * (sampleIntervalMs ?? 10)));
	const channels = join(...points.map(f64), ...[0.5, 0.75, 0.5].map(f32), ...timestamps);
	return pageObject(1, join(objectBase('id', defaultBounds), frame(1, 2, join(u16(3), channels, Buffer.from([1, 0])), f32(4), sampleIntervalMs === undefined ? 0 : 1 << 5)));
}

function textBox(content: string) {
	const label = Buffer.from(content, 'utf16le');
	const common = join(u32(label.length / 2), label, zero(8), ...[2, 3, 4, 5].map(f32), zero(11));
	return join(objectBase('id', defaultBounds), frame(6, 0), frame(7, 1, zero(0), join(u32(common.length), common)));
}

function text(index: number) {
	return pageObject(2, join(textBox(`Page ${index + 1} · café Ω`), frame(2, 0)));
}

function unsupportedLine() {
	const bounds = defaultBounds.map(f64);
	const outline = frame(6, 0, join(u32(0), u32(4), u32(0), zero(1)));
	const fixed = join(Buffer.from([9, 0, 0]), ...bounds, ...bounds, ...bounds, zero(4));
	return pageObject(8, join(objectBase('geometry-line', defaultBounds), outline, frame(8, 0, fixed)));
}

function page(index: number, width: number, height: number, extra: Buffer[] = []) {
	return singleLayerPage(['one1', 'two2', 'zzz3'][index], width, height, stroke(index), text(index), ...extra);
}

export function geometryNote(): Buffer {
	return Buffer.from(zipSync({
		'one1.page': page(0, 400, 800),
		'two2.page': page(1, 800, 400, [unsupportedLine()])
	}));
}

export function shapeOutlineNote(): Buffer {
	const lines = Array.from({ length: 5 }, (_, index) => {
		const y = 100 + index * 100;
		const bounds = [50, y, 350, y];
		const paint = join(Buffer.from([1, 0, 0]), u32(0xff167bff), zero(12));
		const style = join(f32(3.5), Buffer.from([0, 7, 1, 2, index + 1, 0, index + 1, 2]));
		const outline = frame(6, 12, join(u32(0), u32(4), u32(0), zero(1)), join(u32(paint.length), paint, u32(style.length), style));
		const fixed = join(Buffer.from([0, 0, 0]), ...bounds.map(f64), ...bounds.map(f64), ...bounds.map(f64), zero(4));
		return pageObject(8, join(objectBase(`arrow-${index + 1}`, bounds), outline, frame(8, 0, fixed)));
	});
	return Buffer.from(zipSync({ 'one1.page': page(0, 400, 800, lines) }));
}

// Canonical ColorRecord and ordinary saved shape frames from structural_shapes.
// These records exercise the parser and worker rather than supplying rendered SVG.
function shapeColor(outline: boolean, kind: number, gradientType: number, stops: [number, number][], position: [number, number] = [0.5, 0.5], rotatable = false) {
	return join(Buffer.from(outline ? [1, Number(rotatable), kind] : [1, kind]), u32(0xffff00ff),
		Buffer.from([gradientType]), u16(0), ...position.map(f32), Buffer.from([stops.length]),
		...stops.map(([argb, position]) => join(u32(argb), f32(position))));
}

function gradientShape(uuid: string, bounds: number[], fill: Buffer, outline: Buffer, rotation = 0) {
	const sized = (bytes: Buffer) => join(u32(bytes.length), bytes);
	const style = join(f32(4), zero(8)); // simple solid outline, butt cap, miter join, no arrows
	const shapeBase = frame(6, 12, join(u32(0), u32(4), u32(0), zero(1)), join(sized(outline), sized(style)));
	const geometry = join(u32(4), ...bounds.map(f64), f32(rotation), zero(5), ...bounds.map(f64));
	return pageObject(7, join(objectBase(uuid, bounds), shapeBase, frame(7, 32, geometry, join(u32(fill.length), Buffer.from([1]), fill))));
}

export function shapeGradientNote(): Buffer {
	return Buffer.from(zipSync({ 'one1.page': page(0, 400, 800, [
		gradientShape('gradient-admitted', [10.25, 20.5, 310.25, 70.5],
			shapeColor(false, 1, 0, [[0x80ff0000, 0], [0xc00000ff, 1]]),
			shapeColor(true, 1, 1, [[0x4000ff00, 0], [0xffffff00, 1]], [0.25, 0.75], true), 37.25),
		gradientShape('gradient-rejected-fill', [30, 250, 230, 390],
			shapeColor(false, 1, 0, [[0xffff0000, 0.75], [0xff0000ff, 0.25]]),
			shapeColor(true, 0, 0, []))
	]) }));
}

export function pdfNote({ oversizedFirstPage = false, threePages = false }: {
	oversizedFirstPage?: boolean;
	threePages?: boolean;
} = {}): Buffer {
	return Buffer.from(zipSync({
		'one1.page': page(0, oversizedFirstPage ? 20000 : 400, 800),
		'two2.page': page(1, 800, 400),
		...(threePages ? { 'zzz3.page': page(2, 600, 600) } : {})
	}));
}

export function viewerNotebook() {
	const width = 1080;
	const pageHeight = 1527;
	const ids = ['first', 'second', 'third', 'fourth', 'fifth', 'compatibility'];
	const pages = Object.fromEntries(ids.map((id, index) => {
		const objects = index === ids.length - 1 ? [] : [stroke(index, 1000), stroke(index + 1, 1000), text(index)];
		return [`${id}.page`, singleLayerPage(id, width, pageHeight, ...objects)];
	}));
	const manifest = join(zero(32), u16(ids.length), ...ids.map(id => join(lengthPrefixedUtf16(id), zero(32))));
	const buffer = Buffer.from(zipSync({
		...listNoteMetadata('viewer', width, ids.length * pageHeight, width, pageHeight, textBox('Viewer controls'), textBox('')),
		'pageIdInfo.dat': manifest,
		...pages
	}));
	return { name: 'viewer-pages.sdocx', mimeType: 'application/zip', buffer };
}
