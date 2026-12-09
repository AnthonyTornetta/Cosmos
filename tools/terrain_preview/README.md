# terrain_preview

Runs the planet terrain shaders from `cosmos_server/assets/cosmos/shaders/biosphere` on your GPU
and writes PNGs to `tools/terrain_preview/out/`. It compiles the shaders fresh each run, so
previews always show the current shader code. No game or server needed.

Run from this directory: `cargo run -- <command> [--key=value ...]`

## Commands

- `planet`: whole-planet views, an equirectangular map plus three globe views.
  - `--res=512`: samples per face side
  - `--width=2048`: map width
  - `--globe-size=640`: size of each globe view
- `patch`: top-down close-up of one face, with hillshading and contour lines.
  - `--face=+y`: one of +x, -x, +y, -y, +z, -z
  - `--u=0`, `--v=0`: center, in face coordinates (-1 to 1)
  - `--span=2048`: width in blocks
  - `--res=1024`: pixels per side
  - `--contour=16`: blocks between contour lines (0 turns them off)
- `slice`: vertical cross-section through real voxel chunks, made with the game's two-pass
  pipeline. It shows air, water, the top block, dirt and stone, with faint lines at chunk borders.
  - `--face=+y`, `--u=0`, `--v=0`: where the slice is centered
  - `--width=16`: width in chunks
  - `--height=4`: height in chunks
  - `--scale=1`: LOD scale, a power of two
  - `--pixel=2`: image pixels per voxel

## Options for every command

- `--biosphere=grass`: any file name in `biospheres/`
- `--chunks=256`: planet size in chunks (the game uses 128, 256 or 512)
- `--seed=1`: seed for both the planet terrain and the noise permutation table
- `--sea-level-percent=0.75`
- `--out=<dir>`

## Keep in sync with the game

These values are copied from the game:

- `N_CHUNKS` and the surface lattice size, from `terrain_generation.rs`
- `GenerationParams`, from `terrain_generation.rs`
- the permutation table and gradient table, from `biosphere_generation.rs` and `terrain_generation.rs`
- the biosphere switch, from `shader_assembler.rs`
