# Movement inspector

Replay the same move on two engine builds. Each recording must have its own
valid state hashes. The tool compares the map file's SHA-256 digest, starting
vehicles, initial scenario inputs, commands, tick count, tick rate, seed and
rules. It reads recorded positions, body headings, current track endpoints,
navigation destinations and path queues after each simulation tick. Normal
play records no extra data.

Use a standalone skirmish recording with a fixed set of human vehicles, one
group move and a common exit. The shared asset directory must include the
map and the local game data. For each recording, build the matching revision
in its own checkout and stream the diagnostic data to a file.

```sh
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- build --locked -p vera20k-core --bin movement-trace
# Use the target directory printed by the runner.
"$TARGET/debug/movement-trace" move.json "$RA2_DIR" | gzip > before.ndjson.gz
```

Name the second result `after.ndjson.gz`. Then build the viewer.

```sh
python -m tools.movement.compare before.ndjson.gz after.ndjson.gz move.html --order 2 --exit +y=89
python -m unittest tools.movement.test_compare
```

Use the command tick for `--order`. The exit is the last constrained cell on
the travel axis. For instance, for vehicles heading toward increasing Y,
`+y=89` puts the first free row at 90. For decreasing X use `--exit=-x=75`.
The HTML file is self-contained. Click a vehicle on either side, use **Follow**
to zoom, or step to its next stop or search request. The adjacent CSV files
give the per-vehicle measurements and progress of each assigned row.

- Clearance is the last first crossing. Incomplete groups have no clearance
  time. A crossing counts even if a vehicle subsequently comes back.
- Row width counts distinct lateral cells used by members of a destination row
  at each distance beyond the exit. It measures flow past a line. Row entry
  and exit times show how long the row took to pass. Vehicles whose slots
  leave less than three cells beyond the line are excluded at that distance.
- A stop is an interval of zero horizontal motion after movement begins.
  Stationary ticks include initial waits. Rest after the last movement is
  excluded for vehicles within two cells and counted for those farther away.
- A braking observation is a drop of more than 40% in mean horizontal speed
  across adjacent six-tick blocks, from at least six leptons per tick. It
  measures deceleration and does not determine driver intent.
- A reversal is a change of more than 90 degrees between successive cell steps.
  A zigzag is a sign change between successive nonzero lateral steps. Some
  changes are necessary. Check the replay before attributing a cause.
- The initial navigation slot after the order is the arrival reference. A
  redirected group, changing roster, multiple roads or multiple destinations
  needs separate measurements. The inspector labels inferred causes, and the
  path overlay ends at the queued horizon or the first non-direction word.

Recordings and traces may disclose map layouts, unit locations and orders.
Keep them local unless cleared for sharing.
