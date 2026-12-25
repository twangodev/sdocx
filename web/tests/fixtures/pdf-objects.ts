import { PDFArray, PDFName, PDFNumber, PDFRawStream, decodePDFRawStream, type PDFDocument } from 'pdf-lib';
import { expect } from './browser';

function imageSize(image: PDFRawStream) {
	return {
		width: image.dict.lookup(PDFName.of('Width'), PDFNumber).asNumber(),
		height: image.dict.lookup(PDFName.of('Height'), PDFNumber).asNumber()
	};
}

export function pdfImageLayers(pdf: PDFDocument) {
	const images = pdf.context.enumerateIndirectObjects().flatMap(([, image]) => {
		if (!(image instanceof PDFRawStream) || image.dict.get(PDFName.of('Subtype')) !== PDFName.of('Image')) return [];
		const mask = pdf.context.lookup(image.dict.get(PDFName.of('SMask')));
		if (mask && !(mask instanceof PDFRawStream)) throw new Error('Expected an image soft mask');
		return [{ image, mask }];
	});
	const masks = new Set(images.map(({ mask }) => mask));
	return images
		.filter(({ image }) => !masks.has(image))
		.map(({ image, mask }) => {
			const size = imageSize(image);
			if (mask) expect(imageSize(mask)).toEqual(size);
			return { ...size, mask };
		})
		.sort((a, b) => a.width - b.width || a.height - b.height);
}

function maskAlpha(mask: PDFRawStream) {
	const { width, height } = imageSize(mask);
	expect(mask.dict.lookup(PDFName.of('ColorSpace'), PDFName)).toBe(PDFName.of('DeviceGray'));
	expect(mask.dict.lookup(PDFName.of('BitsPerComponent'), PDFNumber).asNumber()).toBe(8);
	const decode = mask.dict.lookupMaybe(PDFName.of('Decode'), PDFArray);
	if (decode) expect(decode.asArray().map(String)).toEqual(['0', '1']);
	const alpha = decodePDFRawStream(mask).decode();
	expect(alpha).toHaveLength(width * height);
	return alpha;
}

export function expectPdfImageLayers(pdf: PDFDocument, reference: ReturnType<typeof pdfImageLayers>) {
	const layers = pdfImageLayers(pdf);
	expect(layers).toHaveLength(reference.length);
	for (const [index, expected] of reference.entries()) {
		const { mask, ...size } = layers[index];
		const label = `Layer ${index + 1} (${size.width} × ${size.height})`;
		expect(size).toEqual({ width: expected.width, height: expected.height });
		expect(Boolean(mask), `${label} soft mask`).toBe(Boolean(expected.mask));
		if (!mask || !expected.mask) continue;
		const actualAlpha = maskAlpha(mask);
		const referenceAlpha = maskAlpha(expected.mask);
		let maxError = 0;
		for (let i = 0; i < actualAlpha.length; i++) {
			maxError = Math.max(maxError, Math.abs(actualAlpha[i] - referenceAlpha[i]));
		}
		expect(maxError, `${label} peak alpha difference`).toBeLessThanOrEqual(2);
	}
}

export function pdfObjectText(pdf: PDFDocument) {
	const objects = pdf.context.enumerateIndirectObjects().map(([, value]) => value);
	return {
		dictionaries: () => objects
			.map(value => value instanceof PDFRawStream ? value.dict.toString() : value.toString())
			.join('\n'),
		decodedStreams: () => objects
			.filter((value): value is PDFRawStream => value instanceof PDFRawStream)
			.map(stream => Buffer.from(decodePDFRawStream(stream).decode()).toString('latin1'))
			.join('\n')
	};
}
