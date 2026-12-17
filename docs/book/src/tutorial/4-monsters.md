# 4. Monsters, turns and a fight

Now the dungeon gets inhabitants. This step adds goblins, turns, a fight
and a message log, and with them the first way to lose.

## Turns

Delve is turn-based: nothing happens until the player acts. The frame
loop still runs 60 times a second, but the world only moves when a key
is pressed. The player's turn is `act`; after it, every monster gets one:

<!-- from: examples/tutorial/step4.rs -->
```rust
    /// The player's turn: step, or attack what stands there.
    fn act(&mut self, step: Point) {
        let to = self.player + step;
        if let Some(i) = self.monster_at(to) {
            let damage = self.rng.range(1, 3);
            self.monsters[i].hp -= damage;
            if self.monsters[i].hp <= 0 {
                self.monsters.remove(i);
                self.log.push("[#8f8]You slay the goblin.[/]");
            } else {
                self.log.push(format!("You hit the goblin for {damage}."));
            }
        } else if self.is_floor(to) {
            self.player = to;
        } else {
            return; // a wall: no turn spent
        }
        self.monsters_act();
        self.look();
    }
```

Walking into a monster attacks it, the oldest rule in the genre.
`rng.range(1, 3)` is 1 or 2: the upper end is left out.

## Hunting the player

Each goblin that can see the player walks one step toward them. A
**Dijkstra map** makes that cheap for any number of monsters: it holds,
for every cell, the walking distance to a goal (the player). A monster
just steps to a neighbour with a smaller number: *downhill*.

<!-- from: examples/tutorial/step4.rs -->
```rust
        let floor = &self.floor;
        let cost = |p: Point| floor.get(p).copied().unwrap_or(false).then_some(1.0);
        // Every cell's distance to the player: walking downhill reaches them.
        let to_player = DijkstraMap::new(floor.size(), &[self.player], Moves::Eight, cost);
```

`cost` says what a step into a cell costs, or `None` for a wall. Mud
could cost 3; a door the goblins can't open could be `None`. The same map
turned around (`to_player.flee(1.4, cost)`) makes cowards run *away*,
toward exits rather than into corners.

The step itself skips cells taken by the player or another goblin; one
next to the player attacks instead:

<!-- from: examples/tutorial/step4.rs -->
```rust
            if pos.chebyshev(self.player) == 1 {
                let damage = self.rng.range(1, 3);
                self.hp -= damage;
                self.log.push(format!("[#f66]The goblin hits you for {damage}.[/]"));
                continue;
            }
```

`chebyshev` is the distance in king moves: 1 means touching, diagonals
included.

## The message log

`MessageLog` keeps the last messages, joins repeats ("You hit the goblin
×3"), and draws the newest at the bottom with older ones fading. Messages
take colour markup: `[#f66]` starts a colour, `[/]` ends it.

<!-- from: examples/tutorial/step4.rs -->
```rust
        self.log.draw(screen, Rect::new(1, MAP_H + 1, W - 2, 5), Rgba::GRAY);
```

## Losing

When `hp` reaches 0 the game ignores moves and waits for R, which starts
over by replacing the whole game with a new one: `*self =
Delve::new(Rng::time_seed())`. Keeping all of the state in one value
makes that a single line.

```sh
cargo run --example tutorial4
```

Next: [polish](5-polish.md).
