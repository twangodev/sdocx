import { PDFRawStream, decodePDFRawStream, type PDFDocument } from 'pdf-lib';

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
