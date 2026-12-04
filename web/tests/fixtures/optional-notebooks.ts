import { resolve } from 'node:path';
import { test } from './browser';

export function corpusNotebook(filename: string): string {
	const directory = process.env.SDOCX_CORPUS_DIR;
	test.skip(!directory, 'Set SDOCX_CORPUS_DIR to run the external notebook checks.');
	return resolve(directory!, filename);
}

export function externalNotebook(variable: 'SDOCX_DEBUG_FIXTURE' | 'SDOCX_MARKER4_FIXTURE'): string {
	const filename = process.env[variable];
	test.skip(!filename, `Set ${variable} to run this notebook check.`);
	return resolve(filename!);
}
