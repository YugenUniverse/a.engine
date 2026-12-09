//! Parse + validate the WGSL with naga, so shader errors show up with line numbers.

fn check(name: &str, src: &str) {
    let module =
        naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{}", e.emit_to_string_with_path(src, name)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string_with_path(src, name)));
}

#[test]
fn scene_shader_is_valid() {
    check("scene.wgsl", include_str!("../src/scene.wgsl"));
}

#[test]
fn ascii_shader_is_valid() {
    check("ascii.wgsl", include_str!("../src/ascii.wgsl"));
}

#[test]
fn layer_shader_is_valid() {
    check("layer.wgsl", include_str!("../src/layer.wgsl"));
}

#[test]
fn bloom_shader_is_valid() {
    check("bloom.wgsl", include_str!("../src/bloom.wgsl"));
}

#[test]
fn sprite_shader_is_valid() {
    let src = format!("{}\n{}", include_str!("../src/scene.wgsl"), include_str!("../src/sprites.wgsl"));
    check("scene.wgsl + sprites.wgsl", &src);
}

#[test]
fn field_shader_is_valid() {
    let src = format!(
        "{}\n{}\n{}",
        include_str!("../src/scene.wgsl"),
        include_str!("../src/sprites.wgsl"),
        include_str!("../src/field.wgsl")
    );
    check("scene.wgsl + sprites.wgsl + field.wgsl", &src);
}

#[test]
fn skin_shader_is_valid() {
    check("skin.wgsl", include_str!("../src/skin.wgsl"));
}

#[test]
fn particle_shader_is_valid() {
    let src = format!(
        "{}\n{}\n{}",
        include_str!("../src/scene.wgsl"),
        include_str!("../src/sprites.wgsl"),
        include_str!("../src/particles.wgsl")
    );
    check("scene.wgsl + sprites.wgsl + particles.wgsl", &src);
}
