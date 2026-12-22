import type { PreviewPage } from '$converter/view-model';
import type { PdfRenderTarget } from '$converter/protocol';

const PAN_STEP = 256;

function targetForPage(page: PreviewPage, element: HTMLElement, scroller: HTMLElement): PdfRenderTarget {
	if (!page.hasPdf) return page.width;
	const pixels = element.clientWidth * window.devicePixelRatio;
	const scale = Math.max(1, Math.ceil(pixels / page.width));
	if (pixels <= 2160 && pixels * page.height / page.width <= 3200) {
		return scale * page.width;
	}
	const view = scroller.getBoundingClientRect();
	const sheet = element.getBoundingClientRect();
	if (sheet.right <= view.left || sheet.left >= view.right || sheet.bottom <= view.top || sheet.top >= view.bottom) {
		return Math.min(page.width, 1080);
	}
	const pageWidth = Math.ceil(pixels);
	const pageHeight = Math.ceil(pageWidth * page.height / page.width);
	const start = (offset: number, ratio: number) => Math.max(0, Math.floor(offset * ratio / PAN_STEP) * PAN_STEP);
	const end = (offset: number, ratio: number, limit: number) => Math.min(limit, Math.ceil(offset * ratio / PAN_STEP) * PAN_STEP);
	const sx = pageWidth / sheet.width;
	const sy = pageHeight / sheet.height;
	return {
		pageWidth,
		edges: [
			start(view.left - sheet.left, sx), start(view.top - sheet.top, sy),
			end(view.right - sheet.left, sx, pageWidth), end(view.bottom - sheet.top, sy, pageHeight)
		]
	};
}

export function observePdfPages(
	scroller: HTMLElement,
	surface: HTMLElement,
	pages: readonly PreviewPage[],
	update: (targets: ReadonlyMap<number, PdfRenderTarget>) => void
) {
	const nearby = new Set<HTMLElement>();
	let timer: ReturnType<typeof setTimeout> | undefined;
	let disposed = false;

	function refresh() {
		const targets = new Map<number, PdfRenderTarget>();
		for (const element of nearby) {
			const index = Number(element.dataset.pdfPreview);
			targets.set(index, targetForPage(pages[index], element, scroller));
		}
		update(targets);
	}

	function scheduleRefresh() {
		if (disposed) return;
		clearTimeout(timer);
		timer = setTimeout(refresh, 120);
	}
	const resize = new ResizeObserver(scheduleRefresh);
	const visibility = new IntersectionObserver(entries => {
		if (disposed) return;
		for (const entry of entries) {
			const element = entry.target as HTMLElement;
			if (entry.isIntersecting) {
				nearby.add(element);
				resize.observe(element);
			} else {
				nearby.delete(element);
				resize.unobserve(element);
			}
		}
		refresh();
	}, { root: scroller, rootMargin: '320px 0px' });

	resize.observe(scroller);
	scroller.addEventListener('scroll', scheduleRefresh, { passive: true });
	for (const page of surface.querySelectorAll('[data-pdf-preview]')) visibility.observe(page);
	return () => {
		disposed = true;
		clearTimeout(timer);
		scroller.removeEventListener('scroll', scheduleRefresh);
		visibility.disconnect();
		resize.disconnect();
	};
}
