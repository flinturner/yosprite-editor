# YoSprite

A browser-based pixel art editor, built in Rust and compiled to WebAssembly.
Inspired by Aseprite. No install required.

**Try it live → https://yosprite.com**

![YoSprite editor](docs/hero.png)

## Features

- **Drawing** — pencil, brush (sizes/shapes), eraser, bucket fill, line, rectangle,
  ellipse, polygon, curve, eyedropper, gradient
- **Selection & transform** — rect/ellipse/magic-wand selection, floating transform
  with rotate/scale/skew/flip, RotSprite pixel-art-aware rotation
- **Animation** — timeline, frames, cels, onion skin, tagged loops, playback
- **Layers** — multi-layer sprites with blend modes and opacity
- **Palettes** — GPL import/export, quantize-from-image (median cut), presets
- **Symmetry** — horizontal / vertical / both
- **Reference layer** — live screen capture overlay + static references
- **Tilemaps** — tile-based editing with auto / manual / stack modes (in development)
- **Import/Export** — PNG, animated GIF, multi-frame PNG sheets
- **PWA** — installable, works offline

## Tech

- Rust + [egui](https://github.com/emilk/egui) / eframe 0.34
- wgpu 29 for GPU rendering
- Compiled to `wasm32-unknown-unknown`, served via [Trunk](https://trunkrs.dev/)
- 10-crate Cargo workspace

## Development

Requires Rust 1.92+ and Trunk.

```bash
cargo install trunk
rustup target add wasm32-unknown-unknown

# Dev server at http://localhost:8080
trunk serve
```

## Status

YoSprite is in active development. This repository contains the editor
client; backend services (auth, payments) live in a private repository.
Issues and discussion welcome.

## License

Source-available under a proprietary license — see [LICENSE](LICENSE).
All rights reserved. You may read and study the source, but may not copy,
modify, redistribute, or use it commercially without written permission.
