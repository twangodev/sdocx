import { afterEach, expect, it, vi } from 'vitest';
import { createThumbnail } from './thumbnail';

afterEach(() => vi.unstubAllGlobals());

it('keeps the SVG URL until thumbnail encoding settles', async () => {
	const revoke = vi.fn();
	vi.stubGlobal('URL', { createObjectURL: () => 'blob:thumbnail', revokeObjectURL: revoke });
	vi.stubGlobal('Image', class {
		naturalWidth = 1024;
		naturalHeight = 256;
		onload?: () => void;
		set src(_url: string) { this.onload?.(); }
	});
	const drawImage = vi.fn();
	let finishEncoding!: BlobCallback;
	const canvas = {
		width: 0, height: 0,
		getContext: () => ({ drawImage }),
		toBlob: (callback: BlobCallback) => { finishEncoding = callback; }
	};
	vi.stubGlobal('document', { createElement: () => canvas });

	const thumbnail = createThumbnail('<svg/>');
	await vi.waitFor(() => expect(finishEncoding).toBeDefined());
	expect(drawImage).toHaveBeenCalledWith(expect.anything(), 0, 0, 384, 96);
	expect(revoke).not.toHaveBeenCalled();
	finishEncoding(null);
	await expect(thumbnail).rejects.toThrow('Unable to encode thumbnail.');
	expect(revoke).toHaveBeenCalledExactlyOnceWith('blob:thumbnail');
});
