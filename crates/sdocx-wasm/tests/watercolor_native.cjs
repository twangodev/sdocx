const fs = require('node:fs');
const path = require('node:path');
if (process.argv.length !== 4) throw new Error('Usage: node watercolor_native.cjs MODULE ARTIFACT_DIR');
const modulePath = path.resolve(process.argv[2]);
const sdk = require(modulePath);
const directory = path.resolve(process.argv[3]);
const profile = {WaterColorHostRtv1: {screen_width: 1920, screen_height: 1080}};
function compareRustCanvas(name, scale) {
  const width = 384 * scale;
  const height = 320 * scale;
  const source = JSON.parse(fs.readFileSync(path.join(directory, name + '.stroke.json')));
  const canvas = new sdk.InkRasterCanvas({width, height, pixels_per_unit: scale, origin: 'TopLeft'}, Buffer.alloc(width * height * 4, 255));
  canvas.paint(source, profile);
  const pixels = Buffer.from(canvas.pixels());
  if (!pixels.equals(fs.readFileSync(path.join(directory, name + '.rgba')))) throw new Error(name + ': Rust and WASM differ');
  const before = Buffer.from(canvas.pixels());
  let rejected = false;
  try { canvas.paint(source, {WaterColorHostRtv1: {screen_width: 0, screen_height: 1080}}); } catch { rejected = true; }
  if (!rejected || !before.equals(Buffer.from(canvas.pixels()))) throw new Error(name + ': rejected context changed pixels');
  const svg = canvas.render_svg();
  if (svg !== fs.readFileSync(path.join(directory, name + '.svg'), 'utf8')) throw new Error(name + ': SVG carrier differs from Rust');
  canvas.free();
}

for (const version of [1, 2]) {
  for (const scale of [1, 2]) {
    for (const argb of ['8044aaee', 'ff44aaee']) {
      compareRustCanvas(`v${version}_scale${scale}_${argb}`, scale);
    }
  }
}
console.log('WaterColor: Rust and WASM canvas comparisons passed');
