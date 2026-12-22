import { afterEach, expect, it, vi } from 'vitest';
import { observePdfPages } from './pdf-preview-window';

afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
});

it('reports an empty window when the final sheet leaves and resumes on reentry', () => {
	vi.useFakeTimers();
	vi.stubGlobal('window', { devicePixelRatio: 2 });
	let resize!: () => void;
	let intersect!: (entries: Partial<IntersectionObserverEntry>[]) => void;
	vi.stubGlobal('ResizeObserver', class {
		constructor(callback: typeof resize) { resize = callback; }
		observe = vi.fn();
		unobserve = vi.fn();
		disconnect = vi.fn();
	});
	vi.stubGlobal('IntersectionObserver', class {
		constructor(callback: typeof intersect) { intersect = callback; }
		observe = vi.fn();
		disconnect = vi.fn();
	});
	const page = { dataset: { pdfPreview: '0' }, clientWidth: 800 } as unknown as HTMLElement;
	const surface = { querySelectorAll: () => [page] } as unknown as HTMLElement;
	const update = vi.fn();
	const stop = observePdfPages(new EventTarget() as HTMLElement, surface, [
		{ hasPdf: true, width: 1080, height: 1397 }
	], update);
	intersect([{ target: page, isIntersecting: true }]);
	expect(update).toHaveBeenLastCalledWith(new Map([[0, 2160]]));
	intersect([{ target: page, isIntersecting: false }]);
	expect(update).toHaveBeenLastCalledWith(new Map());
	intersect([{ target: page, isIntersecting: true }]);
	expect(update).toHaveBeenLastCalledWith(new Map([[0, 2160]]));

	resize();
	stop();
	intersect([{ target: page, isIntersecting: false }]);
	resize();
	vi.runAllTimers();
	expect(update).toHaveBeenCalledTimes(3);
});
