import 'fake-indexeddb/auto';
import Dexie from 'dexie';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { LibraryCatalog } from './catalog';
import { LibraryService } from './service';
import type { AssetStore } from './asset-store';
import type { PreparedDocument } from './model';

class MemoryAssets implements AssetStore {
	files = new Map<string, File>();
	async read(name: string) {
		const file = this.files.get(name);
		if (!file) throw new Error('Missing asset');
		return file;
	}
	async write(name: string, blob: Blob) {
		this.files.set(name, new File([blob], name));
	}
	async remove(name: string) {
		this.files.delete(name);
	}
	async list() {
		return [...this.files.keys()];
	}
}

const catalogs: LibraryCatalog[] = [];
function setup() {
	const catalog = new LibraryCatalog(`test-${crypto.randomUUID()}`);
	catalogs.push(catalog);
	const assets = new MemoryAssets();
	const service = new LibraryService(catalog, assets, (action) => action());
	return { catalog, assets, service };
}
function note(contentHash = 'hash', filename = 'note.sdocx'): PreparedDocument {
	return {
		file: new File(['note'], filename),
		contentHash,
		title: 'Note',
		pageCount: 2,
		thumbnail: new Blob(['png'])
	};
}
afterEach(async () => {
	for (const catalog of catalogs.splice(0)) await catalog.delete();
});

describe('library persistence', () => {
	it('deduplicates content and adds existing notes to collections', async () => {
		const { service, catalog, assets } = setup();
		const first = await service.importDocument(note());
		const collection = await service.saveCollection('Course');
		const duplicate = await service.importDocument(note('hash', 'renamed.sdocx'), collection.id);
		expect(duplicate).toEqual({ document: first.document, duplicate: true });
		expect(await catalog.memberships.toArray()).toEqual([
			{ collectionId: collection.id, documentId: first.document.id }
		]);
		expect(assets.files.size).toBe(2);
		await service.importDocument(note('changed'));
		expect(await catalog.documents.count()).toBe(2);
	});

	it('preserves notes when deleting a collection and removes assets when deleting notes', async () => {
		const { service, catalog, assets } = setup();
		const collection = await service.saveCollection('Course');
		const { document } = await service.importDocument(note(), collection.id);
		await service.deleteCollection(collection.id);
		expect(await catalog.documents.count()).toBe(1);
		expect(await catalog.memberships.count()).toBe(0);
		expect((await service.openDocument(document.id)).name).toBe('note.sdocx');
		await service.deleteDocuments([document.id]);
		expect(await catalog.documents.count()).toBe(0);
		expect(assets.files.size).toBe(0);
	});

	it('does not publish an original whose write failed and recovers partial assets', async () => {
		const { service, catalog, assets } = setup();
		vi.spyOn(assets, 'write').mockImplementationOnce(async (name) => {
			assets.files.set(name, new File(['partial'], name));
			throw new DOMException('Storage full', 'QuotaExceededError');
		});
		await expect(service.importDocument(note())).rejects.toThrow('Storage full');
		expect(await catalog.documents.count()).toBe(0);
		await service.recover();
		expect(assets.files.size).toBe(0);
	});

	it('recovers writes abandoned before the catalog commit without removing saved files', async () => {
		const { service, assets } = setup();
		await service.importDocument(note());
		await assets.write('originals/abandoned.sdocx', new Blob(['partial']));
		await expect(service.importDocument(note('other'), 'missing-collection')).rejects.toThrow();
		await service.recover();
		expect(assets.files.size).toBe(2);
	});

	it('retains pending deletions until failed asset cleanup succeeds', async () => {
		const { service, catalog, assets } = setup();
		const { document } = await service.importDocument(note());
		vi.spyOn(assets, 'remove').mockRejectedValueOnce(new Error('Busy'));
		await expect(service.deleteDocuments([document.id])).rejects.toThrow('Busy');
		expect(await catalog.documents.count()).toBe(0);
		expect(await catalog.pendingDeletes.count()).toBe(2);
		await service.recover();
		expect(await catalog.pendingDeletes.count()).toBe(0);
		expect(assets.files.size).toBe(0);
	});

	it('keeps a valid original when thumbnail storage fails', async () => {
		const { service, assets } = setup();
		const write = assets.write.bind(assets);
		vi.spyOn(assets, 'write').mockImplementation(async (name, blob) => {
			if (name.startsWith('thumbnails/')) throw new Error('Storage full');
			await write(name, blob);
		});
		const { document } = await service.importDocument(note());
		expect(document.thumbnail).toBeNull();
		expect(assets.files.size).toBe(1);
	});
});

it('clears thumbnails without losing originals and safely regenerates after interrupted cleanup', async () => {
	const { service, catalog, assets } = setup();
	const { document } = await service.importDocument(note());
	vi.spyOn(assets, 'remove').mockRejectedValueOnce(new Error('Busy'));
	const list = vi.spyOn(assets, 'list');
	await expect(service.clearThumbnails()).rejects.toThrow('Busy');
	expect(list).toHaveBeenCalledExactlyOnceWith('thumbnails');
	expect((await catalog.documents.get(document.id))?.thumbnail).toBeNull();
	await service.cacheThumbnail(document.id, new Blob(['rebuilt']));
	await service.recover();
	expect(assets.files.size).toBe(2);
	expect((await catalog.documents.get(document.id))?.thumbnail).not.toBeNull();
	expect((await service.openDocument(document.id)).name).toBe('note.sdocx');
});

it('deletes the entire library including orphan assets and memberships', async () => {
	const { service, catalog, assets } = setup();
	const collection = await service.saveCollection('Course');
	await service.importDocument(note(), collection.id);
	await assets.write('originals/abandoned.sdocx', new Blob(['partial']));
	await service.clearLibrary();
	expect(await catalog.snapshot()).toEqual({ documents: [], collections: [], memberships: [] });
	expect(assets.files.size).toBe(0);
});


it('rolls back the deletion queue and the catalog together before touching assets', async () => {
	const { service, catalog, assets } = setup();
	const collection = await service.saveCollection('Course');
	await service.importDocument(note(), collection.id);
	const before = await catalog.snapshot();
	const remove = vi.spyOn(assets, 'remove');
	vi.spyOn(catalog.memberships, 'clear').mockRejectedValueOnce(new Error('Catalog unavailable'));

	await expect(service.clearLibrary()).rejects.toThrow('Catalog unavailable');
	expect(await catalog.snapshot()).toEqual(before);
	expect(await catalog.pendingDeletes.count()).toBe(0);
	expect(remove).not.toHaveBeenCalled();

	await service.clearLibrary();
	expect(await catalog.snapshot()).toEqual({ documents: [], collections: [], memberships: [] });
	expect(assets.files.size).toBe(0);
});

it('retries an already removed file when IndexedDB failed to acknowledge the deletion', async () => {
	const { service, catalog, assets } = setup();
	const { document } = await service.importDocument(note());
	vi.spyOn(catalog.pendingDeletes, 'delete').mockRejectedValueOnce(new Error('Could not acknowledge'));

	await expect(service.deleteDocuments([document.id])).rejects.toThrow('Could not acknowledge');
	expect(await catalog.documents.count()).toBe(0);
	expect(assets.files.has(document.original)).toBe(false);
	expect(await catalog.pendingDeletes.get(document.original)).toEqual({ name: document.original });

	await service.recover();
	expect(await catalog.pendingDeletes.count()).toBe(0);
	expect(assets.files.size).toBe(0);
});

it('skips the document scan when recovery finds no stored files', async () => {
	const { service, catalog } = setup();
	const documents = vi.spyOn(catalog.documents, 'toArray');
	await service.recover();
	expect(documents).not.toHaveBeenCalled();
});

it('invalidates old theme-dependent thumbnails while preserving notes and collections', async () => {
	const name = `theme-upgrade-${crypto.randomUUID()}`;
	const old = new Dexie(name);
	old.version(1).stores({
		documents: '&id, &contentHash, importedAt', collections: '&id',
		memberships: '[collectionId+documentId], collectionId, documentId', pendingDeletes: '&name'
	});
	const document = {
		id: 'note', contentHash: 'hash', filename: 'note.sdocx', title: 'Note', size: 4,
		pageCount: 1, importedAt: 1, favorite: true, original: 'originals/note.sdocx',
		thumbnail: 'thumbnails/note.png'
	};
	await old.table('documents').put(document);
	await old.table('collections').put({ id: 'course', name: 'Course' });
	await old.table('memberships').put({ collectionId: 'course', documentId: 'note' });
	old.close();
	const catalog = new LibraryCatalog(name);
	catalogs.push(catalog);
	const assets = new MemoryAssets();
	await assets.write(document.original, new Blob(['note']));
	await assets.write(document.thumbnail, new Blob(['old thumbnail']));
	const service = new LibraryService(catalog, assets, (action) => action());
	await catalog.open();
	await service.recover();
	expect(await catalog.documents.get('note')).toEqual({ ...document, thumbnail: null });
	expect(await catalog.collections.count()).toBe(1);
	expect(await catalog.memberships.count()).toBe(1);
	expect([...assets.files.keys()]).toEqual([document.original]);
	await service.cacheThumbnail('note', new Blob(['auto thumbnail']));
	expect((await catalog.documents.get('note'))?.thumbnail).toBe(document.thumbnail);
});
