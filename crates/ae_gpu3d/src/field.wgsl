// Ground field (appended to scene.wgsl + sprites.wgsl): a grid laid over
// the ground holding fluid-like layers that grass, water and soft ground
// read instead of working everything out per blade, vertex or pixel.
//
// - Grass bend: each cell is a spring pulled toward the winds plus any
//   trampling, coupled to its neighbours so disturbances spread as
//   ripples; trampled grass recovers.
// - Water height: the wave equation; pushes splash rings, gusts stir chop
//   (swells from the winds are added analytically where it is read).
// - Soft ground dents (snow, sand, mud): pressed by pushes, slowly filling
//   and slumping.
// - Light: every point light summed per cell, once per frame.

struct FieldPush {
    p: vec4<f32>,   // xy = world xz, z = radius, w = strength
    d: vec4<f32>,   // xy = direction (directional pushes), z = 1 radial / 0 directional, w = layer mask
};

struct FieldParams {
    a: vec4<f32>,   // x = dt, y/z = shift (cells, old = new + shift), w = push count
    b: vec4<f32>,   // x = stiffness, y = damping, z = spread, w = recovery rate (1/s)
    c: vec4<f32>,   // x = wind gain, y = max lean, z = cells per side, w = grass light height
    d: vec4<f32>,   // water: x = (speed / cell)², y = damping, z = splash, w = chop
    e: vec4<f32>,   // soft ground: x = press, y = fill, z = slump; w = water max height
    t: vec4<f32>,   // terrain: xy = origin (world xz), z = sample step, w = samples per side (0 = flat)
    pushes: array<FieldPush, 32>,
};

@group(1) @binding(5) var<uniform> fp: FieldParams;
@group(1) @binding(6) var field_prev_a: texture_2d<f32>;   // bend xz, velocity xz
@group(1) @binding(7) var field_prev_b: texture_2d<f32>;   // trample xz, dent
@group(1) @binding(12) var field_prev_w: texture_2d<f32>;  // water height, velocity
@group(1) @binding(13) var field_out_w: texture_storage_2d<rgba16float, write>;
@group(1) @binding(8) var field_out_a: texture_storage_2d<rgba16float, write>;
@group(1) @binding(9) var field_out_b: texture_storage_2d<rgba16float, write>;
@group(1) @binding(10) var light_out_grass: texture_storage_2d<rgba16float, write>;
@group(1) @binding(11) var light_out_ground: texture_storage_2d<rgba16float, write>;
@group(1) @binding(14) var terrain: texture_2d<f32>;

fn terrain_sample(i: vec2<i32>) -> f32 {
    return textureLoad(terrain, clamp(i, vec2<i32>(0), vec2<i32>(i32(fp.t.w) - 1)), 0).r;
}

// Ground height at world xz (bilinear, as Heightmap::height_at).
fn terrain_height(xz: vec2<f32>) -> f32 {
    let gp = (xz - fp.t.xy) / fp.t.z;
    let i = vec2<i32>(floor(gp));
    let f = gp - floor(gp);
    let a = mix(terrain_sample(i), terrain_sample(i + vec2<i32>(1, 0)), f.x);
    let b = mix(terrain_sample(i + vec2<i32>(0, 1)), terrain_sample(i + vec2<i32>(1, 1)), f.x);
    return mix(a, b, f.y);
}

fn terrain_normal(xz: vec2<f32>) -> vec3<f32> {
    let e = fp.t.z;
    let dx = terrain_height(xz + vec2<f32>(e, 0.0)) - terrain_height(xz - vec2<f32>(e, 0.0));
    let dz = terrain_height(xz + vec2<f32>(0.0, e)) - terrain_height(xz - vec2<f32>(0.0, e));
    return normalize(vec3<f32>(-dx, 2.0 * e, -dz));
}

fn field_cell_world(cell: vec2<u32>) -> vec2<f32> {
    let size = g.field.z / fp.c.z;
    return g.field.xy + (vec2<f32>(cell) + 0.5) * size;
}

fn clamp_cell(c: vec2<i32>) -> vec2<i32> {
    return clamp(c, vec2<i32>(0), vec2<i32>(i32(fp.c.z) - 1));
}

fn prev_a(c: vec2<i32>) -> vec4<f32> {
    return textureLoad(field_prev_a, clamp_cell(c), 0);
}

// Sum of the four neighbours minus four times the cell (discrete Laplacian).
fn lap4(c: vec2<i32>, center: vec4<f32>, tex_id: u32) -> vec4<f32> {
    var sum = vec4<f32>(0.0);
    for (var k = 0u; k < 4u; k = k + 1u) {
        let o = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1))[k];
        let q = clamp_cell(c + o);
        if (tex_id == 0u) {
            sum = sum + textureLoad(field_prev_a, q, 0);
        } else if (tex_id == 1u) {
            sum = sum + textureLoad(field_prev_b, q, 0);
        } else {
            sum = sum + textureLoad(field_prev_w, q, 0);
        }
    }
    return sum - 4.0 * center;
}

@compute @workgroup_size(8, 8)
fn cs_field_sim(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = u32(fp.c.z);
    if (id.x >= n || id.y >= n) {
        return;
    }
    let cell = vec2<i32>(id.xy);
    // Where this cell was last frame (the field follows its center).
    let src = cell + vec2<i32>(i32(fp.a.y), i32(fp.a.z));
    let inside = all(src >= vec2<i32>(0)) && all(src < vec2<i32>(i32(n)));
    var s = vec4<f32>(0.0);
    var t = vec4<f32>(0.0);
    var w = vec4<f32>(0.0);
    var lap = vec2<f32>(0.0);
    var lap_dent = 0.0;
    var lap_water = 0.0;
    if (inside) {
        s = textureLoad(field_prev_a, src, 0);
        t = textureLoad(field_prev_b, src, 0);
        w = textureLoad(field_prev_w, src, 0);
        lap = lap4(src, s, 0u).xy;
        lap_dent = lap4(src, t, 1u).z;
        lap_water = lap4(src, w, 2u).x;
    }
    let dt = fp.a.x;
    let p = field_cell_world(id.xy);
    var bend = s.xy;
    var vel = s.zw;
    // Trampling fades back (recovery), pushes add to it and give a whoosh;
    // dents fill and slump; water velocity takes splashes.
    var tr = t.xy * exp(-fp.b.w * dt);
    var dent = (t.z + lap_dent * fp.e.z * dt) * exp(-fp.e.y * dt);
    var wh = w.x;
    var wv = w.y;
    for (var k = 0u; k < u32(fp.a.w); k = k + 1u) {
        let q = fp.pushes[k];
        let off = p - q.p.xy;
        let dist = length(off);
        if (dist < q.p.z) {
            var fall = 1.0 - dist / q.p.z;
            fall = fall * fall;
            var dir = q.d.xy;
            if (q.d.z > 0.5) {
                dir = off / max(dist, 1e-4);
            }
            let mask = u32(q.d.w);
            if ((mask & 1u) != 0u) {
                tr = tr + dir * q.p.w * fall * dt;
                vel = vel + dir * q.p.w * fall * dt * 4.0;
            }
            // (Water splashes are handled below, over at least 3 cells.)

            if ((mask & 4u) != 0u) {
                dent = dent + q.p.w * fall * fp.e.x * dt;
            }
        }
    }
    // Water splashes: down in the middle, up in a rim around it, adding up
    // to zero over the disc, so they move water and never remove it (or
    // the level would sink with every stone). At least 3 cells wide, or
    // the grid can't resolve the rim and the sum is no longer zero.
    let min_r = 3.0 * g.field.z / fp.c.z;
    for (var k = 0u; k < u32(fp.a.w); k = k + 1u) {
        let q = fp.pushes[k];
        if ((u32(q.d.w) & 2u) == 0u) {
            continue;
        }
        let r = max(q.p.z, min_r);
        let dist = length(p - q.p.xy);
        if (dist < r) {
            let u = (dist / r) * (dist / r);
            let crater = (1.0 - u) * (1.0 - u) * (1.0 - 4.0 * u);
            // Same total push as a splash of the asked radius.
            wv = wv - q.p.w * crater * fp.d.z * dt * 10.0 * (q.p.z / r) * (q.p.z / r);
        }
    }
    dent = clamp(dent, 0.0, 1.0);
    // Water: waves spread at the set speed and die out; the gusts stir it.
    wv = wv + (lap_water * fp.d.x - wv * fp.d.y) * dt;
    var stir = 0.0;
    for (var k = 0u; k < u32(g.time.y); k = k + 1u) {
        stir = stir + g.winds[2u * k].z * (wind_gust(k, p) - 0.5);
    }
    wv = wv + stir * fp.d.w * dt;
    // A gentle pull back to the rest level, so any drift settles out.
    wv = wv - wh * 0.5 * dt;
    wh = wh + wv * dt;
    // The hard limit: a crest that reaches it stops dead.
    let capped = clamp(wh, -fp.e.w, fp.e.w);
    if (capped != wh) {
        wv = 0.0;
    }
    wh = capped;
    let max_lean = fp.c.y;
    let tl = length(tr);
    if (tl > max_lean) {
        tr = tr * (max_lean / tl);
    }
    // Spring toward the wind gusts plus the trampling, coupled to the
    // neighbours (the spread term carries ripples across the field).
    let goal = gust_at(vec3<f32>(p.x, 0.0, p.y)).xz * fp.c.x + tr;
    let acc = (goal - bend) * fp.b.x - vel * fp.b.y + lap * fp.b.z;
    vel = vel + acc * dt;
    bend = bend + vel * dt;
    let bl = length(bend);
    if (bl > max_lean) {
        bend = bend * (max_lean / bl);
    }
    textureStore(field_out_a, cell, vec4<f32>(bend, vel));
    textureStore(field_out_b, cell, vec4<f32>(tr, dent, 0.0));
    textureStore(field_out_w, cell, vec4<f32>(wh, wv, 0.0, 0.0));
}

// Point light reaching `p` on a surface facing `n` (`wrap` as in `shade`).
fn field_point_light(p: vec3<f32>, n: vec3<f32>, wrap: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let ci = cluster_index(p);
    let first = clusters[2u * ci];
    let end = first + clusters[2u * ci + 1u];
    for (var k = first; k < end; k = k + 1u) {
        let l = lights[clusters[k]];
        let d = l.a.xyz - p;
        let d2 = dot(d, d);
        let r = l.b.w;
        if (d2 >= r * r) {
            continue;
        }
        let inv = inverseSqrt(max(d2, 1e-12));
        let ndl = (dot(d, n) * inv + wrap) / (1.0 + wrap);
        if (ndl <= 0.0) {
            continue;
        }
        let f = 1.0 - d2 * inv / r;
        sum = sum + l.b.rgb * (f * f) * ndl;
    }
    return sum;
}

@compute @workgroup_size(8, 8)
fn cs_field_light(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = u32(fp.c.z);
    if (id.x >= n || id.y >= n) {
        return;
    }
    let p = field_cell_world(id.xy);
    var ground = vec3<f32>(p.x, g.field2.x, p.y);
    var up = vec3<f32>(0.0, 1.0, 0.0);
    if (fp.t.w > 0.5) {
        ground.y = terrain_height(p);
        up = terrain_normal(p);
    }
    // Blades stand upright on any slope; the ground faces its slope.
    let grass = ground + vec3<f32>(0.0, fp.c.w, 0.0);
    textureStore(light_out_grass, vec2<i32>(id.xy), vec4<f32>(field_point_light(grass, vec3<f32>(0.0, 1.0, 0.0), 1.0), 1.0));
    textureStore(light_out_ground, vec2<i32>(id.xy), vec4<f32>(field_point_light(ground, up, 0.0), 1.0));
}
