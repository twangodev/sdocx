const fs = require('node:fs');
const path = require('node:path');
if (process.argv.length !== 4) throw new Error('Usage: node watercolor_native.cjs MODULE ARTIFACT_DIR');
const modulePath = path.resolve(process.argv[2]);
const sdk = require(modulePath);
const {createHash} = require('node:crypto');
const directory = path.resolve(process.argv[3]);
const profile = {WaterColorHostRtv1: {screen_width: 1920, screen_height: 1080}};
const nativeCases = [
  ['v1_scale1_8044aaee', 384, 320, 1, 'd5832083318c2c4f61a9b5aa04b2dd60a7c0b804e6cbbc9e764fd34cca44ba19'],
  ['v1_scale1_ff44aaee', 384, 320, 1, '52033a5f58026d8bd010cdf2b00c3e239a387a6c61b15978b11ac1f4d1dde1a0'],
  ['v1_scale2_8044aaee', 768, 640, 2, '0c2d64e82dbb5c887d82e0b80f2c54dd67d5574d9ed13bc38d83a14a8cf27163'],
  ['v1_scale2_ff44aaee', 768, 640, 2, 'c506a6dfa67750d69cfbde6c8ddfbc0ea5e3e52e0b93ad8533c378b0e8c6f627'],
  ['v2_scale1_8044aaee', 384, 320, 1, 'acfd2e31c8d771712241123af25b921bf70ce90955960c2afcfdec689149b7d2'],
  ['v2_scale1_ff44aaee', 384, 320, 1, '8cdcfd8cf991b3dc54b428e045641c02a4f27570e4f9507e32bc91620e83ce5c'],
  ['v2_scale2_8044aaee', 768, 640, 2, 'ac57ee5712e53bbf9ffd5c0b91e45ad61af9ac3f6aed52042e4bb18c0fe07718'],
  ['v2_scale2_ff44aaee', 768, 640, 2, 'ae7a824820e754e781d1cf1b96270b34267092b0297dc08a8b19a71af5221276'],
];
for (const [name, width, height, pixels_per_unit, nativeHash] of nativeCases) {
  const source = JSON.parse(fs.readFileSync(path.join(directory, name + '.stroke.json')));
  const canvas = new sdk.InkRasterCanvas({width, height, pixels_per_unit, origin: 'TopLeft'}, Buffer.alloc(width * height * 4, 255));
  canvas.paint(source, profile);
  const pixels = Buffer.from(canvas.pixels());
  if (createHash('sha256').update(pixels).digest('hex') !== nativeHash) throw new Error(name + ': native pixels differ');
  if (!pixels.equals(fs.readFileSync(path.join(directory, name + '.rgba')))) throw new Error(name + ': Rust and WASM differ');
  const before = Buffer.from(canvas.pixels());
  let rejected = false;
  try { canvas.paint(source, {WaterColorHostRtv1: {screen_width: 0, screen_height: 1080}}); } catch { rejected = true; }
  if (!rejected || !before.equals(Buffer.from(canvas.pixels()))) throw new Error(name + ': rejected context changed pixels');
  const svg = canvas.render_svg();
  if (svg !== fs.readFileSync(path.join(directory, name + '.svg'), 'utf8')) throw new Error(name + ': SVG carrier differs from Rust');
  canvas.free();
}
console.log(`WaterColor: ${nativeCases.length} native and Rust canvas cases passed`);
