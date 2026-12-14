// The way out: when the `player` reaches it, the game hears "escaped".
// Params: reach (m, 1.5).

fn on_start(me) { this.done = false; }

fn on_update(me, dt) {
    if this.done { return; }
    let p = find("player");
    if type_of(p) != "Entity" { return; }
    let to = p.world_position - me.world_position;
    to.y = 0.0;
    if to.length < (me.param("reach") ?? 1.5) {
        this.done = true;
        emit("escaped", me.name);
    }
}
