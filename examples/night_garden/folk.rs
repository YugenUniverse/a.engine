//! Lanterns' people: CC0 bodies, clothes and hair from one skeleton
//! (`assets/models/folk`), dressed, dyed and given the shared clips.

use super::*;

/// Turn node `i` by `q` in model space (about its own joint).
/// A recolouring of a texture's colours (`folk`).
pub(crate) type Dye = fn(Vec3) -> Vec3;

/// A figure from the folk models (assets/models/folk, see its CREDITS):
/// a body, the clothes on it and its hair, coloured its own way
/// (`dye` recolours the clothes' texture, `hair` tints the hair), with the
/// animation library's clips in the order the game plays them ([`clips`]).
/// The body is hidden where the clothes cover it, and the hair where it
/// would poke out of a hood.
pub(crate) fn folk(body: &str, clothes: &[(&str, Dye)], hair: &str, hair_tint: Vec3) -> Model {
    let load = |name: &str| {
        let path = aengine::asset_path!("models/folk").join(name);
        Model::load(&path).unwrap_or_else(|e| panic!("a folk model (assets/models/folk): {e}"))
    };
    let library = load("animations.glb");
    let animated = |n: &str| {
        let mut m = load(n);
        m.add_animations_from(&library);
        m
    };
    let (mut body, mut hair) = (animated(body), animated(hair));
    let mut pieces: Vec<Model> = clothes.iter().map(|(n, _)| animated(n)).collect();
    // (Compared as they'll stand once worn: on the body's bones.)
    hair.stand_on(&body);
    for piece in &mut pieces {
        piece.stand_on(&body);
    }
    for piece in &pieces {
        body.hide_under(piece, 0.03, Some("Idle_Loop"));
        hair.hide_under(piece, 0.035, Some("Idle_Loop"));
    }
    for (piece, (_, dye)) in pieces.iter_mut().zip(clothes) {
        for t in &mut piece.textures {
            let px: Vec<u8> = t
                .rgba()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| {
                    let c = dye(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0) * 255.0;
                    [c.x as u8, c.y as u8, c.z as u8, p[3]]
                })
                .collect();
            *t = Texture::new(t.width(), t.height(), px);
        }
    }
    // The hair, and the body's own hair material (its brows).
    for m in hair.materials.iter_mut().chain(body.materials.iter_mut().filter(|m| m.name.contains("Hair"))) {
        m.material.color *= hair_tint;
    }
    for piece in &pieces {
        body.wear(piece);
    }
    body.wear(&hair);
    let order = [
        "Idle_Loop",
        "Walk_Loop",
        "Jog_Fwd_Loop",
        "Sword_Attack",
        "Hit_Chest",
        "Death01",
        "Idle_Talking_Loop",
        "Walk_Loop",
        "Idle_Loop",
    ];
    body.animations =
        order.iter().map(|n| body.animation(n).cloned().expect("a clip of the folk animations")).collect();
    body
}

/// Wren: the peasant's clothes in slate under a ranger's hood dyed to
/// match, long silver hair framing her face. (The hood also covers where
/// her shoulders meet the collar: the shirt was made for a flatter-
/// shouldered body, and bare skin stood out over it there.)
pub(crate) fn wren_folk() -> Model {
    folk(
        "woman.glb",
        &[("peasant_woman.glb", slate), ("hood_woman.glb", slate_greens)],
        "hair_long.glb",
        Vec3::new(0.95, 0.95, 0.95),
    )
}

/// A ranger's greens dyed Wren's slate blue.
pub(crate) fn slate_greens(c: Vec3) -> Vec3 {
    let k = hsv(c);
    let w = band(k.x, 0.18, 0.5, 0.04) * smooth(0.15, 0.3, k.y);
    c.lerp(from_hsv(Vec3::new(0.6, k.y * 0.45, k.z * 1.1)), w)
}

/// Hue (0..1), saturation, value of a colour, and back.
pub(crate) fn hsv(c: Vec3) -> Vec3 {
    let (max, min) = (c.max_element(), c.min_element());
    let d = max - min;
    let h = if d < 1e-6 {
        0.0
    } else if max == c.x {
        ((c.y - c.z) / d).rem_euclid(6.0)
    } else if max == c.y {
        (c.z - c.x) / d + 2.0
    } else {
        (c.x - c.y) / d + 4.0
    };
    Vec3::new(h / 6.0, if max > 0.0 { d / max } else { 0.0 }, max)
}

pub(crate) fn from_hsv(c: Vec3) -> Vec3 {
    let (h, s, v) = (c.x.rem_euclid(1.0) * 6.0, c.y, c.z);
    let f = |n: f32| {
        let k = (n + h) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    Vec3::new(f(5.0), f(3.0), f(1.0))
}

/// The hero's clothes: the ranger's greens turned to the rust red of the
/// old road.
pub(crate) fn rust(c: Vec3) -> Vec3 {
    let k = hsv(c);
    let w = band(k.x, 0.18, 0.5, 0.04) * smooth(0.15, 0.3, k.y);
    c.lerp(from_hsv(Vec3::new(0.02, (k.y * 0.85).min(0.75), k.z * 0.95)), w)
}

/// Wren's clothes: the peasant's dark brown cloth dyed slate blue (the
/// light leather and linen stay; soft edges, so no flecks of brown are
/// left where the cloth's shading crosses a line).
pub(crate) fn slate(c: Vec3) -> Vec3 {
    let k = hsv(c);
    let w = band(k.x, 0.0, 0.16, 0.04) * smooth(0.08, 0.22, k.y) * (1.0 - smooth(0.4, 0.6, k.z));
    c.lerp(from_hsv(Vec3::new(0.6, k.y * 0.45, k.z * 1.15)), w)
}

/// 0 to 1 as `x` goes from `a` to `b`, eased.
pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 1 inside `lo..hi`, easing to 0 over `soft` outside it.
pub(crate) fn band(x: f32, lo: f32, hi: f32, soft: f32) -> f32 {
    smooth(lo - soft, lo + soft, x) * (1.0 - smooth(hi - soft, hi + soft, x))
}
