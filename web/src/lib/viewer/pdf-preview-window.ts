import type { PreviewPage } from '$converter/view-model';

export function observePdfPages(
	scroller: HTMLElement,
	surface: HTMLElement,
	pages: readonly PreviewPage[],
	update: (widths: ReadonlyMap<number, number>) => void
) {
	const nearby = new Set<HTMLElement>();
	let timer: ReturnType<typeof setTimeout> | undefined;

	function refresh() {
		const widths = new Map<number, number>();
		for (const element of nearby) {
			const index = Number(element.dataset.pdfPreview);
			const page = pages[index];
			const pixels = element.clientWidth * window.devicePixelRatio;
			const scale = page.hasPdf ? Math.max(1, Math.ceil(pixels / page.width)) : 1;
			widths.set(index, Math.min(4096, scale * page.width));
		}
		if (widths.size) update(widths);
	}

	const resize = new ResizeObserver(() => {
		clearTimeout(timer);
		timer = setTimeout(refresh, 120);
	});
	const visibility = new IntersectionObserver(entries => {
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

	for (const page of surface.querySelectorAll('[data-pdf-preview]')) visibility.observe(page);
	return () => {
		clearTimeout(timer);
		visibility.disconnect();
		resize.disconnect();
	};
}
