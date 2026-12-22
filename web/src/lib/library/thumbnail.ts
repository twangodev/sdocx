import { canvasToPng, loadImage, svgBlob } from '../svg-image';

export const THUMBNAIL_EDGE = 384;

export async function createThumbnail(svg: string): Promise<Blob> {
	const url = URL.createObjectURL(svgBlob(svg));
	try {
		const image = await loadImage(url, 'Unable to render thumbnail.');
		const scale = Math.min(1, THUMBNAIL_EDGE / Math.max(image.naturalWidth, image.naturalHeight));
		const canvas = document.createElement('canvas');
		canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
		canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
		const context = canvas.getContext('2d');
		if (!context) throw new Error('Thumbnail rendering is unavailable.');
		context.drawImage(image, 0, 0, canvas.width, canvas.height);
		return await canvasToPng(canvas, 'Unable to encode thumbnail.');
	} finally {
		URL.revokeObjectURL(url);
	}
}
