//! Drawing a frame: the scene on the GPU (meshes, grass, lights, the
//! figures posed) rendered as letters or pixels.

use super::*;

pub(crate) struct Scene {
    pub(crate) r: Gpu3D,
    pub(crate) ground: MeshId,
    pub(crate) pillar: MeshId,
    pub(crate) floor: MeshId,
    pub(crate) cube: MeshId,
    /// Stones of a few shapes (`Mesh::rock`).
    pub(crate) stones: Vec<MeshId>,
    pub(crate) ball: MeshId,
    /// The sky round the camera: dark overhead, a deep blue glow along the
    /// horizon, brightest under the moon (vertex colors).
    pub(crate) sky: MeshId,
    pub(crate) body: GpuModel,
    pub(crate) grass: SpriteBatch,
    pub(crate) flowers: SpriteBatch,
    pub(crate) grass_set: GlyphSetId,
    pub(crate) flower_set: GlyphSetId,
    pub(crate) spark_set: GlyphSetId,
    /// ASCII art standing in the world: the signpost's board.
    pub(crate) sign: AsciiSprite,
    pub(crate) fox: GpuModel,
    pub(crate) keeper: GpuModel,
    pub(crate) wolf: GpuModel,
    /// One-off sprays used in turn: sparks off a blow, the wolf's embers.
    pub(crate) sparks: Vec<Particles>,
    pub(crate) next_spark: usize,
    pub(crate) fur: GlyphSetId,
    /// The fire (GPU particles): flames and embers on the wind, their
    /// glyphs cooling `*` `+` `.`.
    pub(crate) fire: [Particles; 2],
    pub(crate) cooling: GlyphSetId,
    pub(crate) tongues: GlyphSetId,
    /// Dust where the figure's feet land: one-shot puffs used in turn.
    pub(crate) dust: Vec<Particles>,
    pub(crate) next_dust: usize,
    pub(crate) puffs: GlyphSetId,
    pub(crate) ramp: GlyphSetId,
    pub(crate) stone: GlyphSetId,
    pub(crate) soil: GlyphSetId,
    pub(crate) cloth: GlyphSetId,
    pub(crate) moss: TextureId,
    /// Wood grain for the lantern posts.
    pub(crate) grain: TextureId,
}

impl Scene {
    pub(crate) fn new(mut r: Gpu3D, land: &Heightmap, models: [&Model; 4]) -> Result<Self, String> {
        let [body, fox, keeper, wolf] = models;
        let grass_set = r.add_glyph_set_ordered("\\|/", -1.5)?; // hairline blades
        let flower_set = r.add_glyph_set_ordered("*.o+", 1.0)?;
        let spark_set = r.add_glyph_set_ordered("*'.^,", 1.2)?;
        let cooling = r.add_glyph_set_ordered("*+.", 1.0)?;
        // Flames: tongues pointing up, from the hot core to the cooling tips.
        let tongues = r.add_glyph_set_ordered("A^'.", 1.0)?;
        let font = aengine::font::FontSpec::default_px(32.0).load().map_err(|e| e.to_string())?;
        let wood = Rgba::new(70, 45, 28, 255);
        let sign =
            r.upload_ascii_weighted(&[art(&SIGN_BOARD, Rgba::new(235, 215, 170, 255), wood, None)], &font, SIGN_WEIGHT);
        let fur = r.add_glyph_set_weighted(" .,:;~-=+*#%", 1.3)?;
        let body_gpu = r.upload_model(body);
        let fox = r.upload_model(fox);
        let keeper = r.upload_model(keeper);
        let wolf = r.upload_model(wolf);
        let sparks = (0..6).map(|_| r.add_particles(&ParticleEmitter::sparks(Vec3::ZERO))).collect();
        let puffs = r.add_glyph_set_ordered("o:.", 1.0)?;
        let hearth = land.ground(RUIN.x, RUIN.y) + Vec3::Y * 0.08;
        let fire = [
            r.add_particles(&ParticleEmitter::flame(hearth)),
            // (Few and small: up close at the fire they drift past the
            // camera, and large ones turn into big crosses.)
            r.add_particles(&ParticleEmitter {
                count: 170,
                size: (0.05, 0.02),
                life: (1.2, 3.0),
                ..ParticleEmitter::embers(hearth + Vec3::Y * 0.3)
            }),
        ];
        let dust = (0..8).map(|_| r.add_particles(&ParticleEmitter::dust(Vec3::ZERO))).collect();
        let ramp = r.add_glyph_set_weighted(" .:-=+*#%@", 1.5)?;
        let stone = r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8bdpqNDO0", 1.5)?;
        let soil = r.add_glyph_set_weighted(" .,'`:;", 1.0)?;
        let cloth = r.add_glyph_set_weighted(" .:-=+xX#", 1.3)?;
        let moss = r.add_texture(&moss_texture());
        let grain = r.add_texture(&aengine::raster::texgen::planks(128, 3, 7));
        r.set_terrain(Some(land));

        let mut rng = Rng::new(11);
        let mut grass = Vec::with_capacity(GRASS);
        let mut flowers = Vec::new();
        while grass.len() < GRASS {
            let xz = Vec2::new(rng.range_f32(-16.0, 16.0), rng.range_f32(-19.0, 13.0));
            // The hilltop inside the ring is paved; the trail is worn bare
            // (thinning toward its edges).
            if xz.distance(RUIN) < RING + 0.6 || trail_distance(xz) < 0.25 + rng.f32() * 0.35 {
                continue;
            }
            // Fewer, shorter blades up on the windy high ground.
            let up = land.height_at(xz.x, xz.y) / HILL;
            if rng.f32() < up * 0.35 {
                continue;
            }
            // Hairline blades carry less ink: brighter, cool greens (deep
            // teal to sea green), dry ones up high.
            let shade = rng.range_f32(0.8, 1.8);
            let dry = (rng.f32() - 0.85 + up * 0.15).max(0.0) * 1.5;
            let base = Vec3::new(0.1, 0.42, 0.3).lerp(Vec3::new(0.2, 0.55, 0.34), rng.f32());
            let green = (base * shade + Vec3::new(0.25, 0.12, 0.0) * dry).min(Vec3::ONE);
            let pos = land.ground(xz.x, xz.y);
            grass.push(GlyphSprite {
                pos,
                size: rng.range_f32(0.14, 0.32) * (1.0 - up * 0.3),
                color: green,
                phase: rng.f32(),
                glyph: (rng.f32() * 3.0) as u32,
            });
            if rng.f32() < 0.02 * (1.0 - up) {
                let c = if rng.f32() < 0.7 { Vec3::new(0.95, 0.95, 0.9) } else { Vec3::new(0.75, 0.65, 1.0) };
                flowers.push(GlyphSprite {
                    pos: pos + Vec3::new(0.03, 0.0, 0.0),
                    size: rng.range_f32(0.07, 0.11),
                    color: c,
                    phase: rng.f32(),
                    glyph: (rng.f32() * 4.0) as u32,
                });
            }
        }
        Ok(Self {
            // 1 m cells: the hills are gentle, and finer far triangles
            // cost ~0.8 ms (shadows, solids, painted) for no visible gain.
            ground: r.upload(&land.mesh(120)),
            pillar: r.upload(&Mesh::cylinder(0.42, 1.0, 24)),
            floor: r.upload(&Mesh::cylinder(RING + 0.5, 0.16, 64)),
            cube: r.upload(&Mesh::cube(1.0)),
            stones: (0..5).map(|k| r.upload(&Mesh::rock(0.17, k + 10))).collect(),
            body: body_gpu,
            ball: r.upload(&Mesh::sphere(1.0, 32, 20)),
            sky: r.upload(&sky_dome()),
            grass: r.upload_sprites(&grass),
            flowers: r.upload_sprites(&flowers),
            r,
            grass_set,
            flower_set,
            spark_set,
            sign,
            fox,
            keeper,
            wolf,
            sparks,
            next_spark: 0,
            fur,
            fire,
            cooling,
            tongues,
            dust,
            next_dust: 0,
            puffs,
            ramp,
            stone,
            soil,
            cloth,
            moss,
            grain,
        })
    }
}

/// A lantern at `m` (a unit lantern: about a unit tall, centered): a
/// glass box in `glass`, its dark iron frame (corner posts, a base, a
/// cap with a little roof) and a ring to hang it by, so it reads as a
/// lantern close up, not a glowing cube.
pub(crate) fn draw_lantern(r: &mut Gpu3D, cube: MeshId, m: Mat4, glass: &Material) {
    let iron = Material { specular: 0.5, shininess: 24.0, ..Material::color(Vec3::new(0.09, 0.08, 0.08)) };
    let part = |at: Vec3, size: Vec3| m * Mat4::from_translation(at) * Mat4::from_scale(size);
    r.draw(cube, part(Vec3::ZERO, Vec3::new(0.66, 0.78, 0.66)), glass);
    r.draw(cube, part(Vec3::new(0.0, -0.45, 0.0), Vec3::new(0.86, 0.12, 0.86)), &iron);
    r.draw(cube, part(Vec3::new(0.0, 0.45, 0.0), Vec3::new(0.9, 0.12, 0.9)), &iron);
    r.draw(cube, part(Vec3::new(0.0, 0.57, 0.0), Vec3::new(0.55, 0.14, 0.55)), &iron);
    r.draw(cube, part(Vec3::new(0.0, 0.72, 0.0), Vec3::new(0.08, 0.2, 0.3)), &iron);
    for (x, z) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
        r.draw(cube, part(Vec3::new(0.36 * x, 0.0, 0.36 * z), Vec3::new(0.09, 0.84, 0.09)), &iron);
    }
}

impl Garden {
    /// The 3D scene into a window layer of `px` pixels covering `view`.
    pub(crate) fn render(&mut self, s: &mut Grid, view: Rect, px: (u32, u32)) -> Option<aengine::gpu3d::Layer> {
        let (letters, ascii) = (self.letters, self.style.clone());
        let sc = self.scene.as_mut()?;
        let t = self.t;
        let r = &mut sc.r;
        // (Each view sets the lens it needs: back to the usual first.)
        let lens = aengine::raster::Camera3D::default();
        (r.camera.projection, r.camera.near, r.camera.far, r.camera.roll) = (lens.projection, lens.near, lens.far, 0.0);
        // How far off the camera is (fog and shadows widen with it), where
        // fog starts, and where grass starts fading.
        let (dist, fog_start, grass_near) = match self.view {
            View::Follow => {
                self.camera.apply(&mut r.camera);
                // Raised to see over the ground (looking at the same point).
                let target = self.camera.orbit.target;
                let floor = self.land.height_at(r.camera.position.x, r.camera.position.z) + 0.3;
                r.camera.position.y = (r.camera.position.y + self.lift).max(floor);
                r.camera.look_at(target);
                let d = self.camera.orbit.distance;
                (d, (d * 0.7).max(10.0), (d * 0.8).max(7.0))
            }
            View::Eyes => {
                self.eyes.apply(&mut r.camera);
                (6.0, 10.0, 7.0)
            }
            View::Isometric => {
                // Smoothly, not on the letter grid: following a walker, a
                // whole-cell pan jumps the picture a cell every few frames
                // (the user saw it shake with every step).
                self.iso.apply(&mut r.camera);
                // (Orthographic: everything is about `back()` from the eye;
                // fog starts round the looked-at point, grass is all seen.)
                let back = self.iso.back();
                (self.iso.height * 0.6, back - self.iso.height * 0.3, back + self.iso.height)
            }
            View::Flyover => {
                self.flyover.apply(self.fly_t, &mut r.camera);
                let d = self.flyover.sample(self.fly_t).map_or(12.0, |k| k.position.distance(k.target));
                (d, (d * 0.7).max(10.0), (d * 0.8).max(7.0))
            }
        };
        // Just after a change of view: eased in from the last view (fog
        // and grass moved by as much as the camera stands off from where
        // the new view has it).
        let (fog_start, grass_near) = if self.blend.active() {
            let focus = self.figure.pos + Vec3::Y * 0.9;
            let rig = r.camera.position.distance(focus);
            r.camera = self.blend.apply(r.camera, focus, (self.t - self.drawn_t).max(0.0));
            let off = r.camera.position.distance(focus) - rig;
            (fog_start + off, grass_near + off)
        } else {
            (fog_start, grass_near)
        };
        self.drawn = Some(r.camera);
        self.drawn_t = self.t;
        r.camera = r.camera.turned(self.shake.rotation());
        r.render_scale = match self.scale {
            None => self.auto.scale(),
            Some(i) => SCALES[i],
        };
        // Auto resolution lowers the painted ground first.
        r.painted_scale = if self.scale.is_none() { self.auto.painted() } else { 1.0 };
        if letters {
            r.fine_letters = self.fine;
            r.fit_hybrid(view, px);
        } else {
            r.fit_pixels(view, px);
        }
        r.time = t;
        r.winds = vec![Wind { strength: 0.3, ..Wind::default() }];
        r.bloom = self.bloom.then_some(Bloom { threshold: 0.55, radius: 0.045, strength: 2.2 });
        // Fog and shadows widen with the shot.
        r.fog = self.fog.then_some(Fog { color: Vec3::new(0.03, 0.04, 0.09), density: 0.03, start: fog_start });
        let me = self.figure.pos;
        // (The flyover's shadows are round the ruin it circles.)
        let shade_at = if self.view == View::Flyover { self.land.ground(RUIN.x, RUIN.y) } else { me };
        r.shadow = Some(Shadow {
            center: shade_at,
            radius: (dist * 0.7).clamp(9.0, 26.0),
            resolution: 1024,
            ..Shadow::default()
        });
        // The moon behind the ruin, low: it rims the pillars, the fire
        // lights them from inside.
        // (Drawn lower in the sky than its light comes from, so it shows in
        // the shot while still lighting the ground.)
        let moon_dir = Vec3::new(0.12, -0.17, 1.0).normalize();
        let light_dir = Vec3::new(0.12, -0.5, 1.0).normalize();
        r.lights = vec![Light::Directional { dir: light_dir, color: Vec3::new(0.36, 0.44, 0.7) }];
        // The sky's own faint light from the meadow side: the slope up to
        // the ruin faces away from the moon, and was all but black.
        r.lights.push(Light::Directional {
            dir: Vec3::new(-0.15, -0.55, -1.0).normalize(),
            color: Vec3::new(0.15, 0.18, 0.29),
        });
        let fire = self.land.ground(RUIN.x, RUIN.y) + Vec3::Y * 0.08;
        let flicker = 1.0 + 0.12 * (t * 13.0).sin() * (t * 7.3).cos() + 0.06 * (t * 23.0).sin();
        r.lights.push(Light::Point {
            pos: fire + Vec3::Y * 0.6,
            color: Vec3::new(2.4, 1.05, 0.4) * flicker,
            range: 9.0,
        });
        r.ambient = Vec3::new(0.07, 0.08, 0.13);
        // Characters: a cool rim of moonlight, darker bodies (they stand
        // out from the fire-lit stone).
        r.rim = Vec3::new(0.32, 0.38, 0.55);
        r.figure_shade = 0.55;
        // The field rides along with the figure.
        r.field = Some(GroundField {
            center: Vec2::new(me.x, me.z),
            size: 30.0,
            resolution: 256,
            grass: GrassLayer { recovery: 0.2, ..GrassLayer::default() },
            ..GroundField::default()
        });
        let pose = self.player.pose(&self.body);
        // (Down, its Fall clip lays it on its back.)
        let place =
            Mat4::from_translation(me) * Mat4::from_rotation_y(self.figure.facing.x.atan2(self.figure.facing.z));
        // The lantern hangs below the right hand (straight down, whichever
        // way the hand bone's own axes point).
        let hand = pose.world(&self.body)[self.body.node("hand_r").unwrap_or(0)];
        let lantern = (place * hand).transform_point3(Vec3::ZERO) - Vec3::Y * 0.2;
        let feet = Vec2::new(me.x, me.z);
        r.push_field(FieldPush::radial(feet, 0.4, 6.0).on(FieldLayers::GRASS));
        let glow = 1.0 + 0.05 * (t * 17.0).sin();
        // (Wren's lamp oil: it burns brighter once the wolf is gone.)
        let reach = if self.quest == Quest::Done { 4.5 } else { 3.2 };
        r.lights.push(Light::Point { pos: lantern, color: Vec3::new(1.6, 1.1, 0.55) * glow, range: reach });
        // The lantern posts down the meadow: dark while the wolf hunts.
        for (i, p) in POSTS.iter().enumerate() {
            if self.lit[i] > 0.0 {
                let lamp = self.land.ground(p.x, p.y) + Vec3::new(0.15, 1.47, 0.0);
                let flick = 1.0 + 0.06 * (t * 11.0 + i as f32 * 2.0).sin();
                r.lights.push(Light::Point {
                    pos: lamp,
                    color: Vec3::new(2.0, 1.25, 0.5) * self.lit[i] * flick * flare(self.lit[i]),
                    range: 6.0 + 2.0 * (flare(self.lit[i]) - 1.0),
                });
            }
        }

        r.begin(Vec3::new(0.01, 0.012, 0.03));
        let sg = |set, size| SurfaceGlyphs::new(set, size);
        r.draw(
            sc.ground,
            Mat4::IDENTITY,
            &Material {
                specular: 0.0,
                field_lit: true,
                painted: true,
                glyphs: Some(sg(sc.soil, 0.12).jitter(1.5).colors(Vec3::splat(1.3), Vec3::splat(0.35))),
                ..Material::color(Vec3::new(0.16, 0.26, 0.12))
            },
        );

        // The ruin: a paved floor, a ring of mossy pillars (some broken),
        // lintels across the tallest, rubble.
        let top = self.land.height_at(RUIN.x, RUIN.y);
        let stone = |size: f32, jitter: f32| Material {
            texture: Some(sc.moss),
            world_uv: true,
            uv_scale: Vec2::splat(0.5),
            specular: 0.0,
            glyphs: Some(sg(sc.stone, size).jitter(jitter).mapping(GlyphMapping::Surface)),
            ..Material::default()
        };
        r.draw(
            sc.floor,
            Mat4::from_translation(Vec3::new(RUIN.x, top - 0.05, RUIN.y)),
            &Material {
                specular: 0.0,
                field_lit: true,
                glyphs: Some(sg(sc.stone, 0.08).jitter(2.0).colors(Vec3::splat(1.2), Vec3::splat(0.3))),
                // Pale limestone paving: lighter than the dark stones
                // ringing the fire, the grey-green pillars and the grass,
                // and less orange than the fox, so in letters they read
                // apart (warm sandstone hid the fox's fur).
                ..Material::color(Vec3::new(0.44, 0.42, 0.38))
            },
        );
        for (i, &h) in PILLARS.iter().enumerate() {
            if h <= 0.0 {
                continue;
            }
            let at = pillar_at(i);
            let m =
                Mat4::from_translation(Vec3::new(at.x, top + h / 2.0, at.y)) * Mat4::from_scale(Vec3::new(1.0, h, 1.0));
            r.draw(sc.pillar, m, &stone(0.05, 5.0));
        }
        for &i in &LINTELS {
            let (a, b) = (pillar_at(i), pillar_at((i + 1) % PILLARS.len()));
            let h = PILLARS[i].min(PILLARS[(i + 1) % PILLARS.len()]);
            let mid = (a + b) / 2.0;
            let along = b - a;
            let m = Mat4::from_translation(Vec3::new(mid.x, top + h + 0.22, mid.y))
                * Mat4::from_rotation_y(-along.y.atan2(along.x))
                * Mat4::from_scale(Vec3::new(along.length() + 0.9, 0.44, 0.62));
            r.draw(sc.cube, m, &Material { glyphs: Some(sg(sc.stone, 0.05).jitter(5.0)), ..stone(0.05, 5.0) });
        }
        // The fallen top of the broken pillar by the way in, and rubble.
        let fallen = pillar_at(1) + Vec2::new(1.0, 0.9);
        let m = Mat4::from_translation(self.land.ground(fallen.x, fallen.y) + Vec3::Y * 0.3)
            * Mat4::from_rotation_y(0.7)
            * Mat4::from_rotation_z(PI / 2.0)
            * Mat4::from_scale(Vec3::new(1.0, 1.7, 1.0));
        r.draw(sc.pillar, m, &stone(0.05, 5.0));
        // The rubble where the physics has it (shoved, tumbled).
        for &(e, size) in &self.rubble {
            let Some(g) = self.sim.world.get::<GlobalTransform>(e) else { continue };
            let m = g.matrix() * Mat4::from_scale(Vec3::new(size * 1.4, size, size));
            r.draw(sc.cube, m, &Material { glyphs: Some(sg(sc.stone, 0.04).jitter(3.0)), ..stone(0.04, 3.0) });
        }
        // The signpost: a post, its board facing back down the trail.
        let post = self.land.ground(SIGN.x, SIGN.y);
        let facing = (Vec3::new(TRAIL[0].x, 0.0, TRAIL[0].y) - Vec3::new(SIGN.x, 0.0, SIGN.y)).normalize();
        r.draw(
            sc.cube,
            Mat4::from_translation(post + Vec3::Y * 0.6) * Mat4::from_scale(Vec3::new(0.09, 1.2, 0.09)),
            &Material { specular: 0.0, ..Material::color(Vec3::new(0.3, 0.2, 0.12)) },
        );
        let board = sc.sign.placed(post + Vec3::Y * 0.85 + facing * 0.06, facing, Vec3::Y.cross(facing), 0.42);
        r.draw_ascii(&sc.sign, 0, board, &Material { specular: 0.05, ..Material::default() });
        // The fox, in fur glyphs that follow its skin as it bends, lit by
        // the flames and the lantern.
        let at = self.sim.world.get::<GlobalTransform>(self.fox.entity).map_or(fire + FOX_SPOT, |g| g.translation());
        let fox_place = Mat4::from_translation(at + Vec3::Y * self.fox.lift)
            * Mat4::from_rotation_y(self.fox.facing.x.atan2(self.fox.facing.z))
            * Mat4::from_scale(Vec3::splat(FOX_SCALE));
        // (Fur glyphs only in the painted look: in letters it becomes
        // letters like the other solids, its fur's orange their color.)
        let fur = (!self.letters).then(|| sg(sc.fur, 0.03).mapping(GlyphMapping::Surface).jitter(2.0));
        r.draw_model_posed(&sc.fox, &self.fox.model, &self.fox.pose(), fox_place, |m| Material {
            emissive: Vec3::splat(0.0),
            specular: 0.05,
            glyphs: fur,
            // (Not a pale character in letters: low on the paving, its
            // orange is what picks it out, and sparse pale letters lost it.)
            figure: !self.letters,
            ..*m
        });
        // Stones ringing the fire.
        for i in 0..8 {
            let a = i as f32 / 8.0 * TAU;
            let p = fire + Vec3::new(a.cos(), 0.0, a.sin()) * 0.6;
            let size = 0.8 + 0.4 * ((i * 7 % 5) as f32 / 4.0);
            let m = Mat4::from_translation(p - Vec3::Y * 0.08)
                * Mat4::from_rotation_y(a * 1.7)
                * Mat4::from_scale(Vec3::splat(size));
            r.draw(
                sc.stones[i % sc.stones.len()],
                m,
                &Material {
                    specular: 0.0,
                    glyphs: Some(sg(sc.stone, 0.04).jitter(3.0)),
                    // Dark, cool, soot-blackened stone (against the warm
                    // paving around it).
                    ..Material::color(Vec3::new(0.17, 0.19, 0.24))
                },
            );
        }

        // Wren by the fire, in the same cloth glyphs as the figure.
        let wren = self.sim.world.get::<GlobalTransform>(self.keeper.entity).map_or(fire, |g| g.translation());
        let wren_place =
            Mat4::from_translation(wren) * Mat4::from_rotation_y(self.keeper.facing.x.atan2(self.keeper.facing.z));
        r.draw_model_posed(
            &sc.keeper,
            &self.keeper.model,
            &self.keeper.player.pose(&self.keeper.model),
            wren_place,
            |m| Material {
                emissive: Vec3::splat(0.05),
                figure: true,
                glyphs: Some(
                    sg(sc.cloth, 0.03).mapping(GlyphMapping::Surface).colors(Vec3::splat(1.4), Vec3::splat(0.4)),
                ),
                ..*m
            },
        );
        // The lantern posts: a post, an arm, a lantern hung from it (glass,
        // dark or lit).
        for (i, p) in POSTS.iter().enumerate() {
            let foot = self.land.ground(p.x, p.y);
            let wood = Material {
                specular: 0.0,
                texture: Some(sc.grain),
                world_uv: true,
                uv_scale: Vec2::splat(1.5),
                ..Material::color(Vec3::new(0.34, 0.25, 0.16))
            };
            r.draw(
                sc.cube,
                Mat4::from_translation(foot + Vec3::Y * 0.85) * Mat4::from_scale(Vec3::new(0.1, 1.7, 0.1)),
                &wood,
            );
            r.draw(
                sc.cube,
                Mat4::from_translation(foot + Vec3::Y * 1.68) * Mat4::from_scale(Vec3::new(0.34, 0.06, 0.06)),
                &wood,
            );
            // A brace under the arm.
            r.draw(
                sc.cube,
                Mat4::from_translation(foot + Vec3::new(0.07, 1.6, 0.0))
                    * Mat4::from_rotation_z(0.8)
                    * Mat4::from_scale(Vec3::new(0.2, 0.04, 0.04)),
                &wood,
            );
            let lamp = Mat4::from_translation(foot + Vec3::new(0.15, 1.47, 0.0)) * Mat4::from_scale(Vec3::splat(0.2));
            let lit = self.lit[i];
            let glass = if lit > 0.0 {
                Material { unlit: true, ..Material::color(Vec3::new(1.9, 1.3, 0.55) * (0.15 + 0.85 * lit)) }
            } else {
                Material { specular: 0.3, ..Material::color(Vec3::new(0.12, 0.12, 0.14)) }
            };
            draw_lantern(r, sc.cube, lamp, &glass);
        }
        // The shade-wolf: the fox's body grown to a wolf's, its fur dark
        // and cold (the coat's pattern kept, so the chest and legs read),
        // a faint sheen on the dark meadow, white for a moment when struck;
        // crouching low before it springs; on its side when it falls.
        let mut eyes = Vec::new();
        if let Some(w) = &self.wolf {
            let at = self.sim.world.get::<GlobalTransform>(w.entity).map_or(Vec3::ZERO, |g| g.translation());
            let model = &self.wolf_model;
            let mut pose = w.player.pose(model);
            // (Crouching over its standing clip, not its others.)
            if w.player.current(0).map(|(c, _)| c) == Some(clips::IDLE) {
                crouch_pose(model, &mut pose, w.crouch());
            }
            // (Struck, its Hit clip recoils it; slain, its Fall clip lays
            // it on its side.)
            let place = Mat4::from_translation(at)
                * Mat4::from_rotation_y(w.facing.x.atan2(w.facing.z))
                * Mat4::from_scale(Vec3::splat(WOLF_SCALE));
            let flash = w.flash / 0.15;
            r.draw_model_posed(&sc.wolf, model, &pose, place, |m| Material {
                color: m.color * Vec3::new(0.42, 0.46, 0.62),
                emissive: Vec3::new(0.02, 0.025, 0.045) + Vec3::splat(2.5 * flash),
                specular: 0.15,
                // (As the fox: in letters, lit letters by its shape and
                // coat, not a character's even pale ones, which made its
                // body one flat band.)
                figure: !self.letters,
                ..*m
            });
            // Coal eyes, flaring as it crouches (gone dark when it falls).
            if w.alive() {
                let head = place * pose.world(model)[model.node("head").unwrap_or(0)];
                let burn = 1.2 + 3.0 * w.crouch();
                for spot in self.wolf_eyes {
                    let p = head.transform_point3(spot);
                    eyes.push(GlyphSprite {
                        glyph: 0,
                        ..GlyphSprite::new(p, 0.05 + 0.03 * w.crouch(), Vec3::new(2.6, 0.55, 0.12) * burn)
                    });
                }
                if w.crouch() > 0.0 {
                    let p = head.transform_point3((self.wolf_eyes[0] + self.wolf_eyes[1]) * 0.5);
                    r.lights.push(Light::Point { pos: p, color: Vec3::new(1.5, 0.3, 0.05) * w.crouch(), range: 2.0 });
                }
            }
        }

        // The moon, far away, glowing a little, beyond the fog. (Not from
        // above, orthographic: no sky in view, and "far away" isn't.)
        let moon = r.camera.position - moon_dir * 110.0;
        if self.view != View::Isometric {
            // Behind it all, the sky: painted as it is (not letters), so the
            // hills and the ruin stand dark against the glow at the horizon.
            r.draw(
                sc.sky,
                Mat4::from_translation(r.camera.position) * Mat4::from_scale(Vec3::splat(180.0)),
                &Material {
                    unlit: true,
                    fog: false,
                    double_sided: true,
                    painted: true,
                    painted_full: true,
                    ..Material::color(Vec3::ONE)
                },
            );
            r.draw(
                sc.ball,
                Mat4::from_translation(moon) * Mat4::from_scale(Vec3::splat(5.5)),
                &Material {
                    unlit: true,
                    fog: false,
                    glyphs: Some(
                        sg(sc.ramp, 0.6).mapping(GlyphMapping::Surface).colors(Vec3::splat(1.2), Vec3::splat(0.25)),
                    ),
                    ..Material::color(Vec3::new(0.85, 0.88, 0.95))
                },
            );
        }

        // The figure (folk: see `folk`), in
        // fine cloth glyphs, a lantern in hand. A faint glow of its own,
        // so it reads against the moonlit sky.
        // (Not through its own eyes: its light still lights the way.)
        let cloth = sc.cloth;
        if self.view != View::Eyes {
            let bite = self.hero.flash / 0.25;
            r.draw_model_posed(&sc.body, &self.body, &pose, place, |m| Material {
                // (Its colors are vertex colors: the material is white;
                // red for a moment when bitten.)
                emissive: Vec3::splat(0.07) + Vec3::new(2.0, 0.15, 0.1) * bite,
                figure: true,
                // Along the body's UVs: the glyphs ride on the cloth as it bends.
                glyphs: Some(sg(cloth, 0.03).mapping(GlyphMapping::Surface).colors(Vec3::splat(1.4), Vec3::splat(0.4))),
                ..*m
            });
            let lamp = Mat4::from_translation(lantern) * Mat4::from_scale(Vec3::splat(0.12));
            draw_lantern(r, sc.cube, lamp, &Material { unlit: true, ..Material::color(Vec3::new(1.8, 1.2, 0.5)) });
        }

        if self.grass_on {
            // Far grass fades into the ground's green; the fade moves out
            // with the shot so wide views still show the meadow near the
            // figure.
            let fade = Some((grass_near, grass_near + 10.0));
            let grass = SpriteStyle { fade, ..SpriteStyle::grass(sc.grass_set, 3) };
            r.draw_sprite_batch(sc.grass, &grass);
            let flowers = SpriteStyle { wind: 0.7, fade, field: true, ..SpriteStyle::new(sc.flower_set) };
            r.draw_sprite_batch(sc.flowers, &flowers);
        }

        let mut sparks = Vec::new();
        // The lantern's flame.
        sparks.push(GlyphSprite {
            glyph: 0,
            ..GlyphSprite::new(lantern - Vec3::Y * 0.02, 0.08, Vec3::new(2.5, 1.6, 0.6))
        });
        for (i, p) in POSTS.iter().enumerate() {
            if self.lit[i] > 0.0 {
                let at = self.land.ground(p.x, p.y) + Vec3::new(0.0, 1.5, 0.0);
                sparks.push(GlyphSprite {
                    glyph: 0,
                    ..GlyphSprite::new(at, 0.1 * self.lit[i] * flare(self.lit[i]), Vec3::new(2.6, 1.7, 0.6))
                });
            }
        }
        sparks.extend(eyes);
        // The flames light the stones around them, flickering on their own.
        for k in 0..3 {
            let a = k as f32 * TAU / 3.0 + t * 0.7;
            let lick = (0.5 + 0.5 * (t * (9.0 + k as f32 * 2.7) + k as f32).sin()).powi(2);
            let pos = fire + Vec3::new(a.cos() * 0.15, 0.25 + 0.2 * lick, a.sin() * 0.15);
            r.lights.push(Light::Point { pos, color: Vec3::new(1.0, 0.45, 0.12) * (0.4 + 0.6 * lick), range: 1.4 });
        }

        // Fireflies over the meadow below, each with a small light.
        let flies: Vec<GlyphSprite> = (0..FIREFLIES)
            .map(|i| {
                let s = i as f32 * 1.37;
                let home = Vec2::new(((s * 0.618).fract() - 0.5) * 24.0, ((s * 0.4142).fract() - 0.5) * 14.0 + 5.0);
                let xz = home + Vec2::new((t * 0.21 + s).sin() * 1.5, (t * 0.17 + s * 1.3).cos() * 1.5);
                let p = self.land.ground(xz.x, xz.y) + Vec3::Y * (0.3 + 0.25 * (t * 0.9 + s * 2.0).sin());
                let blink = (0.5 + 0.5 * (t * 2.0 + s * 5.0).sin()).powi(3);
                GlyphSprite {
                    pos: p,
                    size: 0.06,
                    color: Vec3::new(1.6, 2.2, 0.6) * (0.2 + 1.3 * blink),
                    phase: 0.0,
                    glyph: 2,
                }
            })
            .collect();
        for f in &flies {
            r.lights.push(Light::Point { pos: f.pos, color: f.color * 0.9, range: 1.5 });
        }
        sparks.extend(flies);
        r.draw_sprites(&sparks, &SpriteStyle::glow(sc.spark_set));
        let [flame, embers] = sc.fire;
        r.draw_particles(flame, &SpriteStyle::glow(sc.tongues));
        r.draw_particles(embers, &SpriteStyle::glow(sc.cooling));
        // A puff of dust where each foot landed.
        for at in self.footfalls.drain(..) {
            let d = sc.dust[sc.next_dust];
            sc.next_dust = (sc.next_dust + 1) % sc.dust.len();
            r.set_particles(d, &ParticleEmitter::dust(at));
            r.burst_particles(d);
        }
        for &d in &sc.dust {
            r.draw_particles(d, &SpriteStyle::glow(sc.puffs));
        }
        // Sparks off a blow; the wolf coming apart: cold embers rising.
        let blows = self.sparks_at.drain(..).map(|at| ParticleEmitter { count: 90, ..ParticleEmitter::sparks(at) });
        let ends = self.embers_at.drain(..).map(|at| ParticleEmitter {
            count: 400,
            shape: aengine::gpu3d::EmitShape::Disc(0.5),
            spread: 0.8,
            speed: (0.4, 1.8),
            life: (1.0, 2.6),
            gravity: Vec3::Y * 0.8,
            turbulence: 1.5,
            colors: [Vec3::new(1.2, 1.6, 2.6), Vec3::new(2.4, 0.8, 0.2), Vec3::new(0.3, 0.05, 0.02)],
            ..ParticleEmitter::sparks(at)
        });
        for e in blows.chain(ends).collect::<Vec<_>>() {
            let d = sc.sparks[sc.next_spark];
            sc.next_spark = (sc.next_spark + 1) % sc.sparks.len();
            r.set_particles(d, &e);
            r.burst_particles(d);
        }
        for &d in &sc.sparks {
            r.draw_particles(d, &SpriteStyle::glow(sc.cooling));
        }

        // Stars on a dome round the camera, twinkling, beyond the fog.
        let eye = r.camera.position;
        let stars: Vec<GlyphSprite> = (0..900)
            .map(|i| {
                let u = (i as f32 * 0.6180339).fract();
                let v = (i as f32 * 0.7548776 + 0.3).fract();
                let a = u * TAU;
                // Denser toward the horizon, none below it.
                let up = 0.04 + 0.96 * v * v;
                let dir = Vec3::new(a.cos() * (1.0 - up * up).sqrt(), up, a.sin() * (1.0 - up * up).sqrt());
                let k = (i as f32 * 0.137).fract();
                let twinkle = 0.75 + 0.25 * (t * (1.5 + k * 3.0) + k * 40.0).sin();
                let color = Vec3::new(0.75 + 0.25 * k, 0.8, 1.0) * (0.35 + 1.1 * k * k) * twinkle;
                GlyphSprite {
                    pos: eye + dir * 150.0,
                    size: 1.0 + 1.6 * k * k,
                    color,
                    phase: 0.0,
                    glyph: [2, 0, 2, 1][i % 4],
                }
            })
            .collect();
        r.draw_sprites(&stars, &SpriteStyle { fog: false, ..SpriteStyle::glow(sc.spark_set) });

        Some(if letters { r.render_hybrid(s, &ascii).ok()? } else { r.render_layer() })
    }
}
