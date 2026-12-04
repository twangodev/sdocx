// Run against a Node-target wasm-pack build: node pencil_translation.cjs /path/to/sdocx_wasm.js
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {createHash} = require('node:crypto');
const sdk = require(path.resolve(process.argv[2]));
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const size = 2;
const stroke = {
  bbox: {x_min: 0, y_min: 0, x_max: 0, y_max: 0},
  points: [[0, 0], [10, 0], [20, 0], [30, 10]].map(([x, y]) => ({x, y})),
  pressures: [0.5, 0.5, 0.5, 0.5], tilts: [0, 0, 0, 0],
  orientations: [0, 0, 0, 0], timestamps: [10, 20, 30, 40],
  pen_width: size, color: {r: 51, g: 102, b: 153},
  rendering: {
    metadata: null, pen_name: 'com.samsung.android.sdk.pen.pen.preload.Pencil2',
    advanced_settings: '14;', tool_type_raw: 2,
    style: {color_argb: 0x80336699, pen_size: size, size_level: 0, stroke_type_raw: 0, color_type_raw: 0, trailing_data: []},
    properties: {compressed: true, stylus_channels: true, replay_only: false, eraser: false,
      fixed_width: false, millisecond_timestamps: false, top_layer_pen: false, alpha_lock: false,
      binary_added: false, generated: false, fixed_opacity: false, rainbow_effect: false,
      straighten: false, reveal_mode: false}
  }
};
assert.throws(() => new sdk.InkRasterCanvas(
  {width: 0, height: 192, pixels_per_unit: 1, origin: 'TopLeft'}, new Uint8Array()));

for (const origin of ['TopLeft', 'BottomLeft']) {
  const context = {width: 2, height: 2, pixels_per_unit: 1, origin};
  const backdrop = new Uint8Array([
    1, 2, 3, 4, 10, 20, 30, 64,
    40, 50, 60, 128, 70, 80, 90, 255,
  ]);
  const expected = backdrop.slice();
  const canvas = new sdk.InkRasterCanvas(context, backdrop);
  try {
    assert.deepEqual(canvas.pixels(), expected, 'backdrop RGBA bytes and row order are preserved');
    backdrop.fill(0);
    assert.deepEqual(canvas.pixels(), expected, 'canvas owns its backdrop after construction');
  } finally { canvas.free(); }
  for (const length of [15, 17]) {
    assert.throws(() => new sdk.InkRasterCanvas(context, new Uint8Array(length)), /backdrop/i);
  }
}

for (const origin of ['TopLeft', 'BottomLeft']) {
  for (const inverse of ['One', 'Half']) {
    const context = {width: 192, height: 192, pixels_per_unit: 1, origin};
    const backdrop = new Uint8Array(192 * 192 * 4);
    const standard = new sdk.InkRasterCanvas(context, backdrop);
    const translated = new sdk.InkRasterCanvas(context, backdrop);
    try {
      standard.paint(stroke, {Pencil2V14: {inverse_scale: inverse}});
      const rejected = structuredClone(stroke);
      rejected.rendering.pen_name = 'com.samsung.android.sdk.pen.pen.preload.WaterColorBrush';
      const painted = standard.pixels();
      assert.throws(() => standard.paint(rejected, {Pencil2V14: {inverse_scale: inverse}}));
      assert.deepEqual(standard.pixels(), painted);
      translated.paint_pencil2_translated(stroke, inverse, 0, 0);
      assert.deepEqual(translated.pixels(), standard.pixels());
      const zero = new sdk.InkRasterCanvas(context, backdrop);
      try {
        zero.paint_pencil2_with_grain_offset(stroke, inverse, 0, 0, 0, 0);
        assert.deepEqual(zero.pixels(), translated.pixels());
      } finally { zero.free(); }
      const before = translated.pixels();
      for (const [scale, x, y] of [['Invalid', 0, 0], [inverse, NaN, 0], [inverse, 0, Infinity], [inverse, 16385, 0]]) {
        assert.throws(() => translated.paint_pencil2_translated(stroke, scale, x, y));
        assert.deepEqual(translated.pixels(), before);
      }
      for (const [scale, x, y, gx, gy] of [
        ['Invalid', 0, 0, 0, 0], [inverse, NaN, 0, 0, 0],
        [inverse, 0, Infinity, 0, 0], [inverse, 0, 0, NaN, 0],
        [inverse, 0, 0, 0, Infinity], [inverse, 0, 0, 16385, 0],
        [inverse, 0, 0, 0, -16385],
      ]) {
        assert.throws(() => translated.paint_pencil2_with_grain_offset(stroke, scale, x, y, gx, gy));
        assert.deepEqual(translated.pixels(), before);
      }
      const moved = new sdk.InkRasterCanvas(context, backdrop);
      try {
        moved.paint_pencil2_translated(stroke, inverse, 6, 0);
        assert.notDeepEqual(moved.pixels(), standard.pixels());
      } finally { moved.free(); }
      const raised = new sdk.InkRasterCanvas(context, backdrop);
      try {
        raised.paint_pencil2_translated(stroke, inverse, 0, 6);
        const meanRow = pixels => {
          let weighted = 0, alpha = 0;
          for (let i = 3; i < pixels.length; i += 4) {
            weighted += Math.floor((i - 3) / 4 / context.width) * pixels[i];
            alpha += pixels[i];
          }
          assert.ok(alpha > 0);
          return weighted / alpha;
        };
        assert.ok(meanRow(raised.pixels()) < meanRow(standard.pixels()));
      } finally { raised.free(); }
    } finally { standard.free(); translated.free(); }
  }
}

const limited = new sdk.InkRasterCanvas(
  {width: 192, height: 192, pixels_per_unit: 1, origin: 'TopLeft'},
  new Uint8Array(192 * 192 * 4),
);
try {
  let succeeded = 0;
  for (;;) {
    const before = limited.pixels();
    try {
      limited.paint_pencil2_translated(stroke, 'One', 16384, 0);
      succeeded++;
      assert.ok(succeeded <= 256, 'work limit was not enforced');
    } catch (error) {
      assert.match(String(error), /work limit/i);
      assert.deepEqual(limited.pixels(), before);
      assert.ok(succeeded > 0);
      break;
    }
  }
} finally { limited.free(); }

const budget = new sdk.InkRasterCanvas(
  {width: 1, height: 1, pixels_per_unit: 1, origin: 'BottomLeft'}, new Uint8Array(4));
try {
  assert.throws(() => budget.paint_pencil2_with_grain_offset(stroke, 'One', 0, 0, NaN, 0));
  const expensive = {...stroke, points: stroke.points.map((p, i) =>
    i === stroke.points.length - 1 ? {...p, x: 100000} : p)};
  assert.throws(() => budget.paint_pencil2_with_grain_offset(expensive, 'One', 0, 0, 6, 9), /work limit/i);
  for (let i = 0; i < 256; i++) budget.paint_pencil2_with_grain_offset(stroke, 'One', 0, 0, 6, 9);
  const before = budget.pixels();
  assert.throws(() => budget.paint_pencil2_with_grain_offset(stroke, 'One', 0, 0, 6, 9), /work limit/i);
  assert.deepEqual(budget.pixels(), before);
} finally { budget.free(); }

// These are captured host GL frames, including the uploaded prior pixels.
// The native matrix's Y translation is positive upward for both origins.
const ramp = {
  ...stroke,
  pressures: [0.25, 0.5, 0.75, 1], color: {r: 0, g: 0, b: 0},
  rendering: {...stroke.rendering, style: {...stroke.rendering.style, color_argb: 0xff000000}},
};
const prior = new Uint8Array(192 * 192 * 4);

// Synthetic Drawing handoff captured on native host Mesa, with explicit offset.
const drawingStroke = {
  ...stroke, points: [[0, 0], [10, 0], [20, 0], [30, 10]].map(([x, y]) => ({x, y})),
  pressures: [0.25, 0.5, 0.75, 1], tilts: [0.4, 0.4, 0.4, 0.4],
  orientations: [0, 0, 0, 0], timestamps: [10, 20, 30, 40], pen_width: 2,
  rendering: {...stroke.rendering, style: {...stroke.rendering.style, pen_size: 2}},
};
const nextF32After32 = 32 + 2 ** -18;
for (const [tx, ty, gx, gy, nativeHash] of [
  [6, 9, 6, 9, 'a0230ba18bf716851b4079facb415b265ade62b80ef28bbfcaa0b1853776672e'],
  [32, 32, nextF32After32, nextF32After32, '560df33dcb059602e47e6515841dd6d38a81705ac5634d4953f5776aa558620b'],
]) {
  const context = {width: 192, height: 192, pixels_per_unit: 1, origin: 'BottomLeft'};
  const canvas = new sdk.InkRasterCanvas(context, prior);
  const legacy = new sdk.InkRasterCanvas(context, prior);
  const zero = new sdk.InkRasterCanvas(context, prior);
  try {
    canvas.paint_pencil2_with_grain_offset(drawingStroke, 'One', tx, ty, gx, gy);
    assert.equal(sha256(canvas.pixels()), nativeHash);
    legacy.paint_pencil2_translated(drawingStroke, 'One', tx, ty);
    zero.paint_pencil2_with_grain_offset(drawingStroke, 'One', tx, ty, 0, 0);
    assert.deepEqual(zero.pixels(), legacy.pixels());
    assert.notDeepEqual(zero.pixels(), canvas.pixels());
    if (tx === 32) {
      const rounded = new sdk.InkRasterCanvas(context, prior);
      try {
        rounded.paint_pencil2_with_grain_offset(drawingStroke, 'One', tx, ty, 32, 32);
        assert.notDeepEqual(rounded.pixels(), canvas.pixels(), 'captured f32 ULP affects the frame');
      } finally { rounded.free(); }
    }
  } finally { canvas.free(); legacy.free(); zero.free(); }
}
for (let y = 0; y < 192; y++) for (let x = 0; x < 192; x++) {
  prior.set([(3*x+y)%256, (x+5*y)%256, (7*x+3*y)%256, 255], (y*192+x)*4);
}
for (const [name, origin, pixels_per_unit, dy, nativeHash] of [
  ['bottom1', 'BottomLeft', 1, 9, '7ed1a4a898ffab3840850ddde453a78dc1f9e98f7a6675443fc2dccaf6baa869'],
  ['bottom2', 'BottomLeft', 2, 9, 'f64a8ebbfc0c4bff30f40c2a6d6c105176be561f2e432bbd7bdd1a57d74f4317'],
  ['top2', 'TopLeft', 2, -7, 'd9839a28bf7e55d5df5c1da40a13a8a726e473bb46a7117c3efe2e46292d45f4'],
]) {
  const canvas = new sdk.InkRasterCanvas({width: 192, height: 192, pixels_per_unit, origin}, prior);
  try {
    canvas.paint_pencil2_translated(ramp, 'One', 6, dy);
    assert.equal(sha256(canvas.pixels()), nativeHash, name);
  } finally { canvas.free(); }
}

const overlap = new sdk.InkRasterCanvas({width: 192, height: 192, pixels_per_unit: 1, origin: 'BottomLeft'}, prior);
try {
  overlap.paint_pencil2_translated(ramp, 'One', 6, 9);
  const flat = {...ramp, pressures: [0.5, 0.5, 0.5, 0.5]};
  overlap.paint_pencil2_translated(flat, 'One', 9, 11);
  assert.equal(sha256(overlap.pixels()), '5d04837171a905778c2a084bd688105ed6fee47b3b088642d3e802c5e7e6e016', 'native overlapping frame');
} finally { overlap.free(); }

const colored = new sdk.InkRasterCanvas({width: 192, height: 192, pixels_per_unit: 1, origin: 'BottomLeft'}, prior);
try {
  const first = {...ramp, tilts: [0.4, 0.4, 0.4, 0.4], color: {r: 51, g: 102, b: 153},
    rendering: {...ramp.rendering, style: {...ramp.rendering.style, color_argb: 0x80336699}}};
  const second = {...ramp, pressures: [0.5, 0.5, 0.5, 0.5], tilts: [0.8, 0.8, 0.8, 0.8], color: {r: 221, g: 68, b: 17},
    rendering: {...ramp.rendering, style: {...ramp.rendering.style, color_argb: 0xffdd4411}}};
  colored.paint_pencil2_translated(first, 'One', 6, 9);
  colored.paint_pencil2_translated(second, 'One', 9, 11);
  assert.equal(sha256(colored.pixels()), '9701a2238a661925b3b46d62e6d36cc4dff2400b6388c11f521855cdde661347', 'conditional native colored overlap');
} finally { colored.free(); }

const translucentPrior = new Uint8Array(prior.length);
for (let i = 0; i < prior.length; i += 4) {
  translucentPrior.set([Math.floor(prior[i] / 2), Math.floor(prior[i + 1] / 2), Math.floor(prior[i + 2] / 2), 128], i);
}
const top2 = new sdk.InkRasterCanvas({width: 192, height: 192, pixels_per_unit: 2, origin: 'TopLeft'}, translucentPrior);
try {
  const first = {...ramp, tilts: [0.4, 0.4, 0.4, 0.4], color: {r: 51, g: 102, b: 153},
    rendering: {...ramp.rendering, style: {...ramp.rendering.style, color_argb: 0x80336699}}};
  const second = {...ramp, pressures: [0.5, 0.5, 0.5, 0.5], tilts: [0.8, 0.8, 0.8, 0.8], color: {r: 221, g: 68, b: 17},
    rendering: {...ramp.rendering, style: {...ramp.rendering.style, color_argb: 0xffdd4411}}};
  top2.paint_pencil2_translated(first, 'One', 6, -7);
  top2.paint_pencil2_translated(second, 'One', 9, -9);
  assert.equal(sha256(top2.pixels()), '27703590474923863ca71840923361136a95eb8694956e11f281afa60df6a640', 'native top2 translucent colored overlap');
} finally { top2.free(); }

const fountainFixture = path.join(__dirname, '../../sdocx/tests/fixtures/native/itest_pens/fountain-v14.sdocx');
const fountain = sdk.parse(fs.readFileSync(fountainFixture)).pages[0].objects[3].content.Stroke;

// Native 64×64 RGBA readbacks in the row order returned by canvas.pixels().
// Both paint a translucent blue stroke onto white. The viewports clip the left edge and a corner.
for (const [profile, origin, pixels_per_unit, source_origin, nativeHash] of [
  ['FountainPenV14Host', 'TopLeft', 1, [924, 1403], '82cc1ebf37374090cc508e01aeea47bb2e484203eead9a481f6e09b227639144'],
  ['FountainPenV14DirectHost', 'BottomLeft', 2, [924, 1440], '9ae7904d301bfbbefc9179ad217e00dcfd56498473e0077631b5defa1ae445ed'],
]) {
  const white = new Uint8Array(64 * 64 * 4).fill(255);
  const canvas = new sdk.InkRasterCanvas({width: 64, height: 64, pixels_per_unit, origin}, white);
  try {
    canvas.paint(fountain, {[profile]: {source_origin, paint_argb: 0x8044aaee}});
    const painted = canvas.pixels();
    assert.equal(sha256(painted), nativeHash, profile);
    assert.throws(() => canvas.paint(fountain, {[profile]: {source_origin: [-2147483648, 0], paint_argb: 0x8044aaee}}));
    assert.deepEqual(canvas.pixels(), painted);
    assert.match(canvas.render_svg(), /<svg/);
    assert.equal(Buffer.from(canvas.to_png()).subarray(1, 4).toString(), 'PNG');
    assert.equal(Buffer.from(canvas.render_pdf()).subarray(0, 4).toString(), '%PDF');
  } finally { canvas.free(); }
}
