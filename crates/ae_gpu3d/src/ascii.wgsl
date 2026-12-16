// The ASCII pass: one invocation per grid cell turns a block of G-buffer
// pixels into a glyph with colors. A line-by-line port of ae_raster::ascii
// (the CPU reference); keep the two in step.
//
// G-buffer: color = rgb + view depth in alpha (0 = nothing drawn),
//           normal = xyz + material style id.

struct Params {
    view: vec4<i32>,      // x, y (screen origin), w, h (cells)
    sub: vec4<u32>,       // sx, sy, mode, flags
    f0: vec4<f32>,        // exposure, gamma, edge_threshold, edge_fill
    f1: vec4<f32>,        // min_coverage, dot_threshold, shape_contrast, pixel_aspect
    mono: vec4<f32>,      // mono color 0..255, w = shade factor
    edge: vec4<f32>,      // edge color 0..255, w = 1 if set
    counts: vec4<u32>,    // ramp length, raster w, raster h, glyph count
    edge_glyphs: vec4<u32>,
    glow: vec4<f32>,      // threshold, strength, background, on
    glow_k: vec4<u32>,    // half-width x, half-width y (weights: x first, then y)
    offs: vec4<u32>,      // tables: glow weights, glyphs; scratch: glow a, glow b
    stab: vec4<f32>,      // stability: margin, release, on (memory valid); w = shoulder
    look: vec4<f32>,      // scatter (ramp levels), saturation, shade, separation (m)
    look2: vec4<f32>,     // x = outline brightness, y = scratch offset of the cells' nearest depths,
                          // z = characters' paleness, w = their least brightness
    meter1: vec4<f32>,      // automatic exposure: on, key, least, most
    meter2: vec4<f32>,     // x = how far to ease toward the metered exposure this frame (1 = at once)
};

// flags
const DITHER: u32 = 1u;
const COLOR_SHIFT: u32 = 1u;   // 2 bits: 0 full, 1 mono, 2 gray
const BG_SHIFT: u32 = 3u;      // 2 bits: 0 keep, 1 solid, 2 shade

// modes
const RAMP: u32 = 0u;
const EDGES: u32 = 1u;
const HALF: u32 = 2u;
const QUAD: u32 = 3u;
const BRAILLE: u32 = 4u;
const SHAPES: u32 = 5u;

struct CellOut {
    glyph: u32,
    fg: u32,
    bg: u32,
    flags: u32,   // bit 0: write this cell
    tint: u32,    // glow background tint (added to the cell's bg)
    // Stability memory, kept in this buffer from frame to frame:
    hold: u32,    // the choice made (kind << 24 | value, 0 = none)
    inv: f32,     // the cell's mean inverse depth
};

// Kinds of choice a cell remembers (same as the CPU).
const HOLD_RAMP: u32 = 1u;
const HOLD_EDGE: u32 = 2u;
const HOLD_QUAD: u32 = 3u;
const HOLD_BRAILLE: u32 = 4u;
const HOLD_SHAPE: u32 = 5u;
const NONE: u32 = 0xFFFFFFFFu;

fn hold(kind: u32, value: u32) -> u32 { return (kind << 24u) | (value & 0xFFFFFFu); }

// Last frame's value if it was a choice of this kind, else NONE.
fn held(prev: u32, kind: u32) -> u32 {
    if (prev != 0u && (prev >> 24u) == kind) { return prev & 0xFFFFFFu; }
    return NONE;
}

fn margin() -> f32 { return p.stab.x; }

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var color_tex: texture_2d<f32>;
@group(0) @binding(2) var normal_tex: texture_2d<f32>;
// Few storage buffers (downlevel GPUs allow 4 per stage), so tables share one:
//   tables:  ramp chars (as bits) | glow weights at offs.x | glyphs at offs.y
//            (glyphs: sx, sy, max mean, 0, then per glyph: char bits, mean, sx*sy coverage)
//   scratch: per-pixel edge data (strength, tensor xx, yy, xy) at 0
//            | glow a at offs.z | glow b at offs.w (per cell; the final glow ends in b)
@group(0) @binding(3) var<storage, read> tables: array<f32>;
@group(0) @binding(4) var<storage, read_write> cells: array<CellOut>;
@group(0) @binding(5) var<storage, read_write> scratch: array<vec4<f32>>;
// The automatic exposure, kept from frame to frame: x = exposure, y = 1
// once metered.
@group(0) @binding(6) var<storage, read_write> meter: array<vec4<f32>>;

// The exposure: the style's, times the metered one when automatic.
fn expo() -> f32 {
    if (p.meter1.x > 0.5 && meter[0].y > 0.5) { return p.f0.x * meter[0].x; }
    return p.f0.x;
}

fn ramp_char(i: u32) -> u32 { return bitcast<u32>(tables[i]); }
fn glow_w(i: i32) -> f32 { return tables[p.offs.x + u32(i)]; }
fn glyph_data(i: u32) -> f32 { return tables[p.offs.y + i]; }

fn cell_glow(cx: u32, cy: u32) -> vec3<f32> {
    if (p.glow.w < 0.5) { return vec3<f32>(0.0); }
    return scratch[p.offs.w + cy * u32(p.view.z) + cx].xyz;
}

const LUM: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);
const QUADRANTS: array<u32, 16> = array<u32, 16>(
    0x20u, 0x2598u, 0x259Du, 0x2580u, 0x2596u, 0x258Cu, 0x259Eu, 0x259Bu,
    0x2597u, 0x259Au, 0x2590u, 0x259Cu, 0x2584u, 0x2599u, 0x259Fu, 0x2588u);
const BAYER: array<f32, 16> = array<f32, 16>(
    0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);

fn rnd(x: f32) -> f32 {
    // Rust's round(): half away from zero (WGSL round() is half-to-even).
    return sign(x) * floor(abs(x) + 0.5);
}

fn color_style() -> u32 { return (p.sub.w >> COLOR_SHIFT) & 3u; }
fn bg_kind() -> u32 { return (p.sub.w >> BG_SHIFT) & 3u; }

fn bayer(x: i32, y: i32) -> f32 {
    let xi = u32(((x % 4) + 4) % 4);
    let yi = u32(((y % 4) + 4) % 4);
    return BAYER[yi * 4u + xi] / 16.0 + 1.0 / 32.0;
}

fn pack(c: vec3<f32>, a: u32) -> u32 {
    // c already in 0..255 (integers)
    return u32(c.x) | (u32(c.y) << 8u) | (u32(c.z) << 16u) | (a << 24u);
}

fn to255(c: vec3<f32>) -> vec3<f32> {
    return floor(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0 + 0.5);
}

fn scale255(c: vec3<f32>, k: f32) -> vec3<f32> {
    return clamp(floor(c * k + 0.5), vec3<f32>(0.0), vec3<f32>(255.0));
}

// A fixed random value in 0..1 per screen cell (ae_raster::ascii::cell_hash).
fn cell_hash(x: i32, y: i32) -> f32 {
    var h = (bitcast<u32>(x) * 73856093u) ^ (bitcast<u32>(y) * 19349663u);
    h = h ^ (h >> 16u);
    h = h * 0x7feb352du;
    h = h ^ (h >> 15u);
    h = h * 0x846ca68bu;
    h = h ^ (h >> 16u);
    return f32(h >> 8u) / 16777216.0;
}

// This cell shows a character (`Material::figure`): pale letters, a least
// brightness, a dark ring around it.
var<private> figure: bool = false;
const FIGURE_TOP: f32 = 0.6;

fn tone(c: vec3<f32>) -> f32 {
    var l = dot(c, LUM) * expo();
    let s = p.stab.w;
    if (s > 1e-4) { l = (1.0 - exp(-s * max(l, 0.0))) / min(s, 1.0); }
    l = pow(clamp(l, 0.0, 1.0), max(p.f0.y, 0.01));
    // A character: from its least brightness up to FIGURE_TOP (sparser
    // letters than walls in the same light: dark shows between them).
    if (figure) { l = p.look2.w + l * (FIGURE_TOP - p.look2.w); }
    return l;
}

fn glyph_fg(c: vec3<f32>, l: f32) -> u32 {
    let k = 0.45 + 0.55 * sqrt(l);
    let cs = color_style();
    if (cs == 0u) {
        // (Saturation above 1 pushes a channel past 0: clamped.)
        let c = max(mix(vec3<f32>(dot(c, LUM)), c, p.look.y), vec3<f32>(0.0));
        let m = max(c.x, max(c.y, c.z));
        var even = vec3<f32>(k * 0.5);
        if (m > 1e-6) { even = c / m * k; }
        // As lit: exposure and gamma on the color itself.
        let lit = pow(clamp(c * expo(), vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(max(p.f0.y, 0.01)));
        var fg = mix(even, lit, p.look.z);
        if (figure) {
            // Pale: a cool near-white at the cell's brightness, the
            // character's own color a tint (its light and shade stay).
            // (Its dark features stay dark: the paleness follows the cell's
            // brightness within the character's band, so eyes and brows
            // keep a darker color than the skin around them.)
            let band = clamp((l - p.look2.w) / max(FIGURE_TOP - p.look2.w, 1e-3), 0.0, 1.0);
            let pale = vec3<f32>(0.9, 0.93, 1.0) * (0.25 + 0.75 * band);
            fg = mix(fg, max(pale, fg * 0.8), p.look2.z);
        }
        return pack(to255(fg), 255u);
    } else if (cs == 1u) {
        return pack(scale255(p.mono.xyz, k), 255u);
    }
    return pack(to255(vec3<f32>(k)), 255u);
}

fn block255(c: vec3<f32>) -> vec3<f32> {
    let cs = color_style();
    if (cs == 0u) {
        let e = clamp(c * expo(), vec3<f32>(0.0), vec3<f32>(1.0));
        return to255(pow(e, vec3<f32>(max(p.f0.y, 0.01))));
    } else if (cs == 1u) {
        return scale255(p.mono.xyz, tone(c));
    }
    return to255(vec3<f32>(tone(c)));
}

fn block_color(c: vec3<f32>) -> u32 {
    return pack(block255(c), 255u);
}

fn cell_bg(c: vec3<f32>) -> u32 {
    if (bg_kind() == 2u) {
        return pack(scale255(block255(c), p.mono.w), 255u);
    }
    return 0u; // transparent
}

struct Acc {
    covered: u32,
    total: u32,
    color: vec3<f32>,
};

fn coverage(a: Acc) -> f32 {
    if (a.total == 0u) { return 0.0; }
    return f32(a.covered) / f32(a.total);
}

fn mean(a: Acc) -> vec3<f32> {
    if (a.covered == 0u) { return vec3<f32>(0.0); }
    return a.color / f32(a.covered);
}

// Separation: pixels deeper than this (view depth) count as empty in the
// cell being converted.
var<private> near_cut: f32 = 3.4e38;
// Brightness of this cell's content (`Style::outline` in outline cells).
var<private> dim: f32 = 1.0;

// Occluder depths past this are ASCII art (see `fs_occluder`).
const ART_OCCLUDER: f32 = 1e8;

// The nearest view depth in cell (cx, cy) (3.4e38: nothing there), the
// style id of the surface there (1: a character), and `cell_inv_depth`
// (one read of the cell for both).
fn cell_min_depth(cx: u32, cy: u32) -> vec3<f32> {
    var m = 3.4e38;
    var at = vec2<i32>(-1, -1);
    var inv = 0.0;
    var n = 0u;
    for (var y = cy * p.sub.y; y < (cy + 1u) * p.sub.y; y = y + 1u) {
        for (var x = cx * p.sub.x; x < (cx + 1u) * p.sub.x; x = x + 1u) {
            let a = texel(x, y).a;
            if (a > 0.0) {
                inv = inv + 1.0 / max(a, 1e-6);
                n = n + 1u;
            }
            // Negative: an occluder (drawn behind the cells), counted here,
            // unless it is ASCII art (it hides only where it is drawn: the
            // cell keeps what shows through its gaps, and no outline).
            if (a < -ART_OCCLUDER) { continue; }
            let d = abs(a);
            if (d > 0.0 && d < m) {
                m = d;
                at = vec2<i32>(i32(x), i32(y));
            }
        }
    }
    var id = 0.0;
    if (at.x >= 0) { id = textureLoad(normal_tex, at, 0).w; }
    if (n > 0u) { inv = inv / f32(n); }
    return vec3<f32>(m, id, inv);
}

// Cell (cx, cy)'s nearest depth, from the `cell_depth_main` pass.
fn near_depth(cx: u32, cy: u32) -> f32 {
    return scratch[u32(p.look2.y) + cy * u32(p.view.z) + cx].x;
}

// Whether a character is the nearest thing in cell (cx, cy).
fn near_figure(cx: u32, cy: u32) -> bool {
    return scratch[u32(p.look2.y) + cy * u32(p.view.z) + cx].y > 0.5;
}

// Pass (separation on): each cell's nearest depth and what is there, once,
// for itself and its neighbours' outline test.
@compute @workgroup_size(8, 8)
fn cell_depth_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let cols = u32(p.view.z);
    if (id.x >= cols || id.y >= u32(p.view.w)) { return; }
    let d = cell_min_depth(id.x, id.y);
    scratch[u32(p.look2.y) + id.y * cols + id.x] = vec4<f32>(d, 0.0);
}

fn texel(x: u32, y: u32) -> vec4<f32> {
    return textureLoad(color_tex, vec2<i32>(i32(x), i32(y)), 0);
}

fn span(n: u32, s: u32, k: u32) -> vec2<u32> {
    let a = k * s / n;
    let b = min(max((k + 1u) * s / n, a + 1u), s);
    return vec2<u32>(min(a, s - 1u), b);
}

fn part(cx: u32, cy: u32, nx: u32, ny: u32, i: u32, j: u32) -> Acc {
    let sx = p.sub.x;
    let sy = p.sub.y;
    let xs = span(nx, sx, i);
    let ys = span(ny, sy, j);
    var a: Acc;
    a.covered = 0u;
    a.total = 0u;
    a.color = vec3<f32>(0.0);
    let g = cell_glow(cx, cy);
    for (var y = cy * sy + ys.x; y < cy * sy + ys.y; y = y + 1u) {
        for (var x = cx * sx + xs.x; x < cx * sx + xs.y; x = x + 1u) {
            let t = texel(x, y);
            a.total = a.total + 1u;
            if (t.a > 0.0 && t.a <= near_cut) {
                a.covered = a.covered + 1u;
                a.color = a.color + t.rgb * dim;
            }
        }
    }
    // Glow is the same for every pixel of the cell: add it once per covered pixel.
    a.color = a.color + g * f32(a.covered);
    return a;
}

fn write(idx: u32, glyph: u32, fg: u32, bg: u32) {
    cells[idx].glyph = glyph;
    cells[idx].fg = fg;
    cells[idx].bg = bg;
    cells[idx].flags = 1u;
}

// Mean inverse depth of the cell's covered pixels (0 = none).
fn cell_inv_depth(cx: u32, cy: u32) -> f32 {
    var sum = 0.0;
    var n = 0u;
    for (var y = cy * p.sub.y; y < (cy + 1u) * p.sub.y; y = y + 1u) {
        for (var x = cx * p.sub.x; x < (cx + 1u) * p.sub.x; x = x + 1u) {
            let t = texel(x, y);
            if (t.a > 0.0) {
                sum = sum + 1.0 / max(t.a, 1e-6);
                n = n + 1u;
            }
        }
    }
    if (n == 0u) { return 0.0; }
    return sum / f32(n);
}

// Ramp: the level by brightness (plus dither), kept while it stays within
// half a level plus the margin of last frame's.
fn ramp_cell(idx: u32, cx: u32, cy: u32, px: i32, py: i32, prev: u32) -> u32 {
    return ramp_from(part(cx, cy, 1u, 1u, 0u, 0u), idx, px, py, prev);
}

// The ramp cell from the cell's pixels, already summed.
fn ramp_from(a: Acc, idx: u32, px: i32, py: i32, prev: u32) -> u32 {
    let n = p.counts.x;
    if (coverage(a) < p.f1.x || n == 0u) { return 0u; }
    let c = mean(a);
    let l = tone(c);
    var d = 0.0;
    if ((p.sub.w & DITHER) != 0u) { d = bayer(px, py) - 0.5; }
    var v = l * f32(n - 1u) + d;
    // Scatter lit cells only: shadow stays empty.
    if (v >= 0.5) {
        // (Not on a character: its letters follow its features, eyes and
        // mouth, not a random weight.)
        var scatter = p.look.x;
        if (figure) { scatter = 0.0; }
        v = max(v + (cell_hash(px, py) - 0.5) * scatter, 1.0);
    }
    var k = min(u32(max(rnd(v), 0.0)), n - 1u);
    let pk = held(prev, HOLD_RAMP);
    if (pk != NONE && pk < n && abs(v - f32(pk)) <= 0.5 + margin()) { k = pk; }
    write(idx, ramp_char(k), glyph_fg(c, l), cell_bg(c));
    return hold(HOLD_RAMP, k);
}

// ----- edges ---------------------------------------------------------------------------

struct EdgePx {
    strength: f32,
    xx: f32,
    yy: f32,
    xy: f32,
};

fn clampx(x: i32) -> u32 { return u32(clamp(x, 0, i32(p.counts.y) - 1)); }
fn clampy(y: i32) -> u32 { return u32(clamp(y, 0, i32(p.counts.z) - 1)); }

fn inv_depth(t: vec4<f32>) -> f32 {
    if (t.a > 0.0) { return 1.0 / max(t.a, 1e-6); }
    return 0.0;
}

fn edge_px(x: u32, y: u32) -> EdgePx {
    let t = max(p.f0.z, 1e-3);
    let tl = 0.2 * t;
    let td = 0.25 * t;
    let tn = 0.45 * t;
    let pa = max(p.f1.w, 1e-3);
    let xi = i32(x);
    let yi = i32(y);
    // neighbor order: (-1,-1) (0,-1) (1,-1) (-1,0) (1,0) (-1,1) (0,1) (1,1)
    var lum: array<f32, 8>;
    var inv: array<f32, 8>;
    var nor: array<vec3<f32>, 8>;
    let offs = array<vec2<i32>, 8>(
        vec2<i32>(-1, -1), vec2<i32>(0, -1), vec2<i32>(1, -1), vec2<i32>(-1, 0),
        vec2<i32>(1, 0), vec2<i32>(-1, 1), vec2<i32>(0, 1), vec2<i32>(1, 1));
    for (var k = 0; k < 8; k = k + 1) {
        let q = vec2<i32>(i32(clampx(xi + offs[k].x)), i32(clampy(yi + offs[k].y)));
        let c = textureLoad(color_tex, q, 0);
        lum[k] = dot(c.rgb, LUM) / tl;
        inv[k] = inv_depth(c);
        nor[k] = textureLoad(normal_tex, q, 0).xyz / tn;
    }
    let lx = (lum[2] + 2.0 * lum[4] + lum[7] - lum[0] - 2.0 * lum[3] - lum[5]) * 0.25;
    let ly = (lum[5] + 2.0 * lum[6] + lum[7] - lum[0] - 2.0 * lum[1] - lum[2]) * 0.25;
    var ns = 0.0;
    var ntxx = 0.0;
    var ntyy = 0.0;
    var ntxy = 0.0;
    for (var c = 0; c < 3; c = c + 1) {
        let gx = (nor[2][c] + 2.0 * nor[4][c] + nor[7][c] - nor[0][c] - 2.0 * nor[3][c] - nor[5][c]) * 0.25;
        let gy = (nor[5][c] + 2.0 * nor[6][c] + nor[7][c] - nor[0][c] - 2.0 * nor[1][c] - nor[2][c]) * 0.25;
        ns = ns + gx * gx + gy * gy;
        let gxp = gx / pa;
        ntxx = ntxx + gxp * gxp;
        ntyy = ntyy + gy * gy;
        ntxy = ntxy + gxp * gy;
    }
    let ci = inv_depth(texel(x, y));
    let near = max(ci, max(inv[3], max(inv[4], max(inv[1], inv[6]))));
    var lap = 0.0;
    if (near > 0.0) {
        lap = abs(4.0 * ci - inv[3] - inv[4] - inv[1] - inv[6]) / (near * td);
    }
    var e: EdgePx;
    e.strength = sqrt(lx * lx + ly * ly + ns + lap * lap);
    let lxp = lx / pa;
    e.xx = lxp * lxp + ntxx;
    e.yy = ly * ly + ntyy;
    e.xy = lxp * ly + ntxy;
    if (lap > 1.0 && near > 0.0) {
        let dx = (inv[2] + 2.0 * inv[4] + inv[7] - inv[0] - 2.0 * inv[3] - inv[5]) * 0.25 / near / pa;
        let dy = (inv[5] + 2.0 * inv[6] + inv[7] - inv[0] - 2.0 * inv[1] - inv[2]) * 0.25 / near;
        let k = lap * lap / max(dx * dx + dy * dy, 1e-12);
        e.xx = e.xx + dx * dx * k;
        e.yy = e.yy + dy * dy * k;
        e.xy = e.xy + dx * dy * k;
    }
    return e;
}

// An edge glyph's hold, or 0 for too few edge pixels. Last frame's edge
// stays with fewer pixels (by the margin) and keeps its direction while the
// angle stays within the margin of its sector.
fn edge_cell(idx: u32, cx: u32, cy: u32, prev: u32) -> u32 {
    let sx = p.sub.x;
    let sy = p.sub.y;
    var count = 0u;
    var xx = 0.0;
    var yy = 0.0;
    var xy = 0.0;
    var color = vec3<f32>(0.0);
    var covered = 0u;
    for (var y = cy * sy; y < (cy + 1u) * sy; y = y + 1u) {
        for (var x = cx * sx; x < (cx + 1u) * sx; x = x + 1u) {
            let e = scratch[y * p.counts.y + x];
            if (e.x > 1.0) {
                count = count + 1u;
                xx = xx + e.y;
                yy = yy + e.z;
                xy = xy + e.w;
            }
            let t = texel(x, y);
            if (t.a > 0.0) {
                covered = covered + 1u;
                color = color + t.rgb;
            }
        }
    }
    color = color + cell_glow(cx, cy) * f32(covered);
    let full = u32(max(ceil(f32(sx * sy) * p.f0.w), 1.0));
    let was = held(prev, HOLD_EDGE);
    var need = full;
    if (was != NONE) { need = u32(max(ceil(f32(full) * (1.0 - margin())), 1.0)); }
    if (count < need) { return 0u; }
    let theta = 0.5 * atan2(2.0 * xy, xx - yy);
    let raw = degrees(theta) + 90.0;
    let deg = raw - 180.0 * floor(raw / 180.0);
    var k = 0u;
    if (deg >= 22.5 && deg < 157.5) {
        if (deg < 67.5) { k = 1u; } else if (deg < 112.5) { k = 2u; } else { k = 3u; }
    }
    if (was != NONE && was < 4u) {
        let off = abs(deg - f32(was) * 45.0);
        if (min(off, 180.0 - off) <= 22.5 + margin() * 45.0) { k = was; }
    }
    var fg: u32;
    if (p.edge.w > 0.5) {
        fg = pack(p.edge.xyz, 255u);
    } else if (covered == 0u) {
        fg = glyph_fg(vec3<f32>(1.0), 1.0);
    } else {
        fg = glyph_fg(color / f32(covered), 1.0);
    }
    var bg = 0u;
    if (covered * 2u >= sx * sy) { bg = cell_bg(color / f32(max(covered, 1u))); }
    write(idx, p.edge_glyphs[k], fg, bg);
    return hold(HOLD_EDGE, k);
}

// ----- blocks --------------------------------------------------------------------------

fn half_cell(idx: u32, cx: u32, cy: u32) {
    let top = part(cx, cy, 1u, 2u, 0u, 0u);
    let bot = part(cx, cy, 1u, 2u, 0u, 1u);
    let t = coverage(top) >= p.f1.x;
    let b = coverage(bot) >= p.f1.x;
    if (t && b) {
        write(idx, 0x2580u, block_color(mean(top)), block_color(mean(bot)));
    } else if (t) {
        write(idx, 0x2580u, block_color(mean(top)), 0u);
    } else if (b) {
        write(idx, 0x2584u, block_color(mean(bot)), 0u);
    }
}

// Quadrants: last frame's split stays while its error is within the margin
// of the best.
fn quad_cell(idx: u32, cx: u32, cy: u32, prev: u32) -> u32 {
    var col: array<vec3<f32>, 4>;
    var on: array<bool, 4>;
    var mask = 0u;
    for (var k = 0u; k < 4u; k = k + 1u) {
        let a = part(cx, cy, 2u, 2u, k % 2u, k / 2u);
        col[k] = mean(a);
        on[k] = coverage(a) >= p.f1.x;
        if (on[k]) { mask = mask | (1u << k); }
    }
    if (mask == 0u) { return 0u; }
    if (mask != 15u) {
        var sum = vec3<f32>(0.0);
        for (var k = 0u; k < 4u; k = k + 1u) {
            if (on[k]) { sum = sum + col[k]; }
        }
        write(idx, QUADRANTS[mask], block_color(sum / f32(countOneBits(mask))), 0u);
        return hold(HOLD_QUAD, mask);
    }
    let was = held(prev, HOLD_QUAD);
    var kept_err = -1.0;
    var kept_fg = vec3<f32>(0.0);
    var kept_bg = vec3<f32>(0.0);
    var best_err = 3.4e38;
    var best_pat = 15u;
    var best_fg = vec3<f32>(0.0);
    var best_bg = vec3<f32>(0.0);
    // Solid first; a split must beat it by QUAD_MARGIN (same as the CPU).
    for (var step = 0u; step < 8u; step = step + 1u) {
        var pat = 15u;
        if (step > 0u) { pat = step * 2u - 1u; }
        var a = vec3<f32>(0.0);
        var na = 0.0;
        var b = vec3<f32>(0.0);
        var nb = 0.0;
        for (var k = 0u; k < 4u; k = k + 1u) {
            if (((pat >> k) & 1u) == 1u) { a = a + col[k]; na = na + 1.0; } else { b = b + col[k]; nb = nb + 1.0; }
        }
        let ma = a / na;
        var mb = ma;
        if (nb > 0.0) { mb = b / nb; }
        var err = 0.0;
        for (var k = 0u; k < 4u; k = k + 1u) {
            var m = mb;
            if (((pat >> k) & 1u) == 1u) { m = ma; }
            let d = col[k] - m;
            err = err + dot(d, d);
        }
        if (pat == was) {
            kept_err = err;
            kept_fg = ma;
            kept_bg = mb;
        }
        if (err < best_err - 1e-4) {
            best_err = err;
            best_pat = pat;
            best_fg = ma;
            best_bg = mb;
        }
    }
    if (kept_err >= 0.0 && kept_err <= best_err * (1.0 + margin()) + 1e-4) {
        best_pat = was;
        best_fg = kept_fg;
        best_bg = kept_bg;
    }
    write(idx, QUADRANTS[best_pat], block_color(best_fg), block_color(best_bg));
    return hold(HOLD_QUAD, best_pat);
}

// Braille: a dot that was on stays on until its brightness falls the
// margin (× 0.1) below the threshold; one that was off needs as much above.
fn braille_cell(idx: u32, cx: u32, cy: u32, px: i32, py: i32, prev: u32) -> u32 {
    let was = held(prev, HOLD_BRAILLE);
    let bits_tab = array<u32, 8>(0x01u, 0x08u, 0x02u, 0x10u, 0x04u, 0x20u, 0x40u, 0x80u);
    var bits = 0u;
    var color = vec3<f32>(0.0);
    var n = 0.0;
    var lsum = 0.0;
    for (var j = 0u; j < 4u; j = j + 1u) {
        for (var i = 0u; i < 2u; i = i + 1u) {
            let a = part(cx, cy, 2u, 4u, i, j);
            if (coverage(a) < p.f1.x) { continue; }
            let c = mean(a);
            let l = tone(c);
            var t = clamp(p.f1.y, 0.0, 1.0);
            if ((p.sub.w & DITHER) != 0u) {
                t = (bayer(px * 2 + i32(i), py * 4 + i32(j)) - 0.5) * 2.0 * min(t, 1.0 - t) + t;
            }
            var thr = max(t, 0.01);
            if (was != NONE) {
                if ((was & bits_tab[j * 2u + i]) != 0u) { thr = thr - margin() * 0.1; } else { thr = thr + margin() * 0.1; }
            }
            if (l >= thr) {
                bits = bits | bits_tab[j * 2u + i];
                color = color + c;
                lsum = lsum + l;
                n = n + 1.0;
            }
        }
    }
    if (bits == 0u) { return hold(HOLD_BRAILLE, 0u); }
    let c = color / n;
    write(idx, 0x2800u + bits, glyph_fg(c, lsum / n), cell_bg(c));
    return hold(HOLD_BRAILLE, bits);
}

// ----- shapes --------------------------------------------------------------------------

const TONE_WEIGHT: f32 = 6.0;

// Shapes: last frame's glyph stays while its error is within the margin of
// the best.
// How much a cell's brightness must vary to be matched by shape. A
// character's tone is squeezed into a narrow band (FIGURE_TOP above its
// floor), so its threshold is scaled to that band, and halved: its
// details (eyes, brows, a mouth, the hands) are what it is read by.
fn shape_contrast() -> f32 {
    if (figure) { return p.f1.z * (FIGURE_TOP - p.look2.w) * 0.5; }
    return p.f1.z;
}

fn shape_cell(idx: u32, cx: u32, cy: u32, px: i32, py: i32, prev: u32) -> u32 {
    // A quick look at the quarters first: a flat cell (most of a surface)
    // goes to the ramp without sampling the full glyph grid. With at least
    // 2 × 2 pixels the quarters split the cell exactly, so they add up to
    // it (one read of the cell, not two).
    let split = p.sub.x >= 2u && p.sub.y >= 2u;
    var a: Acc;
    a.covered = 0u;
    a.total = 0u;
    a.color = vec3<f32>(0.0);
    if (!split) {
        a = part(cx, cy, 1u, 1u, 0u, 0u);
        if (coverage(a) < p.f1.x * 0.5) { return 0u; }
    }
    var qlo = 3.4e38;
    var qhi = -3.4e38;
    for (var k = 0u; k < 4u; k = k + 1u) {
        let q = part(cx, cy, 2u, 2u, k % 2u, k / 2u);
        if (split) {
            a.covered = a.covered + q.covered;
            a.total = a.total + q.total;
            a.color = a.color + q.color;
        }
        var v = 0.0;
        if (q.covered > 0u) { v = tone(mean(q)) * coverage(q); }
        qlo = min(qlo, v);
        qhi = max(qhi, v);
    }
    if (coverage(a) < p.f1.x * 0.5) { return 0u; }
    if (qhi - qlo < shape_contrast() * 0.5) {
        return ramp_from(a, idx, px, py, prev);
    }
    let gsx = u32(glyph_data(0));
    let gsy = u32(glyph_data(1));
    let max_mean = glyph_data(2);
    let n = gsx * gsy;
    var want: array<f32, 64>;
    var lo = 3.4e38;
    var hi = -3.4e38;
    var tsum = 0.0;
    for (var j = 0u; j < gsy; j = j + 1u) {
        for (var i = 0u; i < gsx; i = i + 1u) {
            let pa = part(cx, cy, gsx, gsy, i, j);
            var v = 0.0;
            if (pa.covered > 0u) { v = tone(mean(pa)) * coverage(pa); }
            want[j * gsx + i] = v;
            lo = min(lo, v);
            hi = max(hi, v);
            tsum = tsum + v;
        }
    }
    if (hi - lo < shape_contrast()) {
        return ramp_from(a, idx, px, py, prev);
    }
    let nf = f32(max(n, 1u));
    let t_mean = tsum / nf;
    let tone_target = t_mean * max_mean;
    var best = 3.4e38;
    var best_ch = 0x20u;
    var best_g = 0u;
    let stride = n + 2u;
    for (var g = 0u; g < p.counts.w; g = g + 1u) {
        let base = 4u + g * stride;
        let c_mean = glyph_data(base + 1u);
        let tone_err = (tone_target - c_mean) * (tone_target - c_mean) * nf * TONE_WEIGHT;
        if (tone_err >= best) { continue; }
        var err = tone_err;
        for (var k = 0u; k < n; k = k + 1u) {
            let d = (want[k] - t_mean) * max_mean - (glyph_data(base + 2u + k) - c_mean);
            err = err + d * d;
            if (err >= best) { break; }
        }
        if (err < best) {
            best = err;
            best_ch = bitcast<u32>(glyph_data(base));
            best_g = g;
        }
    }
    // Last frame's glyph, if it is still nearly as good.
    let pg = held(prev, HOLD_SHAPE);
    if (pg != NONE && pg < p.counts.w && pg != best_g) {
        let base = 4u + pg * stride;
        let c_mean = glyph_data(base + 1u);
        var err = (tone_target - c_mean) * (tone_target - c_mean) * nf * TONE_WEIGHT;
        for (var k = 0u; k < n; k = k + 1u) {
            let d = (want[k] - t_mean) * max_mean - (glyph_data(base + 2u + k) - c_mean);
            err = err + d * d;
        }
        if (err <= best * (1.0 + margin()) + 1e-6) {
            best_ch = bitcast<u32>(glyph_data(base));
            best_g = pg;
        }
    }
    if (!(best_ch == 0x20u && bg_kind() == 0u)) {
        let c = mean(a);
        write(idx, best_ch, glyph_fg(c, tone(c)), cell_bg(c));
    }
    return hold(HOLD_SHAPE, best_g);
}

// Pass 1 (edges mode only): one invocation per G-buffer pixel.
@compute @workgroup_size(8, 8)
fn edges_main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.counts.y || id.y >= p.counts.z) { return; }
    let e = edge_px(id.x, id.y);
    scratch[id.y * p.counts.y + id.x] = vec4<f32>(e.strength, e.xx, e.yy, e.xy);
}

// Glow and separation on together: `glow_extract` and `cell_depth_main`
// in one pass, reading each pixel once (each read of the frame costs ~2 ms
// at 1080p on an Intel iGPU).
@compute @workgroup_size(8, 8)
fn cell_pre_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let cols = u32(p.view.z);
    if (id.x >= cols || id.y >= u32(p.view.w)) { return; }
    var sum = vec3<f32>(0.0);
    var m = 3.4e38;
    var at = vec2<i32>(-1, -1);
    var inv = 0.0;
    var n = 0u;
    for (var y = id.y * p.sub.y; y < (id.y + 1u) * p.sub.y; y = y + 1u) {
        for (var x = id.x * p.sub.x; x < (id.x + 1u) * p.sub.x; x = x + 1u) {
            let t = texel(x, y);
            if (t.a > 0.0) {
                sum = sum + max(t.rgb - vec3<f32>(p.glow.x), vec3<f32>(0.0));
                inv = inv + 1.0 / max(t.a, 1e-6);
                n = n + 1u;
            }
            // As in `cell_min_depth`.
            if (t.a < -ART_OCCLUDER) { continue; }
            let d = abs(t.a);
            if (d > 0.0 && d < m) {
                m = d;
                at = vec2<i32>(i32(x), i32(y));
            }
        }
    }
    let idx = id.y * cols + id.x;
    scratch[p.offs.w + idx] = vec4<f32>(sum / f32(p.sub.x * p.sub.y), 0.0);
    var fig = 0.0;
    if (at.x >= 0) { fig = textureLoad(normal_tex, at, 0).w; }
    if (n > 0u) { inv = inv / f32(n); }
    scratch[u32(p.look2.y) + idx] = vec4<f32>(m, fig, inv, 0.0);
}

// Glow passes (one invocation per cell): bright part per cell, then blur
// across, then down (× strength). Same math as ae_raster::ascii::glow_field.
@compute @workgroup_size(8, 8)
fn glow_extract(@builtin(global_invocation_id) id: vec3<u32>) {
    let cols = u32(p.view.z);
    if (id.x >= cols || id.y >= u32(p.view.w)) { return; }
    var sum = vec3<f32>(0.0);
    for (var y = id.y * p.sub.y; y < (id.y + 1u) * p.sub.y; y = y + 1u) {
        for (var x = id.x * p.sub.x; x < (id.x + 1u) * p.sub.x; x = x + 1u) {
            let t = texel(x, y);
            if (t.a > 0.0) {
                sum = sum + max(t.rgb - vec3<f32>(p.glow.x), vec3<f32>(0.0));
            }
        }
    }
    scratch[p.offs.w + id.y * cols + id.x] = vec4<f32>(sum / f32(p.sub.x * p.sub.y), 0.0);
}

@compute @workgroup_size(8, 8)
fn glow_blur_x(@builtin(global_invocation_id) id: vec3<u32>) {
    let cols = i32(p.view.z);
    let rows = i32(p.view.w);
    let cx = i32(id.x);
    let cy = i32(id.y);
    if (cx >= cols || cy >= rows) { return; }
    let n = i32(p.glow_k.x);
    var acc = vec3<f32>(0.0);
    for (var t = 0; t <= 2 * n; t = t + 1) {
        let x = cx + t - n;
        if (x >= 0 && x < cols) {
            acc = acc + scratch[p.offs.w + u32(cy * cols + x)].xyz * glow_w(t);
        }
    }
    scratch[p.offs.z + u32(cy * cols + cx)] = vec4<f32>(acc, 0.0);
}

@compute @workgroup_size(8, 8)
fn glow_blur_y(@builtin(global_invocation_id) id: vec3<u32>) {
    let cols = i32(p.view.z);
    let rows = i32(p.view.w);
    let cx = i32(id.x);
    let cy = i32(id.y);
    if (cx >= cols || cy >= rows) { return; }
    let nx = i32(p.glow_k.x);
    let n = i32(p.glow_k.y);
    var acc = vec3<f32>(0.0);
    for (var t = 0; t <= 2 * n; t = t + 1) {
        let y = cy + t - n;
        if (y >= 0 && y < rows) {
            acc = acc + scratch[p.offs.z + u32(y * cols + cx)].xyz * glow_w(2 * nx + 1 + t);
        }
    }
    scratch[p.offs.w + u32(cy * cols + cx)] = vec4<f32>(acc * p.glow.y, 0.0);
}

// Pass 2: one invocation per cell.
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let cols = u32(p.view.z);
    let rows = u32(p.view.w);
    if (id.x >= cols || id.y >= rows) { return; }
    let idx = id.y * cols + id.x;
    var tint = 0u;
    if (p.glow.w > 0.5) {
        tint = pack(to255(cell_glow(id.x, id.y) * p.glow.z), 255u);
    }
    // Last frame's choice, unless the content changed under it (depth jump).
    // (From the depth pass when separation is on.)
    var inv = 0.0;
    if (p.look.w > 0.0) {
        inv = scratch[u32(p.look2.y) + idx].z;
    } else {
        inv = cell_inv_depth(id.x, id.y);
    }
    var prev = 0u;
    if (p.stab.z > 0.5) {
        let old = cells[idx];
        if (old.hold != 0u && abs(inv - old.inv) <= p.stab.y * max(inv, old.inv)) { prev = old.hold; }
    }
    cells[idx] = CellOut(0u, 0u, 0u, 0u, tint, 0u, inv);
    let px = p.view.x + i32(id.x);
    let py = p.view.y + i32(id.y);
    // Silhouettes: only the nearest surface counts; beside something much
    // nearer, the cell stays dark (an outline).
    let sep = p.look.w;
    if (sep > 0.0) {
        let me = near_depth(id.x, id.y);
        near_cut = me + sep;
        figure = near_figure(id.x, id.y);
        var dark = false;
        // Beside a character in front of it (by any depth): black, the
        // character's silhouette ring.
        var ring = false;
        for (var k = 0u; k < 4u; k = k + 1u) {
            var q = vec2<i32>(i32(id.x), i32(id.y));
            if (k == 0u) { q.x -= 1; } else if (k == 1u) { q.x += 1; } else if (k == 2u) { q.y -= 1; } else { q.y += 1; }
            if (q.x < 0 || q.y < 0 || q.x >= i32(cols) || q.y >= i32(rows)) { continue; }
            let d = near_depth(u32(q.x), u32(q.y));
            dark = dark || d < me - sep;
            ring = ring || (!figure && near_figure(u32(q.x), u32(q.y)) && d < me);
        }
        if (ring) { return; }
        if (dark) {
            if (p.look2.x <= 0.0) { return; }
            dim = p.look2.x;
        }
    }
    var now = 0u;
    switch p.sub.z {
        case 0u: { now = ramp_cell(idx, id.x, id.y, px, py, prev); }
        case 1u: {
            now = edge_cell(idx, id.x, id.y, prev);
            if (now == 0u) { now = ramp_cell(idx, id.x, id.y, px, py, prev); }
        }
        case 2u: { half_cell(idx, id.x, id.y); }
        case 3u: { now = quad_cell(idx, id.x, id.y, prev); }
        case 4u: { now = braille_cell(idx, id.x, id.y, px, py, prev); }
        case 5u: { now = shape_cell(idx, id.x, id.y, px, py, prev); }
        default: {}
    }
    cells[idx].hold = now;
}


// Metering for the automatic exposure: one workgroup samples the drawn
// pixels on a 64 × 64 grid (empty ones, the sky, left out), takes their
// log-average brightness and eases the exposure toward key / average (in
// log space, so up and down take as long). Same as ae_raster's `meter`.
var<workgroup> sums: array<vec2<f32>, 256>;

@compute @workgroup_size(256)
fn meter_main(@builtin(local_invocation_index) t: u32) {
    let w = p.counts.y;
    let h = p.counts.z;
    var acc = vec2<f32>(0.0);
    for (var i = t; i < 4096u; i = i + 256u) {
        let x = (i % 64u) * w / 64u;
        let y = (i / 64u) * h / 64u;
        let c = textureLoad(color_tex, vec2<i32>(i32(x), i32(y)), 0);
        if (c.a > 0.0) { acc += vec2<f32>(log(max(dot(c.rgb, LUM), 1e-4)), 1.0); }
    }
    sums[t] = acc;
    workgroupBarrier();
    for (var s = 128u; s > 0u; s = s >> 1u) {
        if (t < s) { sums[t] += sums[t + s]; }
        workgroupBarrier();
    }
    if (t == 0u && sums[0].y > 0.0) {
        let avg = exp(sums[0].x / sums[0].y);
        let want = clamp(p.meter1.y / max(avg, 1e-4), p.meter1.z, p.meter1.w);
        var e = want;
        if (meter[0].y > 0.5) { e = exp(mix(log(max(meter[0].x, 1e-4)), log(want), p.meter2.x)); }
        meter[0] = vec4<f32>(e, 1.0, avg, 0.0);
    }
}
