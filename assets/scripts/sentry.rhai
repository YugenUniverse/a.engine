// A sentry: paces back and forth along where it faced, and says so at
// each end (`emit`: the game can play a step, a line). If there is a
// `player` in front of it and near, it calls out "spotted" (once, then not
// again for a few seconds).
// Params: reach (m, 4), speed (m/s, 1.2), sight (m, 4.5; 0: blind),
// wide (degrees each side it sees, 50).

fn on_start(me) {
    this.a = me.position;
    this.b = me.position + me.forward * (me.param("reach") ?? 4.0);
    this.speed = me.param("speed") ?? 1.2;
    this.sight = me.param("sight") ?? 4.5;
    this.wide = me.param("wide") ?? 50.0;
    this.out = true;
    this.calm = 0.0;
}

fn on_update(me, dt) {
    let goal = if this.out { this.b } else { this.a };
    me.look_at(goal);
    me.move_toward(goal, this.speed * dt);
    if me.position.distance(goal) < 0.01 {
        this.out = !this.out;
        emit("turned", me.name);
    }
    this.calm -= dt;
    let p = find("player");
    if this.sight > 0 && this.calm <= 0 && type_of(p) == "Entity" {
        let to = p.world_position - me.world_position;
        to.y = 0.0;
        let near = to.length < this.sight;
        let ahead = to.normalized().dot(me.forward) > cos(this.wide * PI() / 180.0);
        if near && ahead {
            this.calm = 3.0;
            emit("spotted", me.name);
        }
    }
}
