// Pass 1: one instanced quad per cell, drawn 1:1 into an offscreen texture.
// Must match ae_font::software::render pixel for pixel.

struct Globals {
    grid_px: vec4<f32>,   // xy = grid size in pixels, zw = cell size in pixels
    params: vec4<u32>,    // x = atlas slots per row, y = underline rows
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var atlas: texture_2d<f32>;

const BOLD: u32 = 1u;
const UNDERLINE: u32 = 8u;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) slot: u32,
    @location(2) @interpolate(flat) fg: vec4<f32>,
    @location(3) @interpolate(flat) bg: vec4<f32>,
    @location(4) @interpolate(flat) flags: u32,
};

@vertex
fn vs(
    @builtin(vertex_index) vi: u32,
    @location(0) cell_pos: vec2<u32>,
    @location(1) slot: u32,
    @location(2) fg: vec4<f32>,
    @location(3) bg: vec4<f32>,
    @location(4) flags: u32,
) -> VOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let c = corners[vi];
    let cell = g.grid_px.zw;
    let px = (vec2<f32>(cell_pos) + c) * cell;
    let ndc = vec2<f32>(px.x / g.grid_px.x * 2.0 - 1.0, 1.0 - px.y / g.grid_px.y * 2.0);
    var out: VOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local = c * cell;
    out.slot = slot;
    out.fg = fg;
    out.bg = bg;
    out.flags = flags;
    return out;
}

@fragment
fn fs(in: VOut) -> @location(0) vec4<f32> {
    let cw = u32(g.grid_px.z);
    let ch = u32(g.grid_px.w);
    let lp = min(vec2<u32>(floor(in.local)), vec2<u32>(cw - 1u, ch - 1u));
    let origin = vec2<u32>((in.slot % g.params.x) * cw, (in.slot / g.params.x) * ch);
    var a = textureLoad(atlas, origin + lp, 0).r;
    if ((in.flags & BOLD) != 0u && lp.x > 0u) {
        a = max(a, textureLoad(atlas, origin + lp - vec2<u32>(1u, 0u), 0).r);
    }
    if ((in.flags & UNDERLINE) != 0u && lp.y >= ch - g.params.y) {
        a = 1.0;
    }
    // Premultiplied: alpha says how much of a backdrop the cell hides.
    return mix(in.bg, in.fg, a);
}
