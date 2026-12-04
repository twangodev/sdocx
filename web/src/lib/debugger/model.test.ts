import { describe, it, expect } from 'vitest';
import { timeline, replayFrame, sampleAt, hexRows, type ReplayStroke } from './model';
function stroke(
	timestamps: number[],
	milliseconds = true,
	points = timestamps.length
): ReplayStroke {
	return {
		offset: 17,
		geometry: {
			width: 1,
			segment_widths: null,
			bounds: null,
			color: '#1a1a1a',
			opacity: 1,
			profile: null,
			support: 'approximate'
		},
		milliseconds,
		stroke: {
			points: Array.from({ length: points }, (_, i) => ({ x: i, y: i })),
			timestamps,
			pressures: [],
			tilts: [],
			orientations: [],
			pen_width: 2,
			color: null,
			bbox: { x_min: 0, y_min: 0, x_max: 10, y_max: 10 }
		}
	};
}
describe('stored stroke timeline', () => {
	it('uses relative times within each stroke and a synthetic gap between strokes', () => {
		const tracks = timeline([stroke([60, 70, 90]), stroke([0, 25])]);
		expect(tracks[0]).toMatchObject({
			start: 0,
			end: 30,
			times: [0, 10, 30],
			synthetic: false
		});
		expect(tracks[1]).toMatchObject({ start: 180, end: 205 });
	});
	it('retains equal timestamps and uses the last sample at that instant', () => {
		expect(sampleAt([0, 0, 12], 0)).toBe(1);
		expect(sampleAt([0, 0, 12], -1)).toBe(-1);
	});
	it('uses synthetic timing for unknown units, decreasing or incomplete channels', () => {
		for (const s of [
			stroke([0, 2], false),
			stroke([4, 2]),
			stroke([0], true, 2)
		])
			expect(timeline([s])[0]).toMatchObject({
				times: [0, 16],
				synthetic: true
			});
	});
	it('handles empty pages and zero/single point strokes', () => {
		expect(timeline([])).toEqual([]);
		expect(timeline([stroke([])])[0].end).toBe(0);
		expect(timeline([stroke([99])])[0].times).toEqual([0]);
		expect(sampleAt([], 10)).toBe(-1);
	});
	it('keeps the selected sample and the painted strokes in sync at timeline boundaries', () => {
		const tracks = timeline([stroke([60, 70, 90]), stroke([0, 25])]);
		for (const [position, completedTrackIndex, activeSampleIndex, selectedTrackIndex, selectedSampleIndex] of [
			[-1, -1, -1, -1, -1],
			[0, -1, 0, 0, 0],
			[10, -1, 1, 0, 1],
			[30, 0, -1, 0, 2],
			[179, 0, -1, 0, 2],
			[180, 0, 0, 1, 0],
			[205, 1, -1, 1, 1],
			[210, 1, -1, 1, 1]
		]) {
			expect(replayFrame(tracks, position)).toEqual({
				position, partial: position < 205,
				completedTrackIndex, activeSampleIndex, selectedTrackIndex, selectedSampleIndex
			});
		}
		expect(replayFrame([], 0)).toMatchObject({
			partial: false, completedTrackIndex: -1, activeSampleIndex: -1,
			selectedTrackIndex: -1, selectedSampleIndex: -1
		});
		expect(replayFrame(timeline([stroke([]), stroke([99])]), 0)).toMatchObject({
			partial: true, completedTrackIndex: 0, activeSampleIndex: -1,
			selectedTrackIndex: 0, selectedSampleIndex: -1
		});
		expect(replayFrame([tracks[0], { ...tracks[1], start: 30, end: 30, times: [0] }], 30)).toMatchObject({
			partial: false, completedTrackIndex: 1, activeSampleIndex: -1,
			selectedTrackIndex: 0, selectedSampleIndex: 2
		});
	});

	it('shows absolute hex offsets and printable ASCII without interpreting markup', () => {
		expect(hexRows([60, 65, 0, 255], 4096)).toContain('00001000  3c 41 00 ff');
		expect(hexRows([60, 65, 0, 255], 4096)).toContain('<A..');
	});
});
