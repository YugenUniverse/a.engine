// A gate that sinks into the ground once enough lanterns are lit (each
// lantern sends it "lit"); then walkers can pass (its `Solid` goes).
// Params: needs (lanterns, 3), depth (m it sinks, 2.4), speed (m/s, 0.8).

fn on_start(me) {
    this.needs = me.param("needs") ?? 3;
    this.count = 0;
    this.opening = false;
    this.sunk = 0.0;
}

fn on_event(me, name, value) {
    if name != "lit" || this.opening { return; }
    this.count += 1;
    if this.count >= this.needs {
        this.opening = true;
        emit("opening", me.name);
    }
}

fn on_update(me, dt) {
    if !this.opening || this.sunk < 0 { return; }
    let depth = me.param("depth") ?? 2.4;
    let step = (me.param("speed") ?? 0.8) * dt;
    me.y -= step;
    this.sunk += step;
    if this.sunk >= depth {
        this.sunk = -1;
        me.remove("Solid");
        me.hidden = true;
        emit("open", me.name);
    }
}
