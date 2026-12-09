// GPU particles: each slot lives, dies and is born again at its emitter;
// a compute pass moves them and writes them straight into a glyph sprite
// batch, which the sprite renderer then draws. Appended to scene.wgsl and
// sprites.wgsl (for the globals, the wind and the noise).

struct Emitter {
    a: vec4<f32>,   // xyz = position, w = count
    b: vec4<f32>,   // xyz = launch direction, w = spread (cone half angle)
    c: vec4<f32>,   // x = shape (0 point, 1 sphere, 2 disc, 3 box), yzw = size
    d: vec4<f32>,   // speed min/max, life min/max
    e: vec4<f32>,   // xyz = gravity, w = drag
    f: vec4<f32>,   // x = wind, y = turbulence, z = size at birth, w = at death
    c0: vec4<f32>,  // rgb = color at birth, w = glyph steps over the life (0 = random)
    c1: vec4<f32>,  // rgb = color mid-life, w = flicker
    c2: vec4<f32>,  // rgb = color at death, w = looping
    h: vec4<f32>,   // x = dt, y = burst now, z = random seed
};

@group(1) @binding(10) var<uniform> em: Emitter;
// Per particle: (pos, age), (velocity, life), (generation, seed, -, -).
@group(1) @binding(11) var<storage, read_write> pstate: array<vec4<f32>>;
// The sprite batch the particles are drawn from (SpriteRaw words).
@group(1) @binding(12) var<storage, read_write> pout: array<u32>;

// A small integer hash, for each particle's fresh random numbers.
fn phash(x: u32) -> u32 {
    var h = x * 0x9E3779B1u;
    h = (h ^ (h >> 16u)) * 0x7FEB352Du;
    h = (h ^ (h >> 15u)) * 0x846CA68Bu;
    return h ^ (h >> 16u);
}

fn prand(s: ptr<function, u32>) -> f32 {
    *s = phash(*s + 0x632BE5ABu);
    return f32(*s >> 8u) / 16777216.0;
}

// Birth: where, how fast, how long.
fn spawn(i: u32, generation: f32, age: f32) {
    var s = phash(i * 7919u + u32(generation) * 104729u + u32(em.h.z));
    let r3 = vec3<f32>(prand(&s), prand(&s), prand(&s));
    var off = vec3<f32>(0.0);
    let kind = u32(em.c.x);
    if (kind == 1u) {
        // In a ball (even by volume).
        let z = r3.x * 2.0 - 1.0;
        let a = r3.y * 6.2831853;
        let d = sqrt(max(1.0 - z * z, 0.0));
        off = vec3<f32>(d * cos(a), z, d * sin(a)) * em.c.y * pow(r3.z, 0.3333);
    } else if (kind == 2u) {
        // On a flat disc.
        let a = r3.y * 6.2831853;
        off = vec3<f32>(cos(a), 0.0, sin(a)) * em.c.y * sqrt(r3.z);
    } else if (kind == 3u) {
        off = (r3 * 2.0 - 1.0) * em.c.yzw;
    }
    // A direction within the cone around the launch direction.
    let dir = normalize(em.b.xyz + vec3<f32>(0.0, 1e-6, 0.0));
    let cos_t = mix(1.0, cos(em.b.w), prand(&s));
    let sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
    let phi = prand(&s) * 6.2831853;
    var up = vec3<f32>(0.0, 1.0, 0.0);
    if (abs(dir.y) > 0.99) {
        up = vec3<f32>(1.0, 0.0, 0.0);
    }
    let t1 = normalize(cross(up, dir));
    let t2 = cross(dir, t1);
    let v = (t1 * cos(phi) * sin_t + t2 * sin(phi) * sin_t + dir * cos_t) * mix(em.d.x, em.d.y, prand(&s));
    let life = max(mix(em.d.z, em.d.w, prand(&s)), 1e-3);
    pstate[i * 3u] = vec4<f32>(em.a.xyz + off, age);
    pstate[i * 3u + 1u] = vec4<f32>(v, life);
    pstate[i * 3u + 2u] = vec4<f32>(generation, prand(&s), 0.0, 0.0);
}

fn write_sprite(i: u32, pos: vec3<f32>, size: f32, color: vec3<f32>, phase: f32, glyph: u32) {
    let w = i * 9u;
    pout[w] = bitcast<u32>(pos.x);
    pout[w + 1u] = bitcast<u32>(pos.y);
    pout[w + 2u] = bitcast<u32>(pos.z);
    pout[w + 3u] = bitcast<u32>(size);
    pout[w + 4u] = bitcast<u32>(color.x);
    pout[w + 5u] = bitcast<u32>(color.y);
    pout[w + 6u] = bitcast<u32>(color.z);
    pout[w + 7u] = bitcast<u32>(phase);
    pout[w + 8u] = glyph;
}

@compute @workgroup_size(64)
fn cs_particles(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= u32(em.a.w)) {
        return;
    }
    let dt = em.h.x;
    let looping = em.c2.w > 0.5;
    var s0 = pstate[i * 3u];
    var gen = pstate[i * 3u + 2u].x;
    if (em.h.y > 0.5) {
        // A burst: every particle is born now.
        spawn(i, gen + 1.0, 0.0);
        s0 = pstate[i * 3u];
        gen = gen + 1.0;
    } else {
        let life = pstate[i * 3u + 1u].w;
        let age = s0.w + dt;
        if (s0.w < 0.0 && age >= 0.0) {
            // Its turn to be born (slots start staggered).
            spawn(i, gen + 1.0, age);
        } else if (s0.w >= 0.0 && age >= life && looping) {
            spawn(i, gen + 1.0, age - life);
        } else {
            pstate[i * 3u].w = age;
        }
        s0 = pstate[i * 3u];
    }
    var s1 = pstate[i * 3u + 1u];
    let seed = pstate[i * 3u + 2u].y;
    let age = s0.w;
    let life = s1.w;
    if (age < 0.0 || age >= life) {
        // Unborn or dead: nothing to draw.
        write_sprite(i, s0.xyz, 0.0, vec3<f32>(0.0), seed, 0u);
        return;
    }
    // Move: gravity (or buoyancy), swirl, drag, carried by the wind.
    var p = s0.xyz;
    var v = s1.xyz;
    if (em.f.y > 0.0) {
        let q = p * 1.3 + vec3<f32>(g.time.x * 0.7 + seed * 17.0);
        let swirl = vec3<f32>(value_noise(q.xz) - 0.5, value_noise(q.xy + 5.1) - 0.5, value_noise(q.zy + 9.7) - 0.5);
        v = v + swirl * 2.0 * em.f.y * dt;
    }
    v = (v + em.e.xyz * dt) * exp(-em.e.w * dt);
    p = p + v * dt;
    if (em.f.x > 0.0) {
        p = p + wind_at(p, seed) * em.f.x * 3.0 * dt;
    }
    pstate[i * 3u] = vec4<f32>(p, age);
    pstate[i * 3u + 1u] = vec4<f32>(v, life);

    let k = clamp(age / life, 0.0, 1.0);
    var color = mix(em.c0.rgb, em.c1.rgb, clamp(k * 2.0, 0.0, 1.0));
    color = mix(color, em.c2.rgb, clamp(k * 2.0 - 1.0, 0.0, 1.0));
    color = color * (1.0 + em.c1.w * sin(g.time.x * 11.0 + seed * 40.0));
    let size = mix(em.f.z, em.f.w, k);
    let steps = u32(em.c0.w);
    var glyph = u32(seed * 64.0);
    if (steps > 0u) {
        glyph = min(u32(k * f32(steps)), steps - 1u);
    }
    write_sprite(i, p, size, max(color, vec3<f32>(0.0)), seed, glyph);
}
