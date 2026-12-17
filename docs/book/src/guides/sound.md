# Sound

`aengine::audio` plays sounds from files or sounds made in code, mixes
them on buses with their own volumes, layers music, and places sound in 3D.

## Sounds and effects

```rust
use aengine::audio::{Audio, Bus, Sfx, Sound, synth};

let mut audio = Audio::open()?; // the sound card
let step = Sfx::one(Sound::load(aengine::asset_path!("step.ogg"))?);
audio.play(&step, Bus::Effects, 1.0, 0.0); // gain, pan
```

An `Sfx` can hold several sounds with pitch and volume variation, so a
sound played often doesn't repeat itself. `synth` makes sounds in code:
tones, noise, filters and envelopes, and ready ones such as fire, wind,
chimes, steps on grass or gravel, splashes, growls and voices. The hollow's sounds are all made
this way, with no files.

`Volumes` sets the master volume and each bus (music, effects,
ambience, voice), with a mute. Keep
it in the game's settings ([saves](ui.md#saves)).

## Sound in the world

<!-- from: crates/ae_audio/src/lib.rs -->
```rust
let mut audio = Audio::offline();
let crackle = Sfx::one(Sound::from_samples(&synth::fire(2.0, 1).looped(0.0)).looping());
let mut fire = audio.emitter(Bus::Ambience, Vec3::new(0.0, 0.0, -4.0), Spatial::default());
fire.play(&crackle);
audio.set_listener(Vec3::ZERO, Quat::IDENTITY);
```

Emitters fade with distance and pan with direction. Occlusion muffles
them behind walls, and `ReverbZone` gives a room its echo.
`Audio::offline()` runs the same mixer without a sound card, for tests.

## Music

`Music` plays layers of one piece together and fades them in and out, so
it can follow the game: drums when a fight starts, quiet after.

## In the browser

Browsers start sound only after the player clicks or presses a key, so
a web build is silent until then.
