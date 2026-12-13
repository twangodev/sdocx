import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { unzipSync } from 'fflate';
import { test } from './browser';

export function corpusNotebooks() {
	const directory = process.env.SDOCX_CORPUS_DIR;
	if (!directory) return [];

	const files = readdirSync(directory, { withFileTypes: true })
		.filter(entry => entry.isFile())
		.map(entry => entry.name);
	const notes = files.filter(name => /\.sdocx$/i.test(name)).sort();
	if (!notes.length) throw new Error(`No .sdocx files in ${directory}`);

	return notes.map(name => {
		const pdf = name.replace(/\.sdocx$/i, '.pdf');
		if (!files.includes(pdf)) throw new Error(`Missing reference PDF for ${name} in ${directory}`);
		return { name, path: resolve(directory, name), reference: resolve(directory, pdf) };
	});
}

export function dottedCalibrationNotebook() {
	test.skip(!process.env.SDOCX_CORPUS_DIR, 'Set SDOCX_CORPUS_DIR to run the calibration check.');
	// The expected coordinates and stroke samples belong to this saved Samsung page.
	const page = 'a2ab6718-b54d-11f1-8a68-83a46e5f73c2.page';
	for (const note of corpusNotebooks()) {
		const entries = unzipSync(readFileSync(note.path), { filter: entry => entry.name === page });
		if (page in entries) return note.path;
	}
	throw new Error(`Missing dotted calibration page ${page} in SDOCX_CORPUS_DIR`);
}

export function externalNotebook(variable: 'SDOCX_DEBUG_FIXTURE' | 'SDOCX_MARKER4_FIXTURE'): string {
	const filename = process.env[variable];
	test.skip(!filename, `Set ${variable} to run this notebook check.`);
	return resolve(filename!);
}
