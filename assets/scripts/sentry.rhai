// A sentry: paces back and forth along where it faced, and says so at
// each end (`emit`: the game can play a step, a line).
// Params: reach (m, 4), speed (m/s, 1.2).

fn on_start(me) {
    this.a = me.position;
    this.b = me.position + me.forward * (me.param("reach") ?? 4.0);
    this.speed = me.param("speed") ?? 1.2;
    this.out = true;
}

fn on_update(me, dt) {
    let goal = if this.out { this.b } else { this.a };
    me.look_at(goal);
    me.move_toward(goal, this.speed * dt);
    if me.position.distance(goal) < 0.01 {
        this.out = !this.out;
        emit("turned", me.name);
    }
}
