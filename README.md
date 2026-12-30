<p align="center">
  <img src="docs/images/title.png" alt="Create: Coasters Simulated for Horizon" width="580">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Horizon-26.4.1-blue?style=for-the-badge" alt="Horizon 26.4.1">
  <img src="https://img.shields.io/badge/Requires-Physblock%20(Create)-orange?style=for-the-badge" alt="Requires Physblock">
  <img src="https://img.shields.io/badge/License-MIT-green?style=for-the-badge" alt="MIT License">
</p>

<p align="center">
  <b>Build smooth 3D spline rollercoasters with chain lifts, banking, dyed rails, buoyant balloons, and rideable physics coaster carts in Horizon.</b>
</p>

---

## Showcase

<p align="center">
  <img src="docs/images/coaster_park.png" alt="Double-Hill Spline Rollercoaster over Spruce Forest" width="88%">
  <br>
  <em>A sweeping red-and-orange dyed 3D spline rollercoaster with wooden trestle towers, chain lift climb, station house, and floating Red Balloons.</em>
</p>

---

## Features

- **Smooth 3D Spline Tracks:** Place `Coaster Anchorpoint` blocks anywhere in 3D space (up to 48 blocks apart) and link them with `Coaster Track` to generate auto-smoothed Catmull-Rom / cubic 3D rails rendered with custom world geometry.
- **Kinetic Chain Lifts:** Right-click any connected anchorpoint with an `Iron Chain` to turn the span into a golden Chain Lift Shaft that hauls carts smoothly up steep hills.
- **Wrench Track Sculpting:** Right-click an anchorpoint with a **Create Wrench** to adjust curve arch/lift height, or `Shift + Right-click` to adjust track banking/tilt angle.
- **16-Color Rail Tinting:** Right-click any anchorpoint with any Minecraft dye to paint its connected track rails.
- **Rideable Coaster Carts:** Place a `Coaster Cart` on a track to launch single or multi-block physics coaster trains with momentum, gravity, and hill-cresting physics via `physblock::api`.
- **Theme Park Props:** Includes decorative `Rivets` and buoyant floating `Red Balloons`.

---

## Quick Start Guide

1. Place two or more **Coaster Anchorpoint** blocks along your desired coaster path (supports elevation changes and curves).
2. Hold **Coaster Track** and right-click the first anchorpoint, then right-click each subsequent anchorpoint in order to chain spans continuously (`Shift + Right-click` clears selection).
3. Right-click a climbing span's anchorpoint with **Iron Chain** to enable the chain lift.
4. Optionally tint spans with any **Dye** or fine-tune banking/lift with a **Create Wrench**.
5. Right-click the starting anchorpoint with a **Coaster Cart** to spawn and ride!

---

## Installation

1. Install **Physblock** (`physblock`) in your Horizon `26.4.1` instance.
2. Download the latest `simulatedcoasters-*.hmod` from [Releases](../../releases) and drop it into `horizon-native-mods/`.
3. Launch via Horizon Launcher.

---

## Credits &amp; License

- Original mod: **Create: Coasters Simulated** by **sjzeero** (MIT License).
- Native Horizon port connecting to `physblock::api`. Licensed under **MIT**.
