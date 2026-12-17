# Art and animation

## ae_paint

```sh
cargo run --release -p ae_paint -- hero.aeg
```

`ae_paint` draws ASCII art and animates it: layers, frames with their own
times, onion skin, tags ("walk", "attack") and events on frames. The mouse
draws (left), erases (right) and pans (middle). `p l r b f t i s` pick the
tools, `space` plays, `, .` step frames, `n` adds one, `o` is the onion
skin and ctrl+s saves. The full list is at the top of
`tools/ae_paint/src/main.rs`. It opens and saves `.aeg` (the engine's own format,
readable text), REXPaint `.xp`, ANSI `.ans` and `.txt`. It exports `.png`
and `.gif`.

## Playing it in a game

```rust
let doc = aengine::io::load(aengine::asset_path!("hero.aeg"))?;
let anim = doc.animation();
let mut player = AnimPlayer::new(&anim, "walk");

// each frame:
for event in player.update(&anim, ctx.dt()) { /* "step": play a sound */ }
if let Some(frame) = player.grid(&anim) {
    screen.blit(frame, at, Blend::Over);
}
```

In 3D, an `AsciiSpriteDraw` shows the same art in the world, facing the
camera or placed on a surface.

## Images to ASCII

```sh
cargo run --release -p ae_cli -- convert photo.png --mode edges --cols 120
```

The modes are `ramp`, `edges`, `shapes`, `half`, `quad` and `braille`;
`examples/ascii_shader.rs` shows each one on a lit scene (keys 1–6). The
same converters turn 3D renders into letters (see [Going 3D](3d.md)).
