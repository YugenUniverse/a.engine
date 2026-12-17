//! Shadows and fog, shared by the CPU and GPU renderers (same math in
//! `ae_gpu3d`'s `scene.wgsl`).

use glam::{Mat4, Vec3};

/// A shadow map for the first directional light (sun or moon). It covers a
/// square of `2 × radius` around `center`; move `center` with the player or
/// camera so nearby shadows stay sharp (best a little ahead of the camera,
/// where it looks). Shadows fade out toward the square's edge instead of
/// stopping at a line, and the square snaps to whole texels as it moves, so
/// shadow edges don't crawl.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// The middle of the area that gets shadows (follow the player).
    pub center: Vec3,
    /// How far around `center` shadows reach.
    pub radius: f32,
    /// Shadow map size in texels (square).
    pub resolution: u32,
    /// Depth bias in world units, against shadow acne.
    pub bias: f32,
    /// How far (in shadow texels) to push the lookup point along the
    /// surface normal, against acne on slopes.
    pub normal_offset: f32,
    /// Darkness of shadowed areas for that light: 1 = fully blocked.
    pub strength: f32,
    /// How much of the square's half-width, at its edge, shadows fade out
    /// over (0 = a hard cut at the edge).
    pub fade: f32,
}

impl Default for Shadow {
    fn default() -> Self {
        Self {
            center: Vec3::ZERO,
            radius: 12.0,
            resolution: 1024,
            bias: 0.05,
            normal_offset: 1.5,
            strength: 1.0,
            fade: 0.25,
        }
    }
}

impl Shadow {
    /// World → light clip space for a light travelling along `dir`
    /// (orthographic; depth 0..1 like the camera).
    pub fn view_proj(&self, dir: Vec3) -> Mat4 {
        let d = dir.try_normalize().unwrap_or(Vec3::NEG_Y);
        let up = if d.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        let r = self.radius.max(1e-3);
        // Snap the center to whole texels across the light, so a moving
        // center slides the map by texels and shadow edges hold still.
        let view = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, d, up);
        let c = view.transform_point3(self.center);
        let t = self.texel_world();
        let snapped = Vec3::new((c.x / t).round() * t, (c.y / t).round() * t, c.z);
        let center = view.inverse().transform_point3(snapped);
        let eye = center - d * r * 2.0;
        let view = glam::camera::rh::view::look_to_mat4(eye, d, up);
        let proj = glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 0.0, r * 4.0);
        proj * view
    }

    /// How much shadow is left at light-space `x`, `y` (-1..1 across the
    /// square): 1 inside, falling to 0 at the edge over `fade`.
    pub fn edge_fade(&self, x: f32, y: f32) -> f32 {
        let e = x.abs().max(y.abs());
        let f = self.fade.clamp(0.0, 1.0);
        if f <= 0.0 {
            return 1.0;
        }
        let t = ((1.0 - e) / f).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// The map's size in texels, kept within 16..=4096.
    pub fn resolution(&self) -> u32 {
        self.resolution.clamp(16, 4096)
    }

    /// World size of one shadow texel.
    pub fn texel_world(&self) -> f32 {
        2.0 * self.radius.max(1e-3) / self.resolution() as f32
    }

    /// The bias in light depth units (0..1 over `4 × radius`).
    pub fn depth_bias(&self) -> f32 {
        self.bias / (self.radius.max(1e-3) * 4.0)
    }
}

/// Distance fog: things fade toward `color` with distance from the camera.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Fog {
    /// What things fade to.
    pub color: Vec3,
    /// How fast it thickens (per world unit) after `start`.
    pub density: f32,
    /// Distance where fog begins.
    pub start: f32,
}

impl Fog {
    /// Mix `color` at `distance` from the camera toward the fog color.
    pub fn apply(&self, color: Vec3, distance: f32) -> Vec3 {
        let f = 1.0 - (-(distance - self.start).max(0.0) * self.density.max(0.0)).exp();
        color.lerp(self.color, f)
    }
}

/// A rendered shadow map: light-space depth (0..1, 1 = nothing) per texel,
/// row 0 at the top (light-space y = +1).
#[derive(Clone, Debug)]
pub struct ShadowMap {
    /// Texels a side.
    pub size: usize,
    /// Depth per texel, row-major.
    pub depth: Vec<f32>,
    /// World to light space.
    pub view_proj: Mat4,
    /// The settings it was made with.
    pub settings: Shadow,
}

impl ShadowMap {
    /// How lit a point is by the shadowed light: 0 = in shadow, 1 = lit.
    /// 3×3 percentage-closer filter of point compares.
    pub fn visibility(&self, world: Vec3, normal: Vec3) -> f32 {
        let s = &self.settings;
        let p = world + normal * s.normal_offset * s.texel_world();
        let c = self.view_proj * p.extend(1.0);
        let (x, y, z) = (c.x, c.y, c.z);
        if !(-1.0..=1.0).contains(&x) || !(-1.0..=1.0).contains(&y) || !(0.0..=1.0).contains(&z) {
            return 1.0;
        }
        let n = self.size as i32;
        let tx = ((x + 1.0) * 0.5 * n as f32).floor() as i32;
        let ty = ((1.0 - y) * 0.5 * n as f32).floor() as i32;
        let bias = s.depth_bias();
        let mut lit = 0.0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (qx, qy) = ((tx + dx).clamp(0, n - 1), (ty + dy).clamp(0, n - 1));
                if z - bias <= self.depth[(qy * n + qx) as usize] {
                    lit += 1.0;
                }
            }
        }
        let v = lit / 9.0;
        1.0 - s.strength.clamp(0.0, 1.0) * s.edge_fade(x, y) * (1.0 - v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_projection_centers_and_covers() {
        let s = Shadow { center: Vec3::new(5.0, 0.0, 5.0), radius: 10.0, ..Shadow::default() };
        let vp = s.view_proj(Vec3::new(-0.3, -1.0, -0.2));
        let c = vp * s.center.extend(1.0);
        assert!(c.x.abs() < 1e-4 && c.y.abs() < 1e-4, "center maps to the middle: {c}");
        assert!((0.0..=1.0).contains(&c.z));
        let edge = vp * (s.center + Vec3::new(9.0, 0.0, 0.0)).extend(1.0);
        assert!(edge.x.abs() <= 1.0 && edge.y.abs() <= 1.0);
        // Straight down works too (up vector switch).
        let down = s.view_proj(Vec3::NEG_Y) * s.center.extend(1.0);
        assert!(down.is_finite());
    }

    #[test]
    fn fog_fades_with_distance() {
        let f = Fog { color: Vec3::ONE, density: 0.5, start: 2.0 };
        assert_eq!(f.apply(Vec3::ZERO, 1.0), Vec3::ZERO);
        let mid = f.apply(Vec3::ZERO, 4.0).x;
        let far = f.apply(Vec3::ZERO, 40.0).x;
        assert!(mid > 0.5 && mid < 0.7 && far > 0.99, "{mid} {far}");
    }
}
