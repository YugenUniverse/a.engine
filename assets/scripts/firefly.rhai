// A firefly: wanders about where it started, its light breathing.
// Params: speed (m/s, 0.8), roam (m, 2).

fn on_start(me) {
    this.home = me.position;
    this.goal = me.position;
    this.speed = me.param("speed") ?? 0.8;
    this.roam = me.param("roam") ?? 2.0;
    this.phase = rand(0.0, 6.28);
}

fn on_update(me, dt) {
    if me.position.distance(this.goal) < 0.05 {
        let r = this.roam;
        this.goal = this.home + vec3(rand(-r, r), rand(0.0, 0.8), rand(-r, r));
    }
    me.move_toward(this.goal, this.speed * dt);
    let glow = 0.55 + 0.45 * sin(time() * 3.0 + this.phase);
    me.set("LightSource", "Point.color", vec3(0.9, 1.0, 0.35) * glow);
}
