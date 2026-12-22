import type { SvgRenderResult } from './protocol';

interface PreviewCallbacks {
	render(index: number, width: number): Promise<SvgRenderResult>;
	show(page: SvgRenderResult): void;
	release(index: number): void;
	fail(index: number, cause: unknown): void;
}

export class PdfPreviewQueue {
	private requested = new Map<number, number>();
	private displayed = new Map<number, number>();
	private busy = false;

	constructor(private readonly callbacks: PreviewCallbacks) {}

	async update(pages: ReadonlyMap<number, number>): Promise<void> {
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
				const [index, width] = next;
				try {
					const page = await this.callbacks.render(index, width);
					if (this.requested.get(index) !== width) continue;
					this.callbacks.show(page);
					this.displayed.set(index, width);
				} catch (cause) {
					if (this.requested.get(index) !== width) continue;
					this.requested.delete(index);
					this.callbacks.fail(index, cause);
				}
			}
		} finally {
			this.busy = false;
		}
	}

	private nextPage() {
		for (const [index, width] of this.requested) {
			if (this.displayed.get(index) !== width) return [index, width] as const;
		}
	}

	dispose(): void {
		this.requested.clear();
		this.displayed.clear();
	}
}
