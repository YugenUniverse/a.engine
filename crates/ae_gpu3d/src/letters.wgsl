// Fine letters: the converter's cells drawn as glyphs into the 3D layer,
// at a cell size of their own (finer than the window's grid), so surfaces
// and models get more letters than the grid has cells.

struct Params {
    place: vec4<f32>,          // the cells' rectangle in the layer (x, y, w, h px)
    grid: vec4<f32>,           // columns, rows, layer width, layer height
    // Character code of each glyph layer (4 per entry), from `first`.
    chars: array<vec4<u32>, 64>,
    info: vec4<u32>,           // x = first atlas layer, y = glyph count
    // Characters below 256 straight to their glyph: index + 1 (0: none),
    // 16 bits each. Searching the set at every corner of every cell cost
    // ~4 ms at 1080p up close (Lanterns at the fire).
    direct: array<vec4<u32>, 32>,
};

@group(0) @binding(0) var<uniform> u: Params;
// What is drawn in front of the solids (the sprites pass: grass strokes,
// fire, sparks, painted art), over `place`: letters give way where it is
// bright, so fire covers what is behind it and art shows through letters.
@group(0) @binding(1) var front_tex: texture_2d<f32>;
@group(0) @binding(2) var front_samp: sampler;
@group(1) @binding(0) var glyph_tex: texture_2d_array<f32>;
@group(1) @binding(1) var glyph_samp: sampler;

struct VsIn {
    @location(0) glyph: u32,
    @location(1) fg: u32,
    @location(2) flags: u32,
    @location(3) tint: u32,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) fg: vec4<f32>,
    @location(2) @interpolate(flat) tint: vec4<f32>,
    @location(3) @interpolate(flat) layer: i32,
};

fn unpack(v: u32) -> vec4<f32> {
    return vec4<f32>(f32(v & 255u), f32((v >> 8u) & 255u), f32((v >> 16u) & 255u), f32(v >> 24u)) / 255.0;
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32, c: VsIn) -> VsOut {
    var o: VsOut;
    let cols = u32(u.grid.x);
    let corner = vec2<f32>(f32((0x1au >> vi) & 1u), f32((0x34u >> vi) & 1u));
    let cell = vec2<f32>(f32(ii % cols), f32(ii / cols));
    let size = u.place.zw / u.grid.xy;
    let px = u.place.xy + (cell + corner) * size;
    o.pos = vec4<f32>(px.x / u.grid.z * 2.0 - 1.0, 1.0 - px.y / u.grid.w * 2.0, 0.0, 1.0);
    o.uv = corner;
    o.fg = unpack(c.fg);
    o.tint = unpack(c.tint);
    o.layer = -1;
    if ((c.flags & 1u) != 0u && c.glyph < 256u) {
        let word = c.glyph / 2u;
        let k = (u.direct[word / 4u][word % 4u] >> (16u * (c.glyph % 2u))) & 0xffffu;
        if (k > 0u) {
            o.layer = i32(u.info.x + k - 1u);
        }
    } else if ((c.flags & 1u) != 0u) {
        for (var i = 0u; i < u.info.y; i = i + 1u) {
            if (u.chars[i / 4u][i % 4u] == c.glyph) {
                o.layer = i32(u.info.x + i);
                break;
            }
        }
    }
    if (o.layer < 0 && (c.tint & 0xffffffu) == 0u) {
        o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0); // nothing to draw: off screen
    }
    return o;
}

@fragment
fn fs(i: VsOut) -> @location(0) vec4<f32> {
    let uv = (i.pos.xy - u.place.xy) / u.place.zw;
    let front = textureSampleLevel(front_tex, front_samp, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
    let f = front.rgb;
    // Bright light in front (fire, sparks) covers the letters; so does ASCII
    // art drawn in front (its occluder depth is marked past 1e8, see
    // `fs_occluder`): art hides what is behind it where it is drawn.
    var cover = smoothstep(0.05, 0.35, max(max(f.r, f.g), f.b));
    if (front.a < -1e8) { cover = 1.0; }
    var ink = 0.0;
    if (i.layer >= 0) {
        ink = textureSample(glyph_tex, glyph_samp, i.uv, i.layer).r;
    }
    // Glow: the tint is light added to the cell (premultiplied).
    let glow = min(i.tint.rgb, vec3<f32>(1.0));
    let a = max(max(glow.r, glow.g), glow.b);
    return vec4<f32>(i.fg.rgb * ink + glow * (1.0 - ink), ink + a * (1.0 - ink)) * (1.0 - cover);
}
