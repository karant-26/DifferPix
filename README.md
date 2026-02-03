# DifferPix

Fast image comparison tool for evaluating model outputs.

## Features
- Compare 2-3 images side-by-side
- Blend slider for smooth A/B transitions
- Flip toggle (Tab key) for instant switching
- Synchronized zoom/pan across panels
- Batch navigation with keyboard (A/D keys)

**Perfect for:** ML model QA, image processing pipelines, retouching comparisons.

## Installation

### From Source
```bash
# Install Rust (if not already installed)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Build
cd DifferPixRust
cargo build --release

# Run
./target/release/differpix
```

### Pre-built Binary (macOS)
Download `DifferPix.zip` from Releases, unzip, and drag to `/Applications`.

> **Note:** On first run, right-click → Open, or run: `xattr -cr /Applications/DifferPix.app`

## Controls

| Key | Action |
|-----|--------|
| A / ← | Previous image |
| D / → | Next image |
| Tab | Flip comparison |
| R | Reset zoom |
| Scroll | Zoom in/out |
| Drag | Pan image |

## License
MIT
