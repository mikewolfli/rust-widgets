# Atlas Console — four real, operable screens

This is a **live window demo**, not an image viewer. Every screen is built from real
`rust_widgets` controls and every button, slider, list and form field runs a real callback.

## Run

All commands are run from the repository root.

| Interface | Command |
|---|---|
| Dashboard | `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin dashboard` |
| Dashboard (dark) | `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin dashboard -- --dark` |
| Settings | `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin settings` |
| Gallery | `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin gallery` |
| Theme | `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin theme` |
| All four, with the rail | `cargo run --manifest-path demo/atlas_console/Cargo.toml` |

Each program opens the same real window and starts on its own screen. The four screens are built
once; switching screens only toggles widget visibility, so text, slider values, list selection and
counters survive a round trip.

## What each screen does

- **Dashboard** — `Refresh metrics` recomputes four KPI cards and the service-health bar; `Sync now`
  and `Clear activity` update the counters; selecting an order updates the detail panel.
- **Settings** — every field publishes `value_changed` and updates the live summary; `Save changes`
  reads the controls back, `Reset defaults` writes the defaults back into the controls.
- **Gallery** — a counter, a colour picker, `-10 / +10 / Full` progress buttons, a list, a radio
  group, and a checkbox that reveals a gated panel.
- **Theme** — flips the library's light/dark presets with `reapply_active_theme`, so the controls
  already on screen restyle instead of waiting for a rebuild.

## Source map

```
src/main.rs                  entry stub
src/app.rs                   window, rail, navigation wiring, run entry points
src/screens/shared.rs        ScreenCtx: every created widget is registered for show/hide
src/screens/dashboard.rs     Dashboard screen
src/screens/settings.rs      Settings screen
src/screens/gallery.rs       Gallery screen
src/screens/theme.rs         Theme screen
src/bin/dashboard.rs         five-line entry stub
src/bin/settings.rs          five-line entry stub
src/bin/gallery.rs           five-line entry stub
src/bin/theme.rs             five-line entry stub
```

## Self-test

`--self-test-ms <milliseconds>` asks the event loop to stop after that delay and prints a
visibility matrix for all four screens first. It is for CI and quick verification; do not pass it
when you want to interact with the window.

```bash
cargo run --manifest-path demo/atlas_console/Cargo.toml --bin dashboard -- --self-test-ms 2500
```

The matrix proves navigation writes visibility on the real controls: with one screen active, the
other three report `0/...` visible.
