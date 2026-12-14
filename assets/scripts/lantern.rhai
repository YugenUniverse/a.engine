// A shrine lantern: walk up to it and it lights (its `flame` child glows
// and casts light), tells the `gate` ("lit"), and the game ("lit").
// Params: reach (m, 1.6), gate (the name it tells, "gate").

fn on_start(me) {
    this.lit = false;
    this.reach = me.param("reach") ?? 1.6;
    this.gate = me.param("gate") ?? "gate";
}

fn flame(me) {
    for c in me.children {
        if c.name == "flame" { return c; }
    }
    ()
}

fn on_update(me, dt) {
    let f = flame(me);
    if this.lit {
        // A flame breathes.
        if type_of(f) == "Entity" {
            f.scale = 0.3 + 0.03 * sin(time() * 9.0 + me.x);
        }
        return;
    }
    let p = find("player");
    if type_of(p) != "Entity" { return; }
    let to = p.world_position - me.world_position;
    to.y = 0.0;
    if to.length > this.reach { return; }
    this.lit = true;
    if type_of(f) == "Entity" {
        f.set("MeshDraw", "material.emissive", vec3(1.0, 0.62, 0.25));
        f.set("LightSource", "Point.color", vec3(1.0, 0.7, 0.35));
        f.set("LightSource", "Point.range", 7.0);
    }
    let gate = find(this.gate);
    if type_of(gate) == "Entity" { gate.send("lit", me.name); }
    emit("lit", me.name);
}
