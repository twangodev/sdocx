export function svgBlob(svg: string): Blob {
	return new Blob([svg], { type: 'image/svg+xml' });
}

export function loadImage(url: string, failureMessage: string): Promise<HTMLImageElement> {
	const image = new Image();
	return new Promise((resolve, reject) => {
		image.onload = () => resolve(image);
		image.onerror = () => reject(new Error(failureMessage));
		image.src = url;
	});
}

export function canvasToPng(canvas: HTMLCanvasElement, failureMessage: string): Promise<Blob> {
	return new Promise((resolve, reject) => {
		canvas.toBlob(
			(blob) => (blob ? resolve(blob) : reject(new Error(failureMessage))),
			'image/png'
		);
	});
}
