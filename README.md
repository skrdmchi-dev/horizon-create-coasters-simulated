# Create: Coasters Simulated for Horizon

Native Rust Horizon port of [Create: Coasters Simulated](https://github.com/sjzeero/create-coasters-simulated) (MIT License), connecting directly to `physblock::api`.

## What's included
- All 5 blocks (`coaster_anchorpoint`, `coaster_cart`, `coaster_track_material`, `red_balloon`, `rivet`) and 6 items (`coaster_track`, `incomplete_coaster_track` + block items).
- 3D cubic Hermite spline track placement between anchorpoints (up to 45 blocks), with chain-lift toggles (`minecraft:iron_chain` on anchorpoints) and Create kinetic shaft integration.
- Physics-driven `coaster_cart` rigid bodies via `physblock::api::bodies` with rail-guidance PD spring-damper, gravity/momentum along loops & hills, chain-lift propulsion, and chain cart-to-cart train coupling.
- Buoyant tethered `red_balloon` physics bodies via `physblock::api::bodies` with tether spring constraint, upright stabilization, and upward lift transferred to attached contraptions.
- Original MIT assets (models, textures, sounds, lang) loaded via Horizon `[[jar]]` from official Modrinth `simulatedcoasters-0.1.6.jar`.

## License
MIT License — original Create: Coasters Simulated by silvergold (`https://github.com/sjzeero/create-coasters-simulated`).
