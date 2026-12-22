import type { PdfRenderTarget, SvgRenderResult } from './protocol';

export function samePdfTarget(a?: PdfRenderTarget, b?: PdfRenderTarget): boolean {
	if (a === b) return true;
	if (typeof a !== 'object' || typeof b !== 'object') return false;
	if (a.pageWidth !== b.pageWidth || a.inverted !== b.inverted) return false;
	return a.edges === b.edges || Boolean(a.edges?.every((edge, index) => edge === b.edges?.[index]));
}

interface PreviewCallbacks {
	render(index: number, target: PdfRenderTarget): Promise<SvgRenderResult>;
	show(page: SvgRenderResult): void;
	release(index: number): void;
	fail(index: number, cause: unknown): void;
}

export class PdfPreviewQueue {
	private requested = new Map<number, PdfRenderTarget>();
	private displayed = new Map<number, PdfRenderTarget>();
	private busy = false;

	constructor(private readonly callbacks: PreviewCallbacks) {}

	async update(pages: ReadonlyMap<number, PdfRenderTarget>): Promise<void> {
		this.requested = new Map(pages);
		for (const index of this.displayed.keys()) {
			if (pages.has(index)) continue;
			this.callbacks.release(index);
			this.displayed.delete(index);
		}
		if (this.busy) return;
		this.busy = true;
		try {
			for (let next = this.nextPage(); next; next = this.nextPage()) {
				const [index, target] = next;
				try {
					const page = await this.callbacks.render(index, target);
					if (!samePdfTarget(this.requested.get(index), target)) continue;
					this.callbacks.show(page);
					this.displayed.set(index, target);
				} catch (cause) {
					if (!samePdfTarget(this.requested.get(index), target)) continue;
					this.requested.delete(index);
					this.callbacks.fail(index, cause);
				}
			}
		} finally {
			this.busy = false;
		}
	}

	private nextPage() {
		for (const [index, target] of this.requested) {
			if (!samePdfTarget(this.displayed.get(index), target)) return [index, target] as const;
		}
	}

	dispose(): void {
		this.requested.clear();
		this.displayed.clear();
	}
}
